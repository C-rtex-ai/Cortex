//! The OAuth 2.1 authorization server of the MCP endpoint (ADR 0010). The
//! Core owns every rule and all the state: which client may ask, what a
//! request must carry, who approved it, when a code or a token is still good.
//! A surface only parses what arrives and renders what these use cases
//! return.
//!
//! Short-lived state lives in memory and is bounded (registered clients that
//! nobody approved yet, authorization requests with their codes, access
//! tokens); what must outlive a restart (approved clients and refresh tokens)
//! goes through the `OAuthStore` port. One lock guards all of it and it is
//! never held while an event is published.

use std::sync::{Mutex, MutexGuard, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::event_types;
use cortex_domain::ids::CorrelationId;
use cortex_domain::oauth::{ApprovedClient, ClientAuthMethod, OAuthRecords, RefreshGrant};
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{Access, CortexApi, McpAccess, Origin};

const MODULE: &str = "application.oauth";
/// Source of the `mcp.*` events.
const SOURCE: &str = "Mcp";

/// The only scope there is: the client acts as the user (ADR 0010).
const SCOPE: &str = "cortex";
const DEFAULT_CLIENT_NAME: &str = "Unnamed client";

/// How long an authorization request waits for the user.
const PENDING_TTL_MILLIS: i64 = 5 * 60 * 1000;
/// How long a code can be exchanged, and how long a decision can still be
/// delivered to the browser.
const DECISION_TTL_MILLIS: i64 = 120_000;
const ACCESS_TTL_SECS: u64 = 3600;
const REFRESH_TTL_MILLIS: i64 = 30 * 24 * 3600 * 1000;

/// Registered clients nobody approved yet. A full table refuses newcomers
/// rather than pushing out a registration someone may be about to approve
/// (SEC-003); only one idle for [`REGISTRATION_TTL_MILLIS`] makes room.
const MAX_REGISTERED_CLIENTS: usize = 32;
/// How long a registration with no authorization request in progress keeps
/// its place in a full table. A client authorizes right after it registers.
const REGISTRATION_TTL_MILLIS: i64 = 10 * 60 * 1000;
/// Authorization requests, decided ones (whose code can still be exchanged)
/// included; the oldest leaves for a new one.
const MAX_REQUESTS: usize = 16;
const MAX_ACCESS_TOKENS: usize = 256;
/// Refresh tokens already exchanged that are remembered, to tell a token
/// that was used twice from one that never existed.
const MAX_SPENT_REFRESH_TOKENS: usize = 256;

const MAX_REDIRECT_URIS: usize = 5;
const MAX_REDIRECT_URI_CHARS: usize = 512;
const MAX_CLIENT_NAME_CHARS: usize = 100;
const MAX_STATE_CHARS: usize = 2048;

/// The 31 characters of a `user_code`: no `0`, `1`, `I`, `L` or `O`, which
/// are read and typed wrongly.
const USER_CODE_ALPHABET: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const USER_CODE_CHARS: usize = 8;

// ------------------------------------------------------ types of the surface --

/// A dynamic client registration (RFC 7591), as the surface parsed it.
#[derive(Debug, Clone, Default)]
pub struct ClientRegistration {
    pub client_name: Option<String>,
    pub redirect_uris: Vec<String>,
    pub token_endpoint_auth_method: Option<String>,
}

/// A client that registered. It has no access until the user approves a
/// request of it in the Cortex window.
#[derive(Debug, Clone)]
pub struct RegisteredClient {
    pub client_id: String,
    pub client_id_issued_at: Timestamp,
    pub client_name: String,
    pub redirect_uris: Vec<String>,
    pub token_endpoint_auth_method: ClientAuthMethod,
    /// Present exactly when the method has a secret.
    pub client_secret: Option<Secret>,
}

/// The query of `GET /authorize`, every parameter as it arrived.
#[derive(Debug, Clone, Default)]
pub struct AuthorizationRequest {
    pub client_id: Option<String>,
    pub redirect_uri: Option<String>,
    pub response_type: Option<String>,
    pub code_challenge: Option<String>,
    pub code_challenge_method: Option<String>,
    pub state: Option<String>,
    pub scope: Option<String>,
    pub resource: Option<String>,
}

/// Where the user's browser goes back to the client.
#[derive(Debug, Clone)]
pub struct ClientRedirect {
    /// A `redirect_uri` the client registered; it may carry a query.
    pub redirect_uri: String,
    /// The `state` of the request, to be returned unchanged.
    pub state: Option<String>,
    pub outcome: RedirectOutcome,
}

#[derive(Debug, Clone)]
pub enum RedirectOutcome {
    /// The user approved: the `code` to exchange.
    Granted { code: Secret },
    /// An RFC 6749 `error` code (`access_denied`, `invalid_request`, ...).
    Failed { error: &'static str },
}

/// What `GET /authorize` does with a request whose client and `redirect_uri`
/// are known.
#[derive(Debug, Clone)]
pub enum AuthorizationStart {
    /// Valid: the user has to decide in the Cortex window. `request_id` is
    /// what the wait page polls with.
    Pending { request_id: Secret },
    /// Not valid: the browser goes back to the client with the error.
    Refused(ClientRedirect),
}

/// A request still waiting for the user, as the wait page shows it.
#[derive(Debug, Clone)]
pub struct WaitingAuthorization {
    /// `XXXX-XXXX`, the code the Cortex window shows too.
    pub user_code: String,
    pub client_name: String,
    /// `host[:port]` of the `redirect_uri`, where the browser goes next.
    pub redirect_host: String,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone)]
pub enum AuthorizationOutcome {
    Waiting(WaitingAuthorization),
    /// Decided: the browser goes back to the client.
    Redirect(ClientRedirect),
    /// Expired, evicted, already exchanged or never existed.
    Unknown,
}

/// How the client of a token request says who it is: `client_id` and
/// `client_secret` of the form, and the user and password of `Authorization:
/// Basic` (RFC 6749 section 2.3.1, already decoded).
#[derive(Debug, Clone, Default)]
pub struct ClientAuth {
    pub client_id: Option<String>,
    pub client_secret: Option<Secret>,
    pub basic: Option<(String, Secret)>,
}

/// `grant_type=authorization_code`.
#[derive(Debug, Clone, Default)]
pub struct CodeExchange {
    pub client: ClientAuth,
    pub code: Option<Secret>,
    pub redirect_uri: Option<String>,
    pub code_verifier: Option<Secret>,
}

/// `grant_type=refresh_token`.
#[derive(Debug, Clone, Default)]
pub struct RefreshExchange {
    pub client: ClientAuth,
    pub refresh_token: Option<Secret>,
    pub scope: Option<String>,
}

/// What a successful token request returns.
#[derive(Debug, Clone)]
pub struct IssuedTokens {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub expires_in_secs: u64,
    pub scope: &'static str,
}

// ----------------------------------------------------- types of the desktop --

/// What the user decided in the Cortex window.
#[derive(Debug, Clone)]
pub enum AuthorizationDecision {
    /// Approve, with the code the user read on the browser page that started
    /// the request (`XXXX-XXXX`; case, spaces and hyphens do not matter). The
    /// window never shows that code: approval is tied to the page the user is
    /// looking at, so a look-alike request someone else started cannot be
    /// approved by a click (ADR 0010).
    Approve {
        user_code: String,
    },
    Deny,
}

/// An authorization request waiting for the user, as the Cortex window
/// shows it.
#[derive(Debug, Clone)]
pub struct PendingAuthorization {
    /// What `decide_oauth_authorization` takes.
    pub request_id: Secret,
    pub client_id: String,
    pub client_name: String,
    /// `host[:port]` where the browser returns after the decision. The
    /// client chose it: it says where the browser goes, not who asks.
    pub redirect_host: String,
    pub requested_at: Timestamp,
    pub expires_at: Timestamp,
}

/// A client the user approved.
#[derive(Debug, Clone)]
pub struct ConnectedClient {
    pub client_id: String,
    pub client_name: String,
    /// `host[:port]` of each registered `redirect_uri`.
    pub redirect_hosts: Vec<String>,
    pub authorized_at: Timestamp,
}

// ------------------------------------------------------------------- state --

/// Everything the authorization server keeps. The lock is held while the
/// store is read or written, which only the rare approvals, exchanges,
/// refreshes and revocations do.
#[derive(Default)]
pub(crate) struct OAuthState(Mutex<Inner>);

impl OAuthState {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct Inner {
    /// What the store holds, read on first need and kept in step with it.
    durable: Option<OAuthRecords>,
    registered: Vec<ClientData>,
    requests: Vec<Request>,
    access_tokens: Vec<AccessGrant>,
    spent: Vec<SpentToken>,
}

impl Inner {
    /// Drops what expired.
    fn purge(&mut self, now: Timestamp) {
        self.requests.retain(|request| request.expires_at > now);
        self.access_tokens.retain(|grant| grant.expires_at > now);
    }

    /// The request `request_id` names. Every request is compared, each in
    /// constant time.
    fn request_index(&self, request_id: &str) -> Option<usize> {
        self.requests
            .iter()
            .enumerate()
            .fold(None, |found, (index, request)| {
                if request.request_id.matches(request_id) {
                    Some(index)
                } else {
                    found
                }
            })
    }
}

#[derive(Clone)]
struct ClientData {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
    auth_method: ClientAuthMethod,
    client_secret: Option<Secret>,
    /// When it registered; for an approved client, when it was approved.
    /// Only an unapproved registration expires by it.
    registered_at: Timestamp,
}

impl ClientData {
    fn from_approved(client: &ApprovedClient) -> Self {
        Self {
            client_id: client.client_id.clone(),
            client_name: client.client_name.clone(),
            redirect_uris: client.redirect_uris.clone(),
            auth_method: client.auth_method,
            client_secret: client.client_secret.clone(),
            registered_at: client.authorized_at,
        }
    }

    fn approved(&self, authorized_at: Timestamp) -> ApprovedClient {
        ApprovedClient {
            client_id: self.client_id.clone(),
            client_name: self.client_name.clone(),
            redirect_uris: self.redirect_uris.clone(),
            auth_method: self.auth_method,
            client_secret: self.client_secret.clone(),
            authorized_at,
        }
    }
}

/// One authorization request, from the moment it is accepted until its code
/// is exchanged or it expires. The client is copied in: the request outlives
/// the client's place in the registered list.
struct Request {
    request_id: Secret,
    user_code: String,
    client: ClientData,
    redirect_uri: String,
    /// The request named the `redirect_uri` (the token request must then
    /// repeat it).
    redirect_uri_given: bool,
    state: Option<String>,
    code_challenge: String,
    requested_at: Timestamp,
    expires_at: Timestamp,
    stage: Stage,
}

enum Stage {
    Pending,
    Approved { code: Secret },
    Denied,
}

struct AccessGrant {
    token: Secret,
    client_id: String,
    expires_at: Timestamp,
}

struct SpentToken {
    token: Secret,
    client_id: String,
}

impl CortexApi {
    // ----------------------------------------------- use cases of a surface --

    /// `POST /register` (RFC 7591): registers a client. It keeps no access
    /// until the user approves a request of it. Memory only: a client nobody
    /// approved is forgotten at a restart, or once it has been idle for 10
    /// minutes and the table of 32 is full; until then a newcomer is refused.
    pub fn register_oauth_client(
        &self,
        registration: ClientRegistration,
    ) -> Result<RegisteredClient, CortexError> {
        self.run_oauth("register_oauth_client", Access::Write, |cid| {
            let (client_name, redirect_uris, auth_method) =
                validate_registration(registration, cid)?;
            let client_id = self.ids.new_id();
            let client_secret = auth_method.has_secret().then(|| self.secrets.new_secret());
            let issued_at = self.clock.now();
            {
                let mut guard = self.oauth.lock();
                let inner = &mut *guard;
                if inner.registered.len() >= MAX_REGISTERED_CLIENTS {
                    // Only a stale registration leaves: one idle for the TTL,
                    // with no request in progress. A recent one stays even if
                    // anyone who reaches the URL keeps registering.
                    let now = issued_at.as_unix_millis();
                    let requests = &inner.requests;
                    inner.registered.retain(|client| {
                        now - client.registered_at.as_unix_millis() < REGISTRATION_TTL_MILLIS
                            || requests.iter().any(|request| {
                                request.client.client_id == client.client_id
                                    && request.expires_at > issued_at
                            })
                    });
                    if inner.registered.len() >= MAX_REGISTERED_CLIENTS {
                        return Err(user_error(
                            "oauth.temporarily_unavailable",
                            "Too many clients are waiting for approval",
                            "Try again in a few minutes.",
                            cid,
                        ));
                    }
                }
                inner.registered.push(ClientData {
                    client_id: client_id.clone(),
                    client_name: client_name.clone(),
                    redirect_uris: redirect_uris.clone(),
                    auth_method,
                    client_secret: client_secret.clone(),
                    registered_at: issued_at,
                });
            }
            // Anyone who reaches the URL can register: at most one record
            // every 10 s, with the count of those left out.
            if let Some(unlogged) = self.registrations_logged.record(issued_at) {
                let mut record =
                    LogRecord::new(LogLevel::Info, MODULE, "oauth.client_registered", cid)
                        .field("client_id", client_id.as_str())
                        .field("token_endpoint_auth_method", auth_method.as_str());
                if unlogged > 0 {
                    let unlogged = u32::try_from(unlogged).unwrap_or(u32::MAX);
                    record = record.field("unlogged_registrations", unlogged);
                }
                self.log.log(record);
            }
            Ok(RegisteredClient {
                client_id,
                client_id_issued_at: issued_at,
                client_name,
                redirect_uris,
                token_endpoint_auth_method: auth_method,
                client_secret,
            })
        })
    }

    /// `GET /authorize`: validates the request and opens an authorization
    /// request the user decides in the Cortex window. An unknown client, or a
    /// `redirect_uri` the client did not register, is an error
    /// (`oauth.unknown_client`): the browser must not be sent anywhere. Any
    /// other fault sends the browser back to the client with an RFC 6749
    /// error.
    pub fn begin_oauth_authorization(
        &self,
        request: AuthorizationRequest,
    ) -> Result<AuthorizationStart, CortexError> {
        self.run_oauth("begin_oauth_authorization", Access::Write, |cid| {
            let (client, redirect_uri, redirect_uri_given) = {
                let mut guard = self.oauth.lock();
                let inner = &mut *guard;
                inner.purge(self.clock.now());
                let client = self.find_client(inner, request.client_id.as_deref(), cid)?;
                let (redirect_uri, given) =
                    choose_redirect_uri(&client, request.redirect_uri.as_deref(), cid)?;
                (client, redirect_uri, given)
            };
            let resources = self
                .mcp
                .as_ref()
                .map(McpAccess::resources)
                .unwrap_or_default();
            if let Some(error) = authorization_problem(&request, &resources) {
                // The browser leaves with the error, so the operator would
                // not otherwise learn why a client does not get through.
                self.log_refusal(
                    "begin_oauth_authorization",
                    Origin::Mcp,
                    &CortexError::new(
                        "oauth.authorization_refused",
                        ErrorCategory::User,
                        format!("An authorization request was refused with `{error}`"),
                        cid,
                    ),
                );
                return Ok(AuthorizationStart::Refused(ClientRedirect {
                    redirect_uri,
                    state: request
                        .state
                        .filter(|state| state.chars().count() <= MAX_STATE_CHARS),
                    outcome: RedirectOutcome::Failed { error },
                }));
            }
            let now = self.clock.now();
            let request_id = self.secrets.new_secret();
            let user_code = self.new_user_code();
            let pending = Request {
                request_id: request_id.clone(),
                user_code,
                client,
                redirect_uri,
                redirect_uri_given,
                state: request.state,
                code_challenge: request.code_challenge.unwrap_or_default(),
                requested_at: now,
                expires_at: Timestamp::from_unix_millis(now.as_unix_millis() + PENDING_TTL_MILLIS),
                stage: Stage::Pending,
            };
            let announced = pending_view(&pending);
            // A client has one request waiting at most: a new one replaces
            // it. Nothing else is displaced: a full table refuses the new
            // request, so a flood cannot push out the user's own request nor
            // one already approved whose code is on its way.
            let refused = {
                let mut inner = self.oauth.lock();
                let client_id = pending.client.client_id.clone();
                inner.requests.retain(|other| {
                    other.client.client_id != client_id || !matches!(other.stage, Stage::Pending)
                });
                if inner.requests.len() >= MAX_REQUESTS {
                    Some(pending)
                } else {
                    inner.requests.push(pending);
                    None
                }
            };
            if let Some(pending) = refused {
                self.log_refusal(
                    "begin_oauth_authorization",
                    Origin::Mcp,
                    &CortexError::new(
                        "oauth.authorization_refused",
                        ErrorCategory::User,
                        "An authorization request was refused with `temporarily_unavailable`: \
                         too many requests are waiting",
                        cid,
                    ),
                );
                return Ok(AuthorizationStart::Refused(ClientRedirect {
                    redirect_uri: pending.redirect_uri,
                    state: pending.state,
                    outcome: RedirectOutcome::Failed {
                        error: "temporarily_unavailable",
                    },
                }));
            }
            self.publish(
                event_types::MCP_AUTHORIZATION_REQUESTED,
                SOURCE,
                cid,
                json!({
                    "request_id": announced.request_id.expose(),
                    "client_id": announced.client_id,
                    "client_name": announced.client_name,
                    "redirect_host": announced.redirect_host,
                    "requested_at": announced.requested_at.as_unix_millis(),
                    "expires_at": announced.expires_at.as_unix_millis(),
                }),
            );
            Ok(AuthorizationStart::Pending { request_id })
        })
    }

    /// `GET /authorize/wait`: where the request `request_id` stands. A
    /// decision stays available for 120 s, so a browser that asks again after
    /// a failed redirect is sent on again with the same code.
    pub fn oauth_authorization_outcome(
        &self,
        request_id: &str,
    ) -> Result<AuthorizationOutcome, CortexError> {
        self.run_oauth("oauth_authorization_outcome", Access::Read, |_| {
            let mut inner = self.oauth.lock();
            inner.purge(self.clock.now());
            let Some(index) = inner.request_index(request_id) else {
                return Ok(AuthorizationOutcome::Unknown);
            };
            let request = &inner.requests[index];
            let redirect = |outcome| {
                AuthorizationOutcome::Redirect(ClientRedirect {
                    redirect_uri: request.redirect_uri.clone(),
                    state: request.state.clone(),
                    outcome,
                })
            };
            Ok(match &request.stage {
                Stage::Pending => AuthorizationOutcome::Waiting(WaitingAuthorization {
                    user_code: request.user_code.clone(),
                    client_name: request.client.client_name.clone(),
                    redirect_host: redirect_host(&request.redirect_uri),
                    expires_at: request.expires_at,
                }),
                Stage::Approved { code } => {
                    redirect(RedirectOutcome::Granted { code: code.clone() })
                }
                Stage::Denied => redirect(RedirectOutcome::Failed {
                    error: "access_denied",
                }),
            })
        })
    }

    /// `POST /token` with `grant_type=authorization_code`: exchanges the code
    /// of an approved request for an access token and a refresh token. The
    /// client authenticates as it registered; the code is single use (it is
    /// spent as soon as it is presented to the right client), bound to the
    /// `redirect_uri` and to the PKCE verifier.
    pub fn exchange_oauth_code(&self, exchange: CodeExchange) -> Result<IssuedTokens, CortexError> {
        self.run_oauth("exchange_oauth_code", Access::Write, |cid| {
            let now = self.clock.now();
            let mut guard = self.oauth.lock();
            let inner = &mut *guard;
            inner.purge(now);
            let client = self.authenticate_client(inner, &exchange.client, cid)?;
            let Some(code) = exchange.code.filter(|code| !code.expose().is_empty()) else {
                return Err(invalid_request("The `code` parameter is required", cid));
            };
            let Some(verifier) = exchange
                .code_verifier
                .filter(|verifier| is_code_verifier(verifier.expose()))
            else {
                return Err(invalid_request(
                    "The `code_verifier` parameter is required: 43 to 128 characters of \
                     A-Z, a-z, 0-9, `-`, `.`, `_` and `~`",
                    cid,
                ));
            };
            let found = inner
                .requests
                .iter()
                .enumerate()
                .fold(None, |found, (index, request)| match &request.stage {
                    Stage::Approved { code: issued } if issued.matches(code.expose()) => {
                        Some(index)
                    }
                    _ => found,
                });
            let Some(index) = found else {
                return Err(invalid_grant(
                    "The code is unknown, expired or already used",
                    cid,
                ));
            };
            // Single use: spent now, whatever the checks below say.
            let request = inner.requests.remove(index);
            let redirect_matches = match exchange.redirect_uri.as_deref() {
                Some(presented) => presented == request.redirect_uri,
                None => !request.redirect_uri_given,
            };
            if request.client.client_id != client.client_id
                || !redirect_matches
                || !pkce_matches(&request.code_challenge, verifier.expose())
            {
                return Err(invalid_grant(
                    "The code was issued to another client or redirect_uri, or the \
                     code_verifier does not match its code_challenge",
                    cid,
                ));
            }
            self.issue_tokens(inner, &client.client_id, None, "authorization_code", cid)
        })
    }

    /// `POST /token` with `grant_type=refresh_token`: trades a refresh token
    /// for a new access token and a new refresh token; the old one is spent.
    /// Presenting a spent one again means it leaked: every token of that
    /// client is revoked.
    pub fn refresh_oauth_token(
        &self,
        exchange: RefreshExchange,
    ) -> Result<IssuedTokens, CortexError> {
        self.run_oauth("refresh_oauth_token", Access::Write, |cid| {
            let now = self.clock.now();
            let mut guard = self.oauth.lock();
            let inner = &mut *guard;
            inner.purge(now);
            let client = self.authenticate_client(inner, &exchange.client, cid)?;
            let Some(presented) = exchange
                .refresh_token
                .filter(|token| !token.expose().is_empty())
            else {
                return Err(invalid_request(
                    "The `refresh_token` parameter is required",
                    cid,
                ));
            };
            if exchange
                .scope
                .as_deref()
                .is_some_and(|scope| scope.split_ascii_whitespace().any(|token| token != SCOPE))
            {
                return Err(user_error(
                    "oauth.invalid_scope",
                    format!("The only scope is `{SCOPE}`"),
                    "Ask for `cortex`, or for no scope at all.",
                    cid,
                ));
            }
            let found = self
                .durable(inner, cid)?
                .refresh_tokens
                .iter()
                .enumerate()
                .fold(None, |found, (index, grant)| {
                    if grant.token.matches(presented.expose()) {
                        Some(index)
                    } else {
                        found
                    }
                });
            if let Some(index) = found {
                let grant = self.durable(inner, cid)?.refresh_tokens[index].clone();
                if grant.client_id != client.client_id || grant.expires_at <= now {
                    return Err(invalid_grant(
                        "The refresh token belongs to another client or expired",
                        cid,
                    ));
                }
                let tokens = self.issue_tokens(
                    inner,
                    &client.client_id,
                    Some(&grant.token),
                    "refresh_token",
                    cid,
                )?;
                if inner.spent.len() >= MAX_SPENT_REFRESH_TOKENS {
                    inner.spent.remove(0);
                }
                inner.spent.push(SpentToken {
                    token: grant.token,
                    client_id: grant.client_id,
                });
                return Ok(tokens);
            }
            let reused = inner.spent.iter().fold(false, |reused, spent| {
                reused
                    | (spent.client_id == client.client_id
                        && spent.token.matches(presented.expose()))
            });
            if reused {
                self.revoke_tokens_of(inner, &client.client_id, cid)?;
                // Only a token that was once good gets here, so this cannot
                // be flooded: it is never throttled.
                self.log.log(
                    LogRecord::new(LogLevel::Warn, MODULE, "oauth.refresh_reuse_detected", cid)
                        .field("client_id", client.client_id.as_str()),
                );
                return Err(invalid_grant(
                    "The refresh token was already used: every token of this client was \
                     revoked",
                    cid,
                )
                .with_remediation("Authorize the client again."));
            }
            Err(invalid_grant(
                "The refresh token is unknown or expired",
                cid,
            ))
        })
    }

    // -------------------------------------------- use cases of the desktop --

    /// The authorization requests waiting for the user, oldest first. Only the
    /// Cortex window asks this: it is the one place the user approves.
    pub fn pending_oauth_authorizations(&self) -> Result<Vec<PendingAuthorization>, CortexError> {
        self.run_use_case("pending_oauth_authorizations", Access::Read, |_| {
            let mut inner = self.oauth.lock();
            inner.purge(self.clock.now());
            Ok(inner
                .requests
                .iter()
                .filter(|request| matches!(request.stage, Stage::Pending))
                .map(pending_view)
                .collect())
        })
    }

    /// Approves or denies the request `request_id`. Approving needs the code
    /// of the browser page (`oauth.code_mismatch` otherwise, and nothing
    /// changes); it makes the client a connected one (it is persisted) and
    /// gives the request a code the browser takes back to the client. Denying
    /// sends the browser back with `access_denied`. `oauth.request_not_found`
    /// if the request expired, was decided already or never existed.
    pub fn decide_oauth_authorization(
        &self,
        request_id: &str,
        decision: AuthorizationDecision,
    ) -> Result<(), CortexError> {
        let approve = matches!(decision, AuthorizationDecision::Approve { .. });
        self.run_use_case("decide_oauth_authorization", Access::Write, |cid| {
            let now = self.clock.now();
            let client_id = {
                let mut guard = self.oauth.lock();
                let inner = &mut *guard;
                inner.purge(now);
                let index = inner
                    .request_index(request_id)
                    .filter(|index| matches!(inner.requests[*index].stage, Stage::Pending))
                    .ok_or_else(|| {
                        user_error(
                            "oauth.request_not_found",
                            "The authorization request expired, was decided already or does not exist",
                            "Ask the client to start the authorization again.",
                            cid,
                        )
                    })?;
                if let AuthorizationDecision::Approve { user_code } = &decision
                    && !user_code_matches(&inner.requests[index].user_code, user_code)
                {
                    return Err(user_error(
                        "oauth.code_mismatch",
                        "The code does not match this request",
                        "Type the code shown on the browser page where you started the \
                         connection. If no page of yours shows a code for this client, deny the \
                         request.",
                        cid,
                    ));
                }
                let client = inner.requests[index].client.clone();
                if approve {
                    self.approve_client(inner, &client, now, cid)?;
                    inner.registered.retain(|other| other.client_id != client.client_id);
                }
                let code = approve.then(|| self.secrets.new_secret());
                let request = &mut inner.requests[index];
                request.expires_at =
                    Timestamp::from_unix_millis(now.as_unix_millis() + DECISION_TTL_MILLIS);
                request.stage = match code {
                    Some(code) => Stage::Approved { code },
                    None => Stage::Denied,
                };
                client.client_id
            };
            let event = if approve {
                "oauth.authorization_approved"
            } else {
                "oauth.authorization_denied"
            };
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, event, cid)
                    .field("client_id", client_id.as_str()),
            );
            self.publish(
                event_types::MCP_AUTHORIZATION_DECIDED,
                SOURCE,
                cid,
                json!({
                    "request_id": request_id,
                    "client_id": client_id,
                    "approved": approve,
                }),
            );
            Ok(())
        })
    }

    /// The clients the user approved, in the order they were, with their
    /// date of authorization.
    pub fn oauth_clients(&self) -> Result<Vec<ConnectedClient>, CortexError> {
        self.run_use_case("oauth_clients", Access::Read, |cid| {
            let mut guard = self.oauth.lock();
            let records = self.durable(&mut guard, cid)?;
            Ok(records
                .clients
                .iter()
                .map(|client| ConnectedClient {
                    client_id: client.client_id.clone(),
                    client_name: client.client_name.clone(),
                    redirect_hosts: client
                        .redirect_uris
                        .iter()
                        .map(|uri| redirect_host(uri))
                        .collect(),
                    authorized_at: client.authorized_at,
                })
                .collect())
        })
    }

    /// Takes the access of a connected client away: the client, its refresh
    /// tokens, its access tokens and its open requests are gone, so its next
    /// call is refused. `oauth.client_not_found` if there is no such client.
    pub fn revoke_oauth_client(&self, client_id: &str) -> Result<(), CortexError> {
        self.run_use_case("revoke_oauth_client", Access::Write, |cid| {
            {
                let mut guard = self.oauth.lock();
                let inner = &mut *guard;
                let known = self
                    .durable(inner, cid)?
                    .clients
                    .iter()
                    .any(|client| client.client_id == client_id);
                if !known {
                    return Err(user_error(
                        "oauth.client_not_found",
                        "There is no connected client with that id",
                        "Refresh the list of clients.",
                        cid,
                    ));
                }
                self.update_durable(inner, cid, |records| {
                    records
                        .clients
                        .retain(|client| client.client_id != client_id);
                    records
                        .refresh_tokens
                        .retain(|grant| grant.client_id != client_id);
                })?;
                inner
                    .access_tokens
                    .retain(|grant| grant.client_id != client_id);
                inner.spent.retain(|spent| spent.client_id != client_id);
                inner
                    .registered
                    .retain(|client| client.client_id != client_id);
                inner
                    .requests
                    .retain(|request| request.client.client_id != client_id);
            }
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "oauth.client_revoked", cid)
                    .field("client_id", client_id),
            );
            self.publish(
                event_types::MCP_CLIENT_REVOKED,
                SOURCE,
                cid,
                json!({ "client_id": client_id }),
            );
            Ok(())
        })
    }

    // ------------------------------------------------------------ internals --

    /// The client behind a live access token, for `authenticate`: the token
    /// is good and its client is still approved. Every token is compared, each
    /// in constant time.
    pub(crate) fn oauth_client_for(&self, credential: &str) -> Option<String> {
        let now = self.clock.now();
        let mut inner = self.oauth.lock();
        let index =
            inner
                .access_tokens
                .iter()
                .enumerate()
                .fold(None, |found, (index, grant)| {
                    if grant.token.matches(credential) {
                        Some(index)
                    } else {
                        found
                    }
                })?;
        if inner.access_tokens[index].expires_at <= now {
            inner.access_tokens.remove(index);
            return None;
        }
        let client_id = inner.access_tokens[index].client_id.clone();
        inner
            .durable
            .as_ref()
            .is_some_and(|records| {
                records
                    .clients
                    .iter()
                    .any(|client| client.client_id == client_id)
            })
            .then_some(client_id)
    }

    /// Runs a use case of an anonymous endpoint: its failures are logged
    /// through the throttle of refused credentials, not one record per call.
    fn run_oauth<T>(
        &self,
        operation: &'static str,
        access: Access,
        body: impl FnOnce(&CorrelationId) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        self.admit(access, body, |error| {
            self.log_refusal(operation, Origin::Mcp, error);
        })
    }

    /// The records of the store, read the first time they are needed. A store
    /// that cannot be read fails the use case that needed it, and is read
    /// again by the next one.
    fn durable<'a>(
        &self,
        inner: &'a mut Inner,
        correlation_id: &CorrelationId,
    ) -> Result<&'a mut OAuthRecords, CortexError> {
        if inner.durable.is_none() {
            inner.durable = Some(self.oauth_store.load(correlation_id)?);
        }
        Ok(inner.durable.get_or_insert_default())
    }

    /// Changes the records and stores them; if storing fails, nothing changed.
    fn update_durable<R>(
        &self,
        inner: &mut Inner,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut OAuthRecords) -> R,
    ) -> Result<R, CortexError> {
        let mut next = self.durable(inner, correlation_id)?.clone();
        let result = change(&mut next);
        self.oauth_store.save(&next, correlation_id)?;
        inner.durable = Some(next);
        Ok(result)
    }

    /// The client `client_id`: one that registered and waits for approval, or
    /// an approved one.
    fn find_client(
        &self,
        inner: &mut Inner,
        client_id: Option<&str>,
        correlation_id: &CorrelationId,
    ) -> Result<ClientData, CortexError> {
        let unknown = || {
            user_error(
                "oauth.unknown_client",
                "The request names a client that is not registered, or a redirect_uri the client did not register",
                "Register the client again and use one of its redirect_uris.",
                correlation_id,
            )
        };
        let client_id = client_id.filter(|id| !id.is_empty()).ok_or_else(unknown)?;
        if let Some(client) = inner
            .registered
            .iter()
            .find(|client| client.client_id == client_id)
        {
            return Ok(client.clone());
        }
        self.durable(inner, correlation_id)?
            .clients
            .iter()
            .find(|client| client.client_id == client_id)
            .map(ClientData::from_approved)
            .ok_or_else(unknown)
    }

    /// Who presents itself at the token endpoint, by the method it registered
    /// with: nothing for `none`, the secret in the form for
    /// `client_secret_post`, in `Authorization: Basic` for
    /// `client_secret_basic`. Only an approved client gets this far.
    fn authenticate_client(
        &self,
        inner: &mut Inner,
        auth: &ClientAuth,
        correlation_id: &CorrelationId,
    ) -> Result<ClientData, CortexError> {
        let body_id = auth.client_id.as_deref().filter(|id| !id.is_empty());
        // An empty `client_secret` is no secret: some clients always send the
        // field, empty for a public client.
        let body_secret = auth
            .client_secret
            .as_ref()
            .filter(|secret| !secret.expose().is_empty());
        let (client_id, presented, via) = match (&auth.basic, body_secret) {
            (Some(_), Some(_)) => {
                return Err(invalid_request(
                    "Send the client secret in one place only: `Authorization: Basic` or the \
                     `client_secret` parameter",
                    correlation_id,
                ));
            }
            (Some((basic_id, secret)), None) => {
                if body_id.is_some_and(|id| id != basic_id) {
                    return Err(invalid_request(
                        "The `client_id` parameter and the user of `Authorization: Basic` differ",
                        correlation_id,
                    ));
                }
                (
                    Some(basic_id.as_str()),
                    Some(secret),
                    ClientAuthMethod::ClientSecretBasic,
                )
            }
            (None, Some(secret)) => (body_id, Some(secret), ClientAuthMethod::ClientSecretPost),
            (None, None) => (body_id, None, ClientAuthMethod::None),
        };
        let Some(client_id) = client_id.filter(|id| !id.is_empty()) else {
            return Err(invalid_request(
                "The `client_id` parameter is required",
                correlation_id,
            ));
        };
        let client = self
            .durable(inner, correlation_id)?
            .clients
            .iter()
            .find(|client| client.client_id == client_id)
            .map(ClientData::from_approved);
        let authentic = client.as_ref().is_some_and(|client| {
            client.auth_method == via
                && match (&client.client_secret, presented) {
                    (Some(registered), Some(presented)) => registered.matches(presented.expose()),
                    (None, None) => true,
                    _ => false,
                }
        });
        match client {
            Some(client) if authentic => Ok(client),
            _ => Err(user_error(
                "oauth.invalid_client",
                "The client is unknown or did not authenticate as it registered",
                "Authenticate with the method the client registered with.",
                correlation_id,
            )),
        }
    }

    /// Makes `client` a connected one: stored, unless it already is.
    fn approve_client(
        &self,
        inner: &mut Inner,
        client: &ClientData,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let known = self
            .durable(inner, correlation_id)?
            .clients
            .iter()
            .any(|stored| stored.client_id == client.client_id);
        if !known {
            self.update_durable(inner, correlation_id, |records| {
                records.clients.push(client.approved(now));
            })?;
        }
        Ok(())
    }

    /// A new access token and a new refresh token for `client_id`. The refresh
    /// token is stored first (and `replacing` leaves the store with the same
    /// write), so a failure to store issues nothing.
    fn issue_tokens(
        &self,
        inner: &mut Inner,
        client_id: &str,
        replacing: Option<&Secret>,
        grant: &'static str,
        correlation_id: &CorrelationId,
    ) -> Result<IssuedTokens, CortexError> {
        let now = self.clock.now();
        let access_token = self.secrets.new_secret();
        let refresh_token = self.secrets.new_secret();
        self.update_durable(inner, correlation_id, |records| {
            records.refresh_tokens.retain(|stored| {
                stored.expires_at > now
                    && replacing.is_none_or(|old| !stored.token.matches(old.expose()))
            });
            records.refresh_tokens.push(RefreshGrant {
                token: refresh_token.clone(),
                client_id: client_id.to_owned(),
                expires_at: Timestamp::from_unix_millis(now.as_unix_millis() + REFRESH_TTL_MILLIS),
            });
        })?;
        if inner.access_tokens.len() >= MAX_ACCESS_TOKENS {
            inner.access_tokens.remove(0);
        }
        inner.access_tokens.push(AccessGrant {
            token: access_token.clone(),
            client_id: client_id.to_owned(),
            expires_at: Timestamp::from_unix_millis(
                now.as_unix_millis() + i64::try_from(ACCESS_TTL_SECS).unwrap_or(0) * 1000,
            ),
        });
        self.log.log(
            LogRecord::new(LogLevel::Info, MODULE, "oauth.token_issued", correlation_id)
                .field("client_id", client_id)
                .field("grant", grant),
        );
        Ok(IssuedTokens {
            access_token,
            refresh_token,
            expires_in_secs: ACCESS_TTL_SECS,
            scope: SCOPE,
        })
    }

    /// Every token of `client_id` stops working; the client stays approved. The
    /// access tokens go even if the store cannot be written.
    fn revoke_tokens_of(
        &self,
        inner: &mut Inner,
        client_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        inner
            .access_tokens
            .retain(|grant| grant.client_id != client_id);
        self.update_durable(inner, correlation_id, |records| {
            records
                .refresh_tokens
                .retain(|grant| grant.client_id != client_id);
        })
    }

    /// `XXXX-XXXX` from the alphabet above, drawn without bias from the digest
    /// of a fresh secret.
    fn new_user_code(&self) -> String {
        let mut code = String::with_capacity(USER_CODE_CHARS + 1);
        let mut drawn = 0;
        while drawn < USER_CODE_CHARS {
            let digest = Sha256::digest(self.secrets.new_secret().expose().as_bytes());
            for byte in digest {
                // 248 = 8 * 31: the bytes above it would favour the first
                // characters of the alphabet.
                if drawn < USER_CODE_CHARS && byte < 248 {
                    if drawn == USER_CODE_CHARS / 2 {
                        code.push('-');
                    }
                    code.push(char::from(USER_CODE_ALPHABET[usize::from(byte % 31)]));
                    drawn += 1;
                }
            }
        }
        code
    }
}

// ------------------------------------------------------------------- rules --

fn pending_view(request: &Request) -> PendingAuthorization {
    PendingAuthorization {
        request_id: request.request_id.clone(),
        client_id: request.client.client_id.clone(),
        client_name: request.client.client_name.clone(),
        redirect_host: redirect_host(&request.redirect_uri),
        requested_at: request.requested_at,
        expires_at: request.expires_at,
    }
}

/// What is wrong with a `/register` body, or the parts to keep.
/// Invisible formatting characters (Unicode category Cf) that could hide,
/// reorder or fake what the approval shows: the soft hyphen, bidirectional
/// controls, zero-width characters, the word-joiner block and the BOM.
fn is_invisible_format(character: char) -> bool {
    matches!(
        character,
        '\u{00AD}'
            | '\u{061C}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{206F}'
            | '\u{FEFF}'
            | '\u{FFF9}'..='\u{FFFB}'
    )
}

/// `typed` names `expected` (`XXXX-XXXX`) whatever its case, spaces and
/// hyphens; compared in constant time.
fn user_code_matches(expected: &str, typed: &str) -> bool {
    let normalize = |code: &str| -> String {
        code.chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|character| character.to_ascii_uppercase())
            .collect()
    };
    Secret::new(normalize(expected)).matches(&normalize(typed))
}

fn validate_registration(
    registration: ClientRegistration,
    correlation_id: &CorrelationId,
) -> Result<(String, Vec<String>, ClientAuthMethod), CortexError> {
    let metadata = |message: String| {
        user_error(
            "oauth.invalid_client_metadata",
            message,
            "Correct the registration and send it again.",
            correlation_id,
        )
    };
    let redirect = |message: String| {
        user_error(
            "oauth.invalid_redirect_uri",
            message,
            "Use `https://` URIs, or `http://127.0.0.1[:port]/...` or `http://localhost[:port]/...` for a client on this machine.",
            correlation_id,
        )
    };
    let uris = &registration.redirect_uris;
    if uris.is_empty() || uris.len() > MAX_REDIRECT_URIS {
        return Err(redirect(format!(
            "`redirect_uris` must have from 1 to {MAX_REDIRECT_URIS} entries (found {})",
            uris.len()
        )));
    }
    for (index, uri) in uris.iter().enumerate() {
        if let Some(problem) = redirect_uri_problem(uri) {
            return Err(redirect(format!("`redirect_uris[{index}]` {problem}")));
        }
    }
    let client_name = match registration.client_name.as_deref().map(str::trim) {
        None | Some("") => DEFAULT_CLIENT_NAME.to_owned(),
        Some(name) => {
            if name.chars().count() > MAX_CLIENT_NAME_CHARS {
                return Err(metadata(format!(
                    "`client_name` is longer than {MAX_CLIENT_NAME_CHARS} characters"
                )));
            }
            if name
                .chars()
                .any(|c| c.is_control() || is_invisible_format(c))
            {
                return Err(metadata(
                    "`client_name` has a control or an invisible formatting character".to_owned(),
                ));
            }
            if !name.chars().any(char::is_alphanumeric) {
                return Err(metadata(
                    "`client_name` must have a letter or a digit".to_owned(),
                ));
            }
            name.to_owned()
        }
    };
    let auth_method = match registration.token_endpoint_auth_method.as_deref() {
        None => ClientAuthMethod::None,
        Some(method) => ClientAuthMethod::parse(method).ok_or_else(|| {
            metadata(
                "`token_endpoint_auth_method` must be `none`, `client_secret_post` or \
                 `client_secret_basic`"
                    .to_owned(),
            )
        })?,
    };
    Ok((client_name, registration.redirect_uris, auth_method))
}

/// Why `uri` cannot be a redirect URI (RFC 8252): `https://...`, or plain
/// `http://` only to this machine; no fragment, no user information.
fn redirect_uri_problem(uri: &str) -> Option<&'static str> {
    if uri.len() > MAX_REDIRECT_URI_CHARS {
        return Some("is longer than 512 characters");
    }
    if !uri.bytes().all(|byte| byte.is_ascii_graphic()) || uri.contains('\\') {
        return Some("has a space, a control character, a backslash or a character outside ASCII");
    }
    if uri.contains('#') {
        return Some("must not have a fragment");
    }
    let (secure, rest) = match (uri.strip_prefix("https://"), uri.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (None, Some(rest)) => (false, rest),
        (None, None) => return Some("must start with `https://`, or `http://` for this machine"),
    };
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.contains('@') {
        return Some("must not have user information");
    }
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let label_ok = |label: &str| {
        !label.is_empty()
            && label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    };
    if host.is_empty() || !host.split('.').all(label_ok) {
        return Some("has no valid host");
    }
    if port.is_some_and(|port| {
        port.is_empty() || port.len() > 5 || !port.bytes().all(|byte| byte.is_ascii_digit())
    }) {
        return Some("has an invalid port");
    }
    if !secure && !matches!(host, "127.0.0.1" | "localhost") {
        return Some("may use `http://` only for 127.0.0.1 or localhost");
    }
    None
}

/// `host[:port]` of a redirect URI.
fn redirect_host(uri: &str) -> String {
    let rest = uri.split_once("://").map_or(uri, |(_, rest)| rest);
    rest.split(['/', '?']).next().unwrap_or_default().to_owned()
}

/// The redirect URI of a request: the one it names, which the client must have
/// registered; or, if it names none, the only one the client registered.
fn choose_redirect_uri(
    client: &ClientData,
    requested: Option<&str>,
    correlation_id: &CorrelationId,
) -> Result<(String, bool), CortexError> {
    let chosen = match requested {
        Some(uri) => client
            .redirect_uris
            .iter()
            .find(|registered| registered.as_str() == uri)
            .map(|uri| (uri.clone(), true)),
        None => match client.redirect_uris.as_slice() {
            [only] => Some((only.clone(), false)),
            _ => None,
        },
    };
    chosen.ok_or_else(|| {
        user_error(
            "oauth.unknown_client",
            "The request names a client that is not registered, or a redirect_uri the client did not register",
            "Register the client again and use one of its redirect_uris.",
            correlation_id,
        )
    })
}

/// The RFC 6749 error a request deserves once its client and redirect URI are
/// known to be good, in the order the ADR lists them.
fn authorization_problem(
    request: &AuthorizationRequest,
    resources: &[String],
) -> Option<&'static str> {
    if request
        .state
        .as_deref()
        .is_some_and(|state| state.chars().count() > MAX_STATE_CHARS)
    {
        return Some("invalid_request");
    }
    if request.response_type.as_deref() != Some("code") {
        return Some("unsupported_response_type");
    }
    if !request
        .code_challenge
        .as_deref()
        .is_some_and(is_code_challenge)
    {
        return Some("invalid_request");
    }
    if request.code_challenge_method.as_deref() != Some("S256") {
        return Some("invalid_request");
    }
    if request.resource.as_deref().is_some_and(|presented| {
        let presented = presented.strip_suffix('/').unwrap_or(presented);
        !resources.iter().any(|resource| resource == presented)
    }) {
        return Some("invalid_target");
    }
    if request
        .scope
        .as_deref()
        .is_some_and(|scope| scope.split_ascii_whitespace().any(|token| token != SCOPE))
    {
        return Some("invalid_scope");
    }
    None
}

// -------------------------------------------------------------------- PKCE --

/// A SHA-256 digest in base64url: 43 characters.
fn is_code_challenge(value: &str) -> bool {
    value.len() == 43
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

/// RFC 7636 section 4.1: 43 to 128 characters of the unreserved set.
fn is_code_verifier(value: &str) -> bool {
    (43..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~'))
}

/// `BASE64URL(SHA256(verifier))` (RFC 7636 section 4.2).
pub(crate) fn code_challenge_s256(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

fn pkce_matches(challenge: &str, verifier: &str) -> bool {
    Secret::new(challenge).matches(&code_challenge_s256(verifier))
}

/// Base64 with the URL-safe alphabet and no padding (RFC 4648 section 5);
/// encoding is all PKCE needs.
fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let triple = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |triple, (index, byte)| {
                triple | u32::from(*byte) << (16 - 8 * index)
            });
        // A chunk of n bytes makes n + 1 characters.
        for index in 0..=chunk.len() {
            let sextet = (triple >> (18 - 6 * index)) & 0x3f;
            encoded.push(char::from(ALPHABET[sextet as usize]));
        }
    }
    encoded
}

// ------------------------------------------------------------------ errors --

fn user_error(
    code: &'static str,
    message: impl Into<String>,
    remediation: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, ErrorCategory::User, message, correlation_id)
        .with_remediation(remediation)
}

fn invalid_request(message: &str, correlation_id: &CorrelationId) -> CortexError {
    user_error(
        "oauth.invalid_request",
        message,
        "Correct the request and send it again.",
        correlation_id,
    )
}

fn invalid_grant(message: &str, correlation_id: &CorrelationId) -> CortexError {
    user_error(
        "oauth.invalid_grant",
        message,
        "Start the authorization again.",
        correlation_id,
    )
}

#[cfg(test)]
mod tests;
