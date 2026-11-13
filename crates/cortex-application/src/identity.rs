//! The person's Cortex account (ADR 0038, WIT-32): signing in with Google or GitHub in the browser, the session it
//! gives, linking and removing sign-in methods, and signing out.
//!
//! The session lives outside the Core and survives workspace switches. Tokens stay here and in the session store:
//! the account view never carries one, and logs only name the provider and an error code.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::{
    AvatarPort, BrowserPort, CALLBACK_PATH, Callback, CallbackPage, IdentityProviderPort,
    LOGIN_TIMEOUT, LoopbackPort, Profile, Provider, Session, SessionStore, TokenGrant,
    UnlinkRefusal, judge_callback, may_unlink,
};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{ClockPort, IdPort, LogLevel, LogPort, LogRecord, SecretPort};
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;

use crate::oauth::code_challenge_s256;

const MODULE: &str = "application.identity";

/// What the account service is built over; the composition root provides it.
pub struct IdentityDeps {
    pub provider: Arc<dyn IdentityProviderPort>,
    pub store: Arc<dyn SessionStore>,
    pub browser: Arc<dyn BrowserPort>,
    pub loopback: Arc<dyn LoopbackPort>,
    pub avatars: Arc<dyn AvatarPort>,
    pub secrets: Arc<dyn SecretPort>,
    pub clock: Arc<dyn ClockPort>,
    pub ids: Arc<dyn IdPort>,
    pub log: Arc<dyn LogPort>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountState {
    SignedOut,
    SignedIn,
}

/// The account as the desktop shows it. It never holds a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountView {
    pub state: AccountState,
    pub profile: Option<Profile>,
    /// Whether the session is kept for the next run; otherwise it lasts until Cortex closes.
    pub remembered: bool,
    /// The session just ended because the account service would not renew it. Reported once.
    pub expired: bool,
    /// Access to GitHub repositories is a separate authorization, never given by signing in.
    pub github_repositories_connected: bool,
}

/// The session of this run, read from the store on first use.
#[derive(Default)]
struct Held {
    loaded: bool,
    session: Option<Session>,
    remembered: bool,
    /// The account service ended the session; the next `status` says so once.
    expired: bool,
    /// The profile was read again from the account service in this run (a kept one may be older than this build).
    synced: bool,
}

/// What a browser attempt is for.
enum Purpose {
    SignIn,
    /// Linking another method to the account of this access token.
    Link(Secret),
}

/// The person's account: one browser attempt at a time, and the session it leaves.
pub struct IdentityService {
    deps: IdentityDeps,
    held: Mutex<Held>,
    /// The cancel flag of the attempt in progress.
    attempt: Mutex<Option<Arc<AtomicBool>>>,
    /// The last picture fetched: its address and its `data:` URI.
    avatar: Mutex<Option<(String, String)>>,
}

impl IdentityService {
    pub fn new(deps: IdentityDeps) -> Self {
        Self {
            deps,
            held: Mutex::default(),
            attempt: Mutex::default(),
            avatar: Mutex::default(),
        }
    }

    /// The account, renewing the session first when its access token is about to expire. A renewal the account
    /// service refuses signs out (`expired`); one that cannot reach it keeps the session as it is.
    pub fn status(&self) -> Result<AccountView, CortexError> {
        let correlation_id = self.correlation_id();
        let mut held = lock(&self.held);
        match self.refresh_if_due(&mut held, &correlation_id) {
            Ok(()) => {}
            Err(error) if matches!(error.code(), "auth.session_expired" | "auth.unreachable") => {}
            Err(error) => return Err(error),
        }
        self.sync_profile(&mut held, &correlation_id);
        let expired = std::mem::take(&mut held.expired);
        Ok(view(&held, expired))
    }

    /// Reads the profile of a kept session again from the account service, once per run, so a name, an email or a
    /// picture changed since it was kept shows. Only one attempt is made: offline, the kept profile stays.
    fn sync_profile(&self, held: &mut Held, correlation_id: &CorrelationId) {
        let Some(session) = held.session.as_ref().filter(|_| !held.synced) else {
            return;
        };
        held.synced = true;
        match self
            .deps
            .provider
            .profile(&session.access_token, correlation_id)
        {
            Ok(profile) if profile.user_id == session.profile.user_id => {
                if profile != session.profile {
                    let mut updated = session.clone();
                    updated.profile = profile;
                    self.keep(held, updated, correlation_id);
                    held.synced = true;
                }
            }
            Ok(_) => {}
            Err(error) => {
                let _ = self.ended(held, error, correlation_id);
            }
        }
    }

    /// Signs in with `provider` in the browser and waits until the person finishes, cancels or the time runs out.
    /// A session already there is replaced only once the new one is in hand.
    pub fn sign_in(&self, provider: Provider) -> Result<AccountView, CortexError> {
        let correlation_id = self.correlation_id();
        let (grant, profile) = self.attempt(provider, Purpose::SignIn, &correlation_id)?;
        let session = session_from(grant, profile, self.deps.clock.now());
        let (account, previous) = {
            let mut held = lock(&self.held);
            // A kept session not read yet is still replaced, so it is read first to be revoked below, and renewed when
            // due: the service refuses to end a session with an expired access token. Failures only mean no revoke.
            let _ = self.refresh_if_due(&mut held, &correlation_id);
            let previous = held.session.take().map(|session| session.access_token);
            self.keep(&mut held, session, &correlation_id);
            held.synced = true;
            (view(&held, false), previous)
        };
        self.log(
            LogLevel::Info,
            "identity.sign_in_succeeded",
            Some(provider),
            None,
            &correlation_id,
        );
        // Switching accounts (or signing in again) ends the replaced session on the service too, best effort and
        // outside the lock: the new session is kept whatever happens.
        if let Some(previous) = previous
            && let Err(error) = self.deps.provider.sign_out(&previous, &correlation_id)
        {
            self.log(
                LogLevel::Warn,
                "identity.previous_session_not_revoked",
                None,
                Some(error.code()),
                &correlation_id,
            );
        }
        Ok(account)
    }

    /// The signed-in person's picture as a `data:` URI, or `None` when signed out, when the profile has none or when
    /// it cannot be fetched (logged with its error code only). It is fetched once per address, with no lock held.
    pub fn avatar(&self) -> Result<Option<String>, CortexError> {
        let correlation_id = self.correlation_id();
        let url = {
            let mut held = lock(&self.held);
            self.load(&mut held, &correlation_id)?;
            held.session
                .as_ref()
                .and_then(|session| session.profile.avatar_url.clone())
        };
        let Some(url) = url else {
            return Ok(None);
        };
        if let Some((cached, uri)) = &*lock(&self.avatar)
            && *cached == url
        {
            return Ok(Some(uri.clone()));
        }
        match self.deps.avatars.fetch(&url, &correlation_id) {
            Ok(avatar) => {
                let uri = format!("data:{};base64,{}", avatar.mime, base64(&avatar.bytes));
                *lock(&self.avatar) = Some((url, uri.clone()));
                Ok(Some(uri))
            }
            Err(error) => {
                self.log(
                    LogLevel::Warn,
                    "identity.avatar_unavailable",
                    None,
                    Some(error.code()),
                    &correlation_id,
                );
                Ok(None)
            }
        }
    }

    /// Links `provider` to the signed-in account in the browser. The browser must come back with the same account:
    /// anything else is rejected and the session stays as it was.
    pub fn link(&self, provider: Provider) -> Result<AccountView, CortexError> {
        let correlation_id = self.correlation_id();
        let access_token = {
            let mut held = lock(&self.held);
            self.refresh_if_due(&mut held, &correlation_id)?;
            let session = held
                .session
                .as_ref()
                .ok_or_else(|| not_signed_in(&correlation_id))?;
            if session.profile.identity(provider).is_some() {
                return Err(failure(
                    "auth.already_linked",
                    ErrorCategory::User,
                    format!(
                        "{} is already a sign-in method of this account.",
                        provider.label()
                    ),
                    "Nothing to do: you can already sign in with it.",
                    &correlation_id,
                ));
            }
            session.access_token.clone()
        };
        let (grant, profile) =
            self.attempt(provider, Purpose::Link(access_token), &correlation_id)?;
        let mut held = lock(&self.held);
        let current = held
            .session
            .as_ref()
            .map(|session| session.profile.user_id.as_str());
        if current != Some(grant.user_id.as_str()) {
            let error = match current {
                None => not_signed_in(&correlation_id),
                Some(_) => failure(
                    "auth.account_mismatch",
                    ErrorCategory::Integration,
                    "The browser signed in to a different account, so nothing was linked.",
                    "Sign in to the provider with the account you want to link, then try again.",
                    &correlation_id,
                ),
            };
            // The other account's new session is of no use here; revoking it is best effort.
            let _ = self
                .deps
                .provider
                .sign_out(&grant.access_token, &correlation_id);
            self.log(
                LogLevel::Warn,
                "identity.sign_in_failed",
                Some(provider),
                Some(error.code()),
                &correlation_id,
            );
            return Err(error);
        }
        let session = session_from(grant, profile, self.deps.clock.now());
        self.keep(&mut held, session, &correlation_id);
        self.log(
            LogLevel::Info,
            "identity.linked",
            Some(provider),
            None,
            &correlation_id,
        );
        Ok(view(&held, false))
    }

    /// Removes the sign-in method `identity_id`, unless it is the account's last one.
    pub fn unlink(&self, identity_id: &str) -> Result<AccountView, CortexError> {
        let correlation_id = self.correlation_id();
        let mut held = lock(&self.held);
        self.refresh_if_due(&mut held, &correlation_id)?;
        let mut session = held
            .session
            .clone()
            .ok_or_else(|| not_signed_in(&correlation_id))?;
        may_unlink(&session.profile, identity_id).map_err(|refusal| match refusal {
            UnlinkRefusal::NotLinked => failure(
                "auth.identity_not_found",
                ErrorCategory::User,
                "This sign-in method is not linked to the account.",
                "Reopen the account page to see the current methods.",
                &correlation_id,
            ),
            UnlinkRefusal::LastMethod => failure(
                "auth.last_method",
                ErrorCategory::User,
                "This is the only way left to sign in to the account, so it cannot be removed.",
                "Link another sign-in method first.",
                &correlation_id,
            ),
        })?;
        let provider = session
            .profile
            .identities
            .iter()
            .find(|identity| identity.identity_id == identity_id)
            .map(|identity| identity.provider);
        if let Err(error) =
            self.deps
                .provider
                .unlink(&session.access_token, identity_id, &correlation_id)
        {
            return Err(self.ended(&mut held, error, &correlation_id));
        }
        match self
            .deps
            .provider
            .profile(&session.access_token, &correlation_id)
        {
            Ok(profile) => session.profile = profile,
            Err(error) if error.code() == "auth.session_expired" => {
                return Err(self.ended(&mut held, error, &correlation_id));
            }
            // The method is gone on the service either way.
            Err(_) => session
                .profile
                .identities
                .retain(|identity| identity.identity_id != identity_id),
        }
        self.keep(&mut held, session, &correlation_id);
        self.log(
            LogLevel::Info,
            "identity.unlinked",
            provider,
            None,
            &correlation_id,
        );
        Ok(view(&held, false))
    }

    /// Signs out: the account service is asked to end the session (best effort), and the session is always removed
    /// here. Nothing else (projects, agents, settings) is touched.
    pub fn sign_out(&self) -> Result<AccountView, CortexError> {
        let correlation_id = self.correlation_id();
        let mut held = lock(&self.held);
        // A session that cannot be read or renewed is still removed below.
        let _ = self.refresh_if_due(&mut held, &correlation_id);
        let revoke_failure = held.session.as_ref().and_then(|session| {
            self.deps
                .provider
                .sign_out(&session.access_token, &correlation_id)
                .err()
                .map(|error| error.code())
        });
        *held = Held {
            loaded: true,
            ..Held::default()
        };
        let cleared = self.deps.store.clear(&correlation_id);
        self.log(
            LogLevel::Info,
            "identity.signed_out",
            None,
            revoke_failure,
            &correlation_id,
        );
        cleared?;
        Ok(view(&held, false))
    }

    /// Cancels the browser attempt in progress; `false` when there is none.
    pub fn cancel(&self) -> bool {
        match &*lock(&self.attempt) {
            Some(cancelled) => {
                cancelled.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    fn correlation_id(&self) -> CorrelationId {
        CorrelationId::generate(self.deps.ids.as_ref())
    }

    /// Loads the session on first use, and renews it when its access token is about to expire. A renewal the
    /// service refuses ends the session here too and returns its `auth.session_expired`.
    fn refresh_if_due(
        &self,
        held: &mut Held,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.load(held, correlation_id)?;
        let now = self.deps.clock.now();
        let Some(session) = held
            .session
            .as_ref()
            .filter(|session| session.needs_refresh(now))
        else {
            return Ok(());
        };
        match self
            .deps
            .provider
            .refresh(&session.refresh_token, correlation_id)
        {
            Ok(grant) => {
                let renewed = session_from(grant, session.profile.clone(), now);
                self.keep(held, renewed, correlation_id);
                Ok(())
            }
            Err(error) => Err(self.ended(held, error, correlation_id)),
        }
    }

    /// Reads the kept session on first use; a record this user cannot read counts as none.
    fn load(&self, held: &mut Held, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if !held.loaded {
            held.session = match self.deps.store.load(correlation_id) {
                Ok(session) => session,
                // The record stays where it is; signing in again overwrites it.
                Err(error) if error.code() == "auth.session_unreadable" => {
                    self.log(
                        LogLevel::Warn,
                        "identity.session_unreadable",
                        None,
                        Some(error.code()),
                        correlation_id,
                    );
                    None
                }
                Err(error) => return Err(error),
            };
            held.remembered = held.session.is_some();
            held.loaded = true;
        }
        Ok(())
    }

    /// Ends the session here when the account service says it has ended (`auth.session_expired`), and gives the
    /// error back.
    fn ended(
        &self,
        held: &mut Held,
        error: CortexError,
        correlation_id: &CorrelationId,
    ) -> CortexError {
        if error.code() == "auth.session_expired" {
            *held = Held {
                loaded: true,
                expired: true,
                ..Held::default()
            };
            // A record left behind only holds tokens the service already refused.
            let _ = self.deps.store.clear(correlation_id);
            self.log(
                LogLevel::Info,
                "identity.session_expired",
                None,
                Some(error.code()),
                correlation_id,
            );
        }
        error
    }

    /// Makes `session` the current one and keeps it in the store; one the store cannot keep lasts for this run.
    fn keep(&self, held: &mut Held, session: Session, correlation_id: &CorrelationId) {
        held.remembered = match self.deps.store.save(&session, correlation_id) {
            Ok(()) => true,
            Err(error) => {
                self.log(
                    LogLevel::Warn,
                    "identity.session_not_remembered",
                    None,
                    Some(error.code()),
                    correlation_id,
                );
                false
            }
        };
        held.session = Some(session);
        held.loaded = true;
        held.expired = false;
    }

    /// One browser attempt, logged as a sign-in; only one runs at a time.
    fn attempt(
        &self,
        provider: Provider,
        purpose: Purpose,
        correlation_id: &CorrelationId,
    ) -> Result<(TokenGrant, Profile), CortexError> {
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut slot = lock(&self.attempt);
            if slot.is_some() {
                return Err(failure(
                    "auth.in_progress",
                    ErrorCategory::User,
                    "A sign-in is already in progress.",
                    "Finish it in the browser or cancel it first.",
                    correlation_id,
                ));
            }
            *slot = Some(Arc::clone(&cancelled));
        }
        let _ends = AttemptEnds(&self.attempt);
        self.log(
            LogLevel::Info,
            "identity.sign_in_started",
            Some(provider),
            None,
            correlation_id,
        );
        let outcome = self.run(provider, &purpose, &cancelled, correlation_id);
        if let Err(error) = &outcome {
            let (level, event) = if error.code() == "auth.cancelled" {
                (LogLevel::Info, "identity.sign_in_cancelled")
            } else {
                (LogLevel::Warn, "identity.sign_in_failed")
            };
            self.log(
                level,
                event,
                Some(provider),
                Some(error.code()),
                correlation_id,
            );
        }
        outcome
    }

    fn run(
        &self,
        provider: Provider,
        purpose: &Purpose,
        cancelled: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<(TokenGrant, Profile), CortexError> {
        if !self
            .deps
            .provider
            .availability(correlation_id)?
            .allows(provider)
        {
            return Err(failure(
                "auth.provider_unavailable",
                ErrorCategory::Integration,
                format!(
                    "Signing in with {} is not available right now.",
                    provider.label()
                ),
                "Try again later, or use another sign-in method.",
                correlation_id,
            ));
        }
        let state = self.deps.secrets.new_secret();
        let verifier = self.deps.secrets.new_secret();
        let challenge = code_challenge_s256(verifier.expose());
        let mut callback = self.deps.loopback.listen(correlation_id)?;
        let redirect_uri = format!(
            "{}{CALLBACK_PATH}{}",
            callback.redirect_base(),
            state.expose()
        );
        let url = match purpose {
            Purpose::SignIn => self
                .deps
                .provider
                .sign_in_url(provider, &redirect_uri, &challenge),
            Purpose::Link(access_token) => self
                .deps
                .provider
                .link_url(
                    access_token,
                    provider,
                    &redirect_uri,
                    &challenge,
                    correlation_id,
                )
                .map_err(|error| self.ended(&mut lock(&self.held), error, correlation_id))?,
        };
        // A cancel during the calls above must not still open the provider's page.
        if cancelled.load(Ordering::SeqCst) {
            return Err(cancelled_error(correlation_id));
        }
        self.deps.browser.open(&url, correlation_id)?;

        let deadline = Instant::now() + LOGIN_TIMEOUT;
        let is_cancelled = || cancelled.load(Ordering::SeqCst);
        let code = loop {
            let Some(target) = callback.next(deadline, &is_cancelled)? else {
                return Err(if is_cancelled() {
                    cancelled_error(correlation_id)
                } else {
                    failure(
                        "auth.timed_out",
                        ErrorCategory::User,
                        "The sign-in was not finished in the browser in time.",
                        "Sign in again and finish in the browser within 5 minutes.",
                        correlation_id,
                    )
                });
            };
            match judge_callback(&target, &state) {
                Err(_) => callback.answer(CallbackPage::NotFound),
                Ok(Callback::Code(code)) => {
                    callback.answer(CallbackPage::Done);
                    break code;
                }
                Ok(Callback::Cancelled) => {
                    callback.answer(CallbackPage::Failed);
                    return Err(cancelled_error(correlation_id));
                }
                Ok(Callback::Failed { error }) => {
                    callback.answer(CallbackPage::Failed);
                    return Err(callback_error(provider, &error, correlation_id));
                }
            }
        };
        let grant = self
            .deps
            .provider
            .exchange(&code, &verifier, correlation_id)?;
        let profile = self
            .deps
            .provider
            .profile(&grant.access_token, correlation_id)?;
        Ok((grant, profile))
    }

    fn log(
        &self,
        level: LogLevel,
        event: &'static str,
        provider: Option<Provider>,
        code: Option<&'static str>,
        correlation_id: &CorrelationId,
    ) {
        let mut record = LogRecord::new(level, MODULE, event, correlation_id);
        if let Some(provider) = provider {
            record = record.field("provider", provider.as_str());
        }
        if let Some(code) = code {
            record = record.field("code", code);
        }
        self.deps.log.log(record);
    }
}

/// Frees the attempt slot when the attempt ends, however it ends.
struct AttemptEnds<'a>(&'a Mutex<Option<Arc<AtomicBool>>>);

impl Drop for AttemptEnds<'_> {
    fn drop(&mut self) {
        *lock(self.0) = None;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn session_from(grant: TokenGrant, profile: Profile, now: Timestamp) -> Session {
    Session {
        expires_at: grant.expires_at(now),
        access_token: grant.access_token,
        refresh_token: grant.refresh_token,
        profile,
    }
}

fn view(held: &Held, expired: bool) -> AccountView {
    let profile = held.session.as_ref().map(|session| session.profile.clone());
    AccountView {
        state: if profile.is_some() {
            AccountState::SignedIn
        } else {
            AccountState::SignedOut
        },
        remembered: profile.is_some() && held.remembered,
        profile,
        expired,
        github_repositories_connected: false,
    }
}

/// Standard base64 with padding (RFC 4648 section 4), for `data:` URIs.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |group, (index, byte)| {
                group | (u32::from(*byte) << (16 - 8 * index))
            });
        // A chunk of n bytes fills n + 1 sextets; the rest is padding.
        for index in 0..4 {
            text.push(if index <= chunk.len() {
                char::from(ALPHABET[((group >> (18 - 6 * index)) & 0x3F) as usize])
            } else {
                '='
            });
        }
    }
    text
}

fn failure(
    code: &'static str,
    category: ErrorCategory,
    message: impl Into<String>,
    remediation: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, category, message, correlation_id).with_remediation(remediation)
}

fn not_signed_in(correlation_id: &CorrelationId) -> CortexError {
    failure(
        "auth.not_signed_in",
        ErrorCategory::User,
        "You are not signed in.",
        "Sign in first.",
        correlation_id,
    )
}

fn cancelled_error(correlation_id: &CorrelationId) -> CortexError {
    failure(
        "auth.cancelled",
        ErrorCategory::User,
        "The sign-in was cancelled.",
        "Sign in again when you are ready.",
        correlation_id,
    )
}

/// The error for a callback that carried `error`, the account service's or provider's error code.
fn callback_error(provider: Provider, error: &str, correlation_id: &CorrelationId) -> CortexError {
    match error {
        "identity_already_exists" => failure(
            "auth.identity_in_use",
            ErrorCategory::User,
            format!(
                "This {} account already belongs to another Cortex account.",
                provider.label()
            ),
            "Sign in with that account instead, or use another account at the provider.",
            correlation_id,
        ),
        "email_not_confirmed" => failure(
            "auth.email_not_confirmed",
            ErrorCategory::User,
            format!(
                "{} has not confirmed the email of this account.",
                provider.label()
            ),
            "Confirm the email with the provider first, then try again.",
            correlation_id,
        ),
        "manual_linking_disabled" => failure(
            "auth.linking_unavailable",
            ErrorCategory::Integration,
            "Linking sign-in methods is not available right now.",
            "Try again later.",
            correlation_id,
        ),
        "provider_disabled" => failure(
            "auth.provider_unavailable",
            ErrorCategory::Integration,
            format!(
                "Signing in with {} is not available right now.",
                provider.label()
            ),
            "Try again later, or use another sign-in method.",
            correlation_id,
        ),
        // `error` is an error code made of letters, digits and `_` only (see `judge_callback`).
        _ => failure(
            "auth.callback_failed",
            ErrorCategory::Integration,
            format!("The account service could not finish the sign-in ({error})."),
            "Try again.",
            correlation_id,
        ),
    }
}

#[cfg(test)]
mod tests;
