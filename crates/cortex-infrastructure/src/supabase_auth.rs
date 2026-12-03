//! The Cortex account service (Supabase Auth, ADR 0038): the identity provider of the desktop. It holds the Google
//! and GitHub client secrets, so the desktop holds none, and it is reached only from Rust.
//!
//! What it answers is read for the few fields Cortex keeps. The tokens of the provider itself (`provider_token`,
//! `provider_refresh_token`) are not read into anything, and no message built here repeats what the service said:
//! only its error code, which names the failure and nothing of the person.

use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::{
    IdentityProviderPort, LinkedIdentity, Profile, Provider, ProviderAvailability, TokenGrant,
    avatar_url_allowed,
};
use cortex_domain::ids::CorrelationId;
use cortex_domain::percent::percent_encode;
use cortex_domain::secret::Secret;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::json;

/// The API version whose error bodies carry the error code as `code`.
const API_VERSION: &str = "2024-01-01";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const OVERALL_TIMEOUT: Duration = Duration::from_secs(20);
/// The most of a response that is read.
const MAX_BODY_BYTES: u64 = 256 * 1024;
/// The audience of the access tokens the service gives a signed-in person.
const AUDIENCE: &str = "authenticated";

/// The account service at `base_url` (`https://<project>.supabase.co`), with its publishable key (public by design).
pub struct SupabaseAuth {
    base_url: String,
    publishable_key: String,
    agent: ureq::Agent,
}

impl SupabaseAuth {
    pub fn new(base_url: impl Into<String>, publishable_key: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_owned(),
            publishable_key: publishable_key.into(),
            agent: agent(OVERALL_TIMEOUT),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/auth/v1{path}", self.base_url)
    }

    fn request(&self, method: &str, path: &str, bearer: Option<&Secret>) -> ureq::Request {
        let request = self
            .agent
            .request(method, &self.url(path))
            .set("apikey", &self.publishable_key)
            .set("X-Supabase-Api-Version", API_VERSION);
        match bearer {
            Some(token) => request.set("Authorization", &format!("Bearer {}", token.expose())),
            None => request,
        }
    }

    /// The body of a successful answer to `request`, or why there is none.
    fn send(
        &self,
        request: ureq::Request,
        body: Option<serde_json::Value>,
    ) -> Result<String, Failure> {
        let sent = match body {
            Some(body) => request.send_json(body),
            None => request.call(),
        };
        match sent {
            Ok(response) => read_body(response).ok_or(Failure::BadBody),
            Err(ureq::Error::Status(status, response)) => {
                let header = response.header("x-sb-error-code").map(str::to_owned);
                let body = read_body(response).unwrap_or_default();
                Err(Failure::Status {
                    status,
                    code: header
                        .or_else(|| body_code(&body))
                        .map(|code| clean_code(&code)),
                })
            }
            Err(ureq::Error::Transport(transport)) => {
                Err(Failure::Unreachable(transport.kind().to_string()))
            }
        }
    }

    fn call<T: DeserializeOwned>(
        &self,
        operation: Operation,
        request: ureq::Request,
        body: Option<serde_json::Value>,
        correlation_id: &CorrelationId,
    ) -> Result<T, CortexError> {
        self.send(request, body)
            .and_then(|text| serde_json::from_str(&text).map_err(|_| Failure::BadBody))
            .map_err(|failure| failure.into_error(operation, correlation_id))
    }

    /// The grant of a token answer, after checking its access token was issued by this service for the user it names.
    fn grant(
        &self,
        answer: TokenAnswer,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError> {
        let issuer = self.url("");
        if !token_claims_match(&answer.access_token, &issuer, &answer.user.id) {
            return Err(error(SERVICE_FAILED, correlation_id).with_remediation(
                "The account service gave a session Cortex does not accept. Try again later.",
            ));
        }
        Ok(TokenGrant {
            access_token: Secret::new(answer.access_token),
            refresh_token: Secret::new(answer.refresh_token),
            expires_in_secs: answer.expires_in,
            user_id: answer.user.id,
        })
    }
}

/// An agent that never follows a redirect and gives up after `overall`.
pub(crate) fn agent(overall: Duration) -> ureq::Agent {
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(CONNECT_TIMEOUT)
        .timeout(overall)
        .redirects(0);
    // Without a TLS connector every https request fails, which is reported as the service being unreachable.
    if let Ok(tls) = native_tls::TlsConnector::new() {
        builder = builder.tls_connector(Arc::new(tls));
    }
    builder.build()
}

impl IdentityProviderPort for SupabaseAuth {
    fn availability(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<ProviderAvailability, CortexError> {
        let settings: SettingsAnswer = self.call(
            Operation::Public,
            self.request("GET", "/settings", None),
            None,
            correlation_id,
        )?;
        Ok(ProviderAvailability {
            google: settings.external.google,
            github: settings.external.github,
        })
    }

    fn sign_in_url(&self, provider: Provider, redirect_uri: &str, code_challenge: &str) -> String {
        format!(
            "{}?provider={}&redirect_to={}&code_challenge={}&code_challenge_method=s256&prompt=select_account",
            self.url("/authorize"),
            provider.as_str(),
            percent_encode(redirect_uri),
            percent_encode(code_challenge),
        )
    }

    fn link_url(
        &self,
        access_token: &Secret,
        provider: Provider,
        redirect_uri: &str,
        code_challenge: &str,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        let path = format!(
            "/user/identities/authorize?provider={}&redirect_to={}&code_challenge={}&code_challenge_method=s256&skip_http_redirect=true",
            provider.as_str(),
            percent_encode(redirect_uri),
            percent_encode(code_challenge),
        );
        let answer: LinkAnswer = self.call(
            Operation::Signed,
            self.request("GET", &path, Some(access_token)),
            None,
            correlation_id,
        )?;
        if answer.url.is_empty() {
            return Err(error(SERVICE_FAILED, correlation_id));
        }
        Ok(answer.url)
    }

    fn exchange(
        &self,
        code: &Secret,
        verifier: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError> {
        let answer: TokenAnswer = self.call(
            Operation::Exchange,
            self.request("POST", "/token?grant_type=pkce", None),
            Some(json!({ "auth_code": code.expose(), "code_verifier": verifier.expose() })),
            correlation_id,
        )?;
        self.grant(answer, correlation_id)
    }

    fn refresh(
        &self,
        refresh_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError> {
        let answer: TokenAnswer = self.call(
            Operation::Signed,
            self.request("POST", "/token?grant_type=refresh_token", None),
            Some(json!({ "refresh_token": refresh_token.expose() })),
            correlation_id,
        )?;
        self.grant(answer, correlation_id)
    }

    fn profile(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<Profile, CortexError> {
        let user: UserAnswer = self.call(
            Operation::Signed,
            self.request("GET", "/user", Some(access_token)),
            None,
            correlation_id,
        )?;
        Ok(user.into_profile())
    }

    fn unlink(
        &self,
        access_token: &Secret,
        identity_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let path = format!("/user/identities/{}", percent_encode(identity_id));
        self.send(self.request("DELETE", &path, Some(access_token)), None)
            .map(drop)
            .map_err(|failure| failure.into_error(Operation::Signed, correlation_id))
    }

    fn sign_out(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.send(
            self.request("POST", "/logout?scope=local", Some(access_token)),
            None,
        )
        .map(drop)
        .map_err(|failure| failure.into_error(Operation::Signed, correlation_id))
    }
}

/// What a request was, for reading its failure.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    /// Needs no session.
    Public,
    /// Exchanges an authorization code.
    Exchange,
    /// Uses the session's access or refresh token.
    Signed,
}

enum Failure {
    /// The kind of transport failure (never the address).
    Unreachable(String),
    Status {
        status: u16,
        code: Option<String>,
    },
    BadBody,
}

impl Failure {
    fn into_error(self, operation: Operation, correlation_id: &CorrelationId) -> CortexError {
        let (status, code) = match self {
            Self::Unreachable(kind) => {
                return error(UNREACHABLE, correlation_id)
                    .with_cause(std::io::Error::other(kind))
                    .with_remediation("Check the internet connection and try again.");
            }
            Self::BadBody => return error(SERVICE_FAILED, correlation_id),
            Self::Status { status, code } => (status, code.unwrap_or_default()),
        };
        let mapped = match code.as_str() {
            "identity_already_exists" => IDENTITY_IN_USE,
            "single_identity_not_deletable" => LAST_METHOD,
            "identity_not_found" => IDENTITY_NOT_FOUND,
            "manual_linking_disabled" => LINKING_UNAVAILABLE,
            "email_not_confirmed" => EMAIL_NOT_CONFIRMED,
            "provider_disabled" => PROVIDER_UNAVAILABLE,
            "flow_state_not_found" | "flow_state_expired" if operation == Operation::Exchange => {
                TIMED_OUT
            }
            "refresh_token_not_found"
            | "refresh_token_already_used"
            | "invalid_grant"
            | "session_not_found"
            | "session_expired"
            | "bad_jwt"
                if operation == Operation::Signed =>
            {
                SESSION_EXPIRED
            }
            _ if status == 401 && operation == Operation::Signed => SESSION_EXPIRED,
            _ => {
                let shown = if code.is_empty() {
                    "none"
                } else {
                    code.as_str()
                };
                return CortexError::new(
                    SERVICE_FAILED,
                    ErrorCategory::Integration,
                    format!(
                        "The account service refused the request (HTTP {status}, code {shown})"
                    ),
                    correlation_id,
                )
                .with_remediation("Try again later.");
            }
        };
        error(mapped, correlation_id)
    }
}

pub const UNREACHABLE: &str = "auth.unreachable";
pub const SERVICE_FAILED: &str = "auth.service_failed";
pub const TIMED_OUT: &str = "auth.timed_out";
pub const SESSION_EXPIRED: &str = "auth.session_expired";
pub const IDENTITY_IN_USE: &str = "auth.identity_in_use";
pub const LAST_METHOD: &str = "auth.last_method";
pub const IDENTITY_NOT_FOUND: &str = "auth.identity_not_found";
pub const LINKING_UNAVAILABLE: &str = "auth.linking_unavailable";
pub const EMAIL_NOT_CONFIRMED: &str = "auth.email_not_confirmed";
pub const PROVIDER_UNAVAILABLE: &str = "auth.provider_unavailable";

/// The error of `code`, with its fixed message.
fn error(code: &'static str, correlation_id: &CorrelationId) -> CortexError {
    let (category, message) = match code {
        UNREACHABLE => (
            ErrorCategory::Integration,
            "The Cortex account service cannot be reached",
        ),
        TIMED_OUT => (ErrorCategory::User, "The sign-in took too long and expired"),
        SESSION_EXPIRED => (ErrorCategory::User, "The session has ended; sign in again"),
        IDENTITY_IN_USE => (
            ErrorCategory::User,
            "That account is already a sign-in method of another Cortex account",
        ),
        LAST_METHOD => (
            ErrorCategory::User,
            "The last sign-in method of the account cannot be removed",
        ),
        IDENTITY_NOT_FOUND => (
            ErrorCategory::User,
            "That sign-in method is not linked to the account",
        ),
        LINKING_UNAVAILABLE => (
            ErrorCategory::Integration,
            "The account service does not allow linking sign-in methods",
        ),
        EMAIL_NOT_CONFIRMED => (
            ErrorCategory::User,
            "The provider has not confirmed the account's email; confirm it with the provider first",
        ),
        PROVIDER_UNAVAILABLE => (
            ErrorCategory::Integration,
            "The account service does not accept sign-ins from that provider",
        ),
        _ => (
            ErrorCategory::Integration,
            "The Cortex account service gave an unexpected answer",
        ),
    };
    CortexError::new(code, category, message, correlation_id)
}

/// The body of `response`, read up to the cap; `None` when it is longer or not text.
pub(crate) fn read_body(response: ureq::Response) -> Option<String> {
    let mut text = String::new();
    response
        .into_reader()
        .take(MAX_BODY_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= MAX_BODY_BYTES).then_some(text)
}

/// The error code of an error body (`code` of the versioned API, else `error_code` or the OAuth `error`).
fn body_code(body: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct ErrorBody {
        code: Option<serde_json::Value>,
        error_code: Option<String>,
        error: Option<String>,
    }
    let body: ErrorBody = serde_json::from_str(body).ok()?;
    body.code
        .and_then(|code| code.as_str().map(str::to_owned))
        .or(body.error_code)
        .or(body.error)
}

/// An error code as Cortex keeps it: letters, digits and `_` only, at most 64.
fn clean_code(code: &str) -> String {
    code.chars()
        .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
        .take(64)
        .collect()
}

/// Whether the access token's payload names `issuer`, the signed-in audience and `user_id`. The signature is not
/// checked here: the token came over TLS from the service, which checks it again on every use.
fn token_claims_match(access_token: &str, issuer: &str, user_id: &str) -> bool {
    #[derive(Deserialize)]
    struct Claims {
        iss: String,
        aud: serde_json::Value,
        sub: String,
    }
    let Some(payload) = access_token.split('.').nth(1).and_then(base64url_decode) else {
        return false;
    };
    let Ok(claims) = serde_json::from_slice::<Claims>(&payload) else {
        return false;
    };
    let audience = match &claims.aud {
        serde_json::Value::String(audience) => audience == AUDIENCE,
        serde_json::Value::Array(audiences) => {
            audiences.iter().any(|audience| audience == AUDIENCE)
        }
        _ => false,
    };
    claims.iss == issuer && audience && !user_id.is_empty() && claims.sub == user_id
}

/// Unpadded base64url, as JWTs use it.
pub(crate) fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut count) = (0_u32, 0_u32);
    for byte in text.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(value);
        count += 6;
        if count >= 8 {
            count -= 8;
            out.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    Some(out)
}

#[derive(Deserialize)]
struct SettingsAnswer {
    external: ExternalProviders,
}

#[derive(Deserialize)]
struct ExternalProviders {
    #[serde(default)]
    google: bool,
    #[serde(default)]
    github: bool,
}

#[derive(Deserialize)]
struct LinkAnswer {
    url: String,
}

/// The kept part of a token answer. The provider's own tokens are among the fields not named here, so they are
/// skipped when the answer is read and never held.
#[derive(Deserialize)]
struct TokenAnswer {
    access_token: String,
    refresh_token: String,
    expires_in: i64,
    user: TokenUser,
}

#[derive(Deserialize)]
struct TokenUser {
    id: String,
}

#[derive(Deserialize)]
struct UserAnswer {
    id: String,
    email: Option<String>,
    user_metadata: Option<UserMetadata>,
    identities: Option<Vec<IdentityAnswer>>,
}

#[derive(Deserialize)]
struct UserMetadata {
    full_name: Option<String>,
    name: Option<String>,
    avatar_url: Option<String>,
    picture: Option<String>,
}

#[derive(Deserialize)]
struct IdentityAnswer {
    identity_id: Option<String>,
    provider: String,
    identity_data: Option<IdentityData>,
    email: Option<String>,
}

#[derive(Deserialize)]
struct IdentityData {
    email: Option<String>,
}

impl UserAnswer {
    fn into_profile(self) -> Profile {
        let present = |text: Option<String>| text.filter(|text| !text.trim().is_empty());
        let identities = self
            .identities
            .unwrap_or_default()
            .into_iter()
            .filter_map(|identity| {
                Some(LinkedIdentity {
                    identity_id: present(identity.identity_id)?,
                    provider: Provider::parse(&identity.provider)?,
                    email: present(identity.identity_data.and_then(|data| data.email))
                        .or_else(|| present(identity.email)),
                })
            })
            .collect();
        let metadata = self.user_metadata;
        let (display_name, avatar_url) = match metadata {
            Some(metadata) => (
                present(metadata.full_name).or_else(|| present(metadata.name)),
                [metadata.avatar_url, metadata.picture]
                    .into_iter()
                    .flatten()
                    .find(|url| avatar_url_allowed(url)),
            ),
            None => (None, None),
        };
        Profile {
            user_id: self.id,
            display_name,
            email: present(self.email),
            identities,
            avatar_url,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::thread;

    use cortex_domain::identity::login_scope_allowed;

    use super::*;
    use crate::ids::UuidV7Ids;

    const KEY: &str = "sb_publishable_test";
    const EMAIL: &str = "person@example.com";
    const PROVIDER_TOKEN: &str = "gho_ProviderTokenThatMustNotBeKept0123";

    fn cid() -> CorrelationId {
        CorrelationId::generate(&UuidV7Ids)
    }

    /// One request as the fake service saw it.
    struct Seen {
        request_line: String,
        headers: Vec<String>,
        body: String,
    }

    impl Seen {
        fn has_header(&self, expected: &str) -> bool {
            self.headers
                .iter()
                .any(|header| header.eq_ignore_ascii_case(expected))
        }
    }

    /// A fake account service that answers one request with `status`, the extra `headers` and the body `body` makes
    /// from the service's issuer, then stops.
    fn serve(
        status: u16,
        headers: &str,
        body: impl FnOnce(&str) -> String,
    ) -> (SupabaseAuth, mpsc::Receiver<Seen>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let body = body(&format!("{base}/auth/v1"));
        let headers = headers.to_owned();
        let (sender, receiver) = mpsc::channel();
        thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).unwrap();
            let mut seen_headers = Vec::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end().to_owned();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                seen_headers.push(line);
            }
            let mut body_bytes = vec![0; length];
            reader.read_exact(&mut body_bytes).unwrap();
            let mut stream = reader.into_inner();
            write!(
                stream,
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
            let _ = sender.send(Seen {
                request_line: request_line.trim_end().to_owned(),
                headers: seen_headers,
                body: String::from_utf8(body_bytes).unwrap(),
            });
        });
        (SupabaseAuth::new(base, KEY), receiver)
    }

    fn base64url(bytes: &[u8]) -> String {
        const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = chunk
                .iter()
                .fold(0_u32, |n, byte| (n << 8) | u32::from(*byte))
                << (8 * (3 - chunk.len()));
            for index in 0..=chunk.len() {
                out.push(ALPHABET[((n >> (18 - 6 * index)) & 63) as usize] as char);
            }
        }
        out
    }

    fn jwt(iss: &str, sub: &str) -> String {
        let payload = json!({ "iss": iss, "aud": "authenticated", "sub": sub, "email": EMAIL });
        format!(
            "eyJhbGciOiJIUzI1NiJ9.{}.c2lnbmF0dXJl",
            base64url(payload.to_string().as_bytes())
        )
    }

    fn token_body(access_token: &str) -> String {
        json!({
            "access_token": access_token,
            "token_type": "bearer",
            "expires_in": 3600,
            "expires_at": 1_900_000_000,
            "refresh_token": "refresh-123",
            "user": { "id": "user-1", "email": EMAIL },
            "provider_token": PROVIDER_TOKEN,
            "provider_refresh_token": PROVIDER_TOKEN,
        })
        .to_string()
    }

    /// The error of a request the fake refuses with `status` and the error code `code`, checking its message does
    /// not repeat the body.
    fn refused(
        status: u16,
        code: &str,
        call: impl FnOnce(&SupabaseAuth) -> CortexError,
    ) -> CortexError {
        let body = json!({ "code": code, "message": format!("details about {EMAIL}") }).to_string();
        let (auth, _seen) = serve(status, "", |_| body);
        let error = call(&auth);
        assert!(!error.message().contains(EMAIL), "{}", error.message());
        assert!(!error.message().contains("details"), "{}", error.message());
        error
    }

    #[test]
    fn the_settings_say_which_providers_are_enabled() {
        let (auth, seen) = serve(200, "", |_| {
            json!({ "external": { "google": true, "github": false, "email": true } }).to_string()
        });

        let availability = auth.availability(&cid()).unwrap();

        assert_eq!(
            availability,
            ProviderAvailability {
                google: true,
                github: false
            }
        );
        let seen = seen.recv().unwrap();
        assert_eq!(seen.request_line, "GET /auth/v1/settings HTTP/1.1");
        assert!(seen.has_header(&format!("apikey: {KEY}")));
        assert!(seen.has_header("x-supabase-api-version: 2024-01-01"));
        assert!(
            !seen
                .headers
                .iter()
                .any(|header| header.to_ascii_lowercase().starts_with("authorization"))
        );
    }

    #[test]
    fn the_sign_in_address_asks_for_pkce_and_no_scope() {
        let auth = SupabaseAuth::new("https://example.supabase.co/", KEY);

        let url = auth.sign_in_url(
            Provider::GitHub,
            "http://127.0.0.1:5000/callback/abc",
            "challenge",
        );

        assert_eq!(
            url,
            "https://example.supabase.co/auth/v1/authorize?provider=github&redirect_to=http%3A%2F%2F127.0.0.1%3A5000%2Fcallback%2Fabc&code_challenge=challenge&code_challenge_method=s256&prompt=select_account"
        );
        assert!(!url.contains("scope"));
    }

    #[test]
    fn no_sign_in_address_asks_for_a_scope_and_the_service_defaults_are_allowed() {
        let auth = SupabaseAuth::new("https://example.supabase.co/", KEY);

        for provider in Provider::ALL {
            let url = auth.sign_in_url(provider, "http://127.0.0.1:5000/callback/abc", "c");
            assert!(!url.contains("scope"), "{url}");
            // Switching accounts: the provider shows its account chooser instead of reusing its own session.
            assert!(url.ends_with("&prompt=select_account"), "{url}");
        }
        // What the account service asks each provider for when Cortex names no scope.
        for (provider, scope) in [
            (Provider::GitHub, "user:email"),
            (Provider::Google, "email"),
            (Provider::Google, "profile"),
        ] {
            assert!(login_scope_allowed(provider, scope), "{scope}");
        }
        for provider in Provider::ALL {
            assert!(!login_scope_allowed(provider, "repo"));
        }
    }

    #[test]
    fn an_exchange_keeps_the_session_and_drops_the_provider_tokens() {
        let (auth, seen) = serve(200, "", |issuer| token_body(&jwt(issuer, "user-1")));

        let grant = auth
            .exchange(&Secret::new("code-1"), &Secret::new("verifier-1"), &cid())
            .unwrap();

        assert_eq!(grant.user_id, "user-1");
        assert_eq!(grant.refresh_token.expose(), "refresh-123");
        assert_eq!(grant.expires_in_secs, 3600);
        assert!(!format!("{grant:?}").contains(PROVIDER_TOKEN));
        assert!(!grant.access_token.expose().contains(PROVIDER_TOKEN));
        assert!(!grant.refresh_token.expose().contains(PROVIDER_TOKEN));
        let seen = seen.recv().unwrap();
        assert_eq!(
            seen.request_line,
            "POST /auth/v1/token?grant_type=pkce HTTP/1.1"
        );
        let sent: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
        assert_eq!(
            sent,
            json!({ "auth_code": "code-1", "code_verifier": "verifier-1" })
        );
    }

    #[test]
    fn a_token_from_another_issuer_or_for_another_user_is_refused() {
        for access in [
            jwt("https://elsewhere.example/auth/v1", "user-1"),
            String::new(),
            "not-a-jwt".to_owned(),
        ] {
            let (auth, _seen) = serve(200, "", |_| token_body(&access));
            let error = auth
                .exchange(&Secret::new("code"), &Secret::new("verifier"), &cid())
                .unwrap_err();
            assert_eq!(error.code(), SERVICE_FAILED);
        }
        let (auth, _seen) = serve(200, "", |issuer| token_body(&jwt(issuer, "user-2")));
        let error = auth.refresh(&Secret::new("refresh"), &cid()).unwrap_err();
        assert_eq!(error.code(), SERVICE_FAILED);
    }

    /// A token whose payload is `claims` with the service's issuer filled in.
    fn token_with(issuer: &str, mut claims: serde_json::Value) -> String {
        claims["iss"] = json!(issuer);
        format!(
            "eyJhbGciOiJIUzI1NiJ9.{}.c2lnbmF0dXJl",
            base64url(claims.to_string().as_bytes())
        )
    }

    #[test]
    fn a_token_for_another_audience_or_user_is_refused_on_exchange_and_refresh() {
        for claims in [
            json!({ "aud": "anon", "sub": "user-1" }),
            json!({ "aud": ["other"], "sub": "user-1" }),
            json!({ "sub": "user-1" }),
            json!({ "aud": "authenticated", "sub": "user-2" }),
        ] {
            let (auth, _seen) = serve(200, "", |issuer| {
                token_body(&token_with(issuer, claims.clone()))
            });
            let error = auth
                .exchange(&Secret::new("code"), &Secret::new("verifier"), &cid())
                .unwrap_err();
            assert_eq!(error.code(), SERVICE_FAILED, "exchange {claims}");

            let (auth, _seen) = serve(200, "", |issuer| {
                token_body(&token_with(issuer, claims.clone()))
            });
            let error = auth.refresh(&Secret::new("refresh"), &cid()).unwrap_err();
            assert_eq!(error.code(), SERVICE_FAILED, "refresh {claims}");
        }
        let (auth, _seen) = serve(200, "", |issuer| {
            token_body(&token_with(
                issuer,
                json!({ "aud": ["authenticated", "x"], "sub": "user-1" }),
            ))
        });
        assert!(
            auth.exchange(&Secret::new("code"), &Secret::new("verifier"), &cid())
                .is_ok()
        );
    }

    #[test]
    fn an_expired_or_unknown_sign_in_attempt_has_timed_out() {
        for code in ["flow_state_expired", "flow_state_not_found"] {
            let error = refused(422, code, |auth| {
                auth.exchange(&Secret::new("code"), &Secret::new("verifier"), &cid())
                    .unwrap_err()
            });
            assert_eq!(error.code(), TIMED_OUT, "{code}");
        }
        let error = refused(400, "bad_code_verifier", |auth| {
            auth.exchange(&Secret::new("code"), &Secret::new("verifier"), &cid())
                .unwrap_err()
        });
        assert_eq!(error.code(), SERVICE_FAILED);
    }

    #[test]
    fn a_refused_refresh_ends_the_session() {
        for code in [
            "refresh_token_not_found",
            "refresh_token_already_used",
            "session_not_found",
            "session_expired",
        ] {
            let error = refused(400, code, |auth| {
                auth.refresh(&Secret::new("refresh"), &cid()).unwrap_err()
            });
            assert_eq!(error.code(), SESSION_EXPIRED, "{code}");
        }
        let (auth, _seen) = serve(400, "x-sb-error-code: refresh_token_not_found\r\n", |_| {
            "{}".to_owned()
        });
        let error = auth.refresh(&Secret::new("refresh"), &cid()).unwrap_err();
        assert_eq!(error.code(), SESSION_EXPIRED);
        let (auth, _seen) = serve(400, "", |_| json!({ "error": "invalid_grant" }).to_string());
        let error = auth.refresh(&Secret::new("refresh"), &cid()).unwrap_err();
        assert_eq!(error.code(), SESSION_EXPIRED);
    }

    #[test]
    fn linking_gets_the_address_with_the_session_and_reports_when_it_is_off() {
        let (auth, seen) = serve(200, "", |_| {
            json!({ "url": "https://accounts.example/x" }).to_string()
        });

        let url = auth
            .link_url(
                &Secret::new("access-1"),
                Provider::Google,
                "http://127.0.0.1:5000/callback/abc",
                "challenge",
                &cid(),
            )
            .unwrap();

        assert_eq!(url, "https://accounts.example/x");
        let seen = seen.recv().unwrap();
        assert!(seen.request_line.starts_with(
            "GET /auth/v1/user/identities/authorize?provider=google&redirect_to=http%3A%2F%2F127.0.0.1%3A5000%2Fcallback%2Fabc&code_challenge=challenge&code_challenge_method=s256&skip_http_redirect=true "
        ));
        assert!(seen.has_header("authorization: Bearer access-1"));

        let link = |auth: &SupabaseAuth| {
            auth.link_url(
                &Secret::new("a"),
                Provider::Google,
                "http://127.0.0.1:1/c",
                "c",
                &cid(),
            )
            .unwrap_err()
        };
        assert_eq!(
            refused(404, "manual_linking_disabled", link).code(),
            LINKING_UNAVAILABLE
        );
        assert_eq!(
            refused(422, "identity_already_exists", link).code(),
            IDENTITY_IN_USE
        );
        assert_eq!(
            refused(422, "email_not_confirmed", link).code(),
            EMAIL_NOT_CONFIRMED
        );
    }

    #[test]
    fn removing_the_last_method_or_an_unknown_one_is_refused() {
        let unlink = |auth: &SupabaseAuth| {
            auth.unlink(&Secret::new("a"), "identity-1", &cid())
                .unwrap_err()
        };
        assert_eq!(
            refused(422, "single_identity_not_deletable", unlink).code(),
            LAST_METHOD
        );
        assert_eq!(
            refused(404, "identity_not_found", unlink).code(),
            IDENTITY_NOT_FOUND
        );
        assert_eq!(
            refused(401, "no_authorization", unlink).code(),
            SESSION_EXPIRED
        );

        let (auth, seen) = serve(200, "", |_| "{}".to_owned());
        auth.unlink(&Secret::new("a"), "identity-1", &cid())
            .unwrap();
        assert_eq!(
            seen.recv().unwrap().request_line,
            "DELETE /auth/v1/user/identities/identity-1 HTTP/1.1"
        );
    }

    #[test]
    fn signing_out_revokes_only_this_session() {
        let (auth, seen) = serve(204, "", |_| String::new());

        auth.sign_out(&Secret::new("access-1"), &cid()).unwrap();

        let seen = seen.recv().unwrap();
        assert_eq!(
            seen.request_line,
            "POST /auth/v1/logout?scope=local HTTP/1.1"
        );
        assert!(seen.has_header("authorization: Bearer access-1"));
    }

    #[test]
    fn the_profile_keeps_only_google_and_github_methods_and_no_picture() {
        let (auth, _seen) = serve(200, "", |_| {
            json!({
                "id": "user-1",
                "email": EMAIL,
                "user_metadata": { "full_name": "Ada Lovelace", "avatar_url": "https://pictures.example/a.png" },
                "identities": [
                    { "identity_id": "i-1", "id": "g-1", "provider": "google", "identity_data": { "email": EMAIL } },
                    { "identity_id": "i-2", "id": "h-1", "provider": "github", "identity_data": {}, "email": "dev@example.com" },
                    { "identity_id": "i-3", "id": "e-1", "provider": "email", "identity_data": { "email": EMAIL } },
                ],
            })
            .to_string()
        });

        let profile = auth.profile(&Secret::new("access"), &cid()).unwrap();

        assert_eq!(
            profile,
            Profile {
                user_id: "user-1".to_owned(),
                display_name: Some("Ada Lovelace".to_owned()),
                email: Some(EMAIL.to_owned()),
                identities: vec![
                    LinkedIdentity {
                        identity_id: "i-1".to_owned(),
                        provider: Provider::Google,
                        email: Some(EMAIL.to_owned()),
                    },
                    LinkedIdentity {
                        identity_id: "i-2".to_owned(),
                        provider: Provider::GitHub,
                        email: Some("dev@example.com".to_owned()),
                    },
                ],
                avatar_url: None,
            }
        );
        assert!(!format!("{profile:?}").contains("pictures"));
    }

    /// The profile picture comes from `avatar_url`, else `picture`, and only from an allowed image host.
    fn avatar_of(metadata: serde_json::Value) -> Option<String> {
        let (auth, _seen) = serve(200, "", |_| {
            json!({ "id": "user-1", "user_metadata": metadata }).to_string()
        });
        auth.profile(&Secret::new("access"), &cid())
            .unwrap()
            .avatar_url
    }

    #[test]
    fn the_profile_picture_is_kept_only_from_an_allowed_image_host() {
        let google = "https://lh3.googleusercontent.com/a/photo=s96-c";
        let github = "https://avatars.githubusercontent.com/u/1?v=4";
        assert_eq!(
            avatar_of(json!({ "avatar_url": github })).as_deref(),
            Some(github)
        );
        assert_eq!(
            avatar_of(json!({ "picture": google })).as_deref(),
            Some(google)
        );
        assert_eq!(
            avatar_of(json!({ "avatar_url": "https://evil.com/?x=lh3.googleusercontent.com", "picture": google }))
                .as_deref(),
            Some(google)
        );
        for refused in [
            "http://lh3.googleusercontent.com/a",
            "https://lh3.googleusercontent.com.evil.com/",
            "https://evil.com/?x=lh3.googleusercontent.com",
            "https://lh3.googleusercontent.com@evil.com/",
        ] {
            assert_eq!(
                avatar_of(json!({ "avatar_url": refused, "picture": refused })),
                None
            );
        }
        assert_eq!(avatar_of(json!({})), None);
    }

    #[test]
    fn an_expired_token_on_the_profile_ends_the_session() {
        let error = refused(403, "bad_jwt", |auth| {
            auth.profile(&Secret::new("access"), &cid()).unwrap_err()
        });
        assert_eq!(error.code(), SESSION_EXPIRED);
    }

    #[test]
    fn a_service_that_does_not_answer_is_unreachable() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);

        let error = SupabaseAuth::new(base, KEY)
            .availability(&cid())
            .unwrap_err();

        assert_eq!(error.code(), UNREACHABLE);
        assert!(!error.message().contains("127.0.0.1"));
    }

    #[test]
    fn an_unexpected_failure_names_only_the_status_and_code() {
        let error = refused(500, "unexpected_failure", |auth| {
            auth.availability(&cid()).unwrap_err()
        });
        assert_eq!(error.code(), SERVICE_FAILED);
        assert!(error.message().contains("500") && error.message().contains("unexpected_failure"));
    }
}
