//! The person's identity in Cortex (ADR 0038, WIT-32): signing in with Google or GitHub through the Cortex account
//! service, the session it gives, the profile kept with it and the sign-in methods linked to the account.
//!
//! Signing in is optional: nothing local depends on it. Signing in with GitHub proves who the person is and nothing
//! else; access to GitHub repositories is a separate authorization (session 06) that nothing here asks for or keeps.

use std::time::{Duration, Instant};

use crate::error::CortexError;
use crate::ids::CorrelationId;
use crate::percent::percent_decode;
use crate::secret::Secret;
use crate::time::Timestamp;

/// How long a sign-in waits for the person to finish in the browser.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// A session whose access token has less than this left is renewed before it is used.
pub const REFRESH_MARGIN_MILLIS: i64 = 60_000;

/// The path the account service sends the browser back to, on the loopback listener of one attempt. The attempt's
/// state follows it as the last segment, so a callback can only be the attempt's own.
pub const CALLBACK_PATH: &str = "/callback/";

/// Where a person can sign in from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    Google,
    GitHub,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Google, Self::GitHub];

    /// The provider's name for the account service and the desktop.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Google => "google",
            Self::GitHub => "github",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.as_str() == name)
    }

    /// How the provider is named to the person.
    pub fn label(self) -> &'static str {
        match self {
            Self::Google => "Google",
            Self::GitHub => "GitHub",
        }
    }
}

/// Whether `scope` may be asked for when signing in with `provider`: only who the person is and their email. Cortex
/// asks for no scope of its own (the account service asks for these), and a repository scope is never one of them.
pub fn login_scope_allowed(provider: Provider, scope: &str) -> bool {
    match provider {
        Provider::GitHub => matches!(scope, "read:user" | "user:email"),
        Provider::Google => matches!(
            scope,
            "openid"
                | "email"
                | "profile"
                | "https://www.googleapis.com/auth/userinfo.email"
                | "https://www.googleapis.com/auth/userinfo.profile"
        ),
    }
}

/// A sign-in method linked to the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedIdentity {
    /// The account service's id of the link, used to remove it.
    pub identity_id: String,
    pub provider: Provider,
    /// The email the provider vouched for, when it gave one.
    pub email: Option<String>,
}

/// What Cortex keeps about the person: only what the account page shows. It comes from the account service, which
/// took it from the providers; nothing in it overrides a local preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub user_id: String,
    pub display_name: Option<String>,
    pub email: Option<String>,
    /// The Google and GitHub sign-in methods; links of other kinds are not listed.
    pub identities: Vec<LinkedIdentity>,
    /// The provider's picture of the person, only when `avatar_url_allowed` accepts it. Fetched by Rust alone
    /// (`AvatarPort`): the window never gets the address, only the image.
    pub avatar_url: Option<String>,
}

impl Profile {
    pub fn identity(&self, provider: Provider) -> Option<&LinkedIdentity> {
        self.identities
            .iter()
            .find(|identity| identity.provider == provider)
    }
}

/// The hosts a profile picture may come from: Google's and GitHub's image servers, nothing else.
pub const AVATAR_HOSTS: [&str; 5] = [
    "lh3.googleusercontent.com",
    "lh4.googleusercontent.com",
    "lh5.googleusercontent.com",
    "lh6.googleusercontent.com",
    "avatars.githubusercontent.com",
];

/// Whether `url` is an `https://` address whose host is exactly one of `AVATAR_HOSTS`, with no user info, port or
/// anything that could make a client read the host differently.
pub fn avatar_url_allowed(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    url.bytes()
        .all(|byte| byte.is_ascii_graphic() && byte != b'\\')
        && AVATAR_HOSTS.contains(&host)
}

/// A profile picture as fetched: its type, read from its first bytes, and the bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Avatar {
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

/// Fetches a profile picture from an address `avatar_url_allowed` accepts.
pub trait AvatarPort: Send + Sync {
    fn fetch(&self, url: &str, correlation_id: &CorrelationId) -> Result<Avatar, CortexError>;
}

/// A signed-in session: short-lived access token, the refresh token that renews it, and the profile.
#[derive(Debug, Clone)]
pub struct Session {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub expires_at: Timestamp,
    pub profile: Profile,
}

impl Session {
    /// Whether the access token is about to expire, or has, at `now`.
    pub fn needs_refresh(&self, now: Timestamp) -> bool {
        self.expires_at.as_unix_millis() - now.as_unix_millis() < REFRESH_MARGIN_MILLIS
    }
}

/// What the account service gives for an authorization code or a refresh token. Tokens of the provider itself
/// (a Google or GitHub token) are never part of it: they are not kept.
#[derive(Debug, Clone)]
pub struct TokenGrant {
    pub access_token: Secret,
    pub refresh_token: Secret,
    pub expires_in_secs: i64,
    pub user_id: String,
}

impl TokenGrant {
    pub fn expires_at(&self, now: Timestamp) -> Timestamp {
        Timestamp::from_unix_millis(
            now.as_unix_millis() + self.expires_in_secs.saturating_mul(1000),
        )
    }
}

/// Why a sign-in method cannot be removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlinkRefusal {
    NotLinked,
    /// It is the only way left to sign in to the account.
    LastMethod,
}

/// Whether the method `identity_id` may be removed from the account: it must be linked and not the last one.
pub fn may_unlink(profile: &Profile, identity_id: &str) -> Result<(), UnlinkRefusal> {
    if !profile
        .identities
        .iter()
        .any(|identity| identity.identity_id == identity_id)
    {
        return Err(UnlinkRefusal::NotLinked);
    }
    if profile.identities.len() < 2 {
        return Err(UnlinkRefusal::LastMethod);
    }
    Ok(())
}

/// A callback of the attempt in progress.
#[derive(Debug, Clone)]
pub enum Callback {
    /// The authorization code, to exchange with the attempt's verifier.
    Code(Secret),
    /// The person declined at the provider.
    Cancelled,
    /// The account service or the provider failed; `error` is its error code only (its description may repeat what
    /// the person typed, so it is not kept).
    Failed { error: String },
}

/// A request to the loopback listener that is not the attempt's callback: it is answered "not found" and the
/// attempt goes on waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotOurs;

/// Judges the request-target `target` (`/callback/<state>?code=…`) the loopback listener received for the attempt
/// whose state is `state`. Anything but the attempt's own path with exactly one of `code` or `error` is not ours.
pub fn judge_callback(target: &str, state: &Secret) -> Result<Callback, NotOurs> {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let given = path.strip_prefix(CALLBACK_PATH).ok_or(NotOurs)?;
    if !state.matches(given) {
        return Err(NotOurs);
    }
    let mut code = None;
    let mut error = None;
    let mut error_code = None;
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
        let value = percent_decode(value, true).ok_or(NotOurs)?;
        let slot = match name {
            "code" => &mut code,
            "error" => &mut error,
            "error_code" => &mut error_code,
            _ => continue,
        };
        if slot.replace(value).is_some() {
            return Err(NotOurs);
        }
    }
    match (code, error_code.or(error)) {
        (Some(code), None) if !code.is_empty() => Ok(Callback::Code(Secret::new(code))),
        (None, Some(error)) if error == "access_denied" => Ok(Callback::Cancelled),
        (None, Some(error)) if !error.is_empty() => Ok(Callback::Failed {
            error: error
                .chars()
                .filter(|character| character.is_ascii_alphanumeric() || *character == '_')
                .take(64)
                .collect(),
        }),
        _ => Err(NotOurs),
    }
}

/// Which providers the account service accepts sign-ins from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProviderAvailability {
    pub google: bool,
    pub github: bool,
}

impl ProviderAvailability {
    pub fn allows(self, provider: Provider) -> bool {
        match provider {
            Provider::Google => self.google,
            Provider::GitHub => self.github,
        }
    }
}

/// The Cortex account service (Supabase Auth). It holds the providers' client secrets, so the desktop holds none.
pub trait IdentityProviderPort: Send + Sync {
    fn availability(&self, correlation_id: &CorrelationId)
    -> Result<ProviderAvailability, CortexError>;
    /// Where the browser starts a sign-in with `provider` (PKCE, S256).
    fn sign_in_url(&self, provider: Provider, redirect_uri: &str, code_challenge: &str) -> String;
    /// Where the browser starts linking `provider` to the signed-in account.
    fn link_url(
        &self,
        access_token: &Secret,
        provider: Provider,
        redirect_uri: &str,
        code_challenge: &str,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError>;
    fn exchange(
        &self,
        code: &Secret,
        verifier: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError>;
    fn refresh(
        &self,
        refresh_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError>;
    /// The profile of the access token's account; the service validates the token.
    fn profile(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<Profile, CortexError>;
    fn unlink(
        &self,
        access_token: &Secret,
        identity_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    /// Revokes the session of `access_token` on the service.
    fn sign_out(&self, access_token: &Secret, correlation_id: &CorrelationId)
    -> Result<(), CortexError>;
}

/// Where the session is kept between runs: sealed for this OS user, or nowhere.
pub trait SessionStore: Send + Sync {
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<Session>, CortexError>;
    fn save(&self, session: &Session, correlation_id: &CorrelationId) -> Result<(), CortexError>;
    fn clear(&self, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// The person's default browser.
pub trait BrowserPort: Send + Sync {
    fn open(&self, url: &str, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// A loopback listener for one attempt's callback (RFC 8252).
pub trait LoopbackPort: Send + Sync {
    fn listen(&self, correlation_id: &CorrelationId) -> Result<Box<dyn LoopbackCallback>, CortexError>;
}

/// The page the browser is shown after a callback. It never repeats anything of the request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallbackPage {
    Done,
    Failed,
    NotFound,
}

pub trait LoopbackCallback: Send {
    /// `http://127.0.0.1:<port>`.
    fn redirect_base(&self) -> String;
    /// The request-target of the next GET, or `None` once `deadline` passed or `cancelled()` became true.
    fn next(
        &mut self,
        deadline: Instant,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<String>, CortexError>;
    /// Answers the request `next` returned, and closes it.
    fn answer(&mut self, page: CallbackPage);
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn state() -> Secret {
        Secret::new(STATE)
    }

    fn judge(target: &str) -> Result<Callback, NotOurs> {
        judge_callback(target, &state())
    }

    fn identity(id: &str, provider: Provider) -> LinkedIdentity {
        LinkedIdentity {
            identity_id: id.to_owned(),
            provider,
            email: None,
        }
    }

    fn profile(identities: Vec<LinkedIdentity>) -> Profile {
        Profile {
            user_id: "user-1".to_owned(),
            display_name: None,
            email: None,
            identities,
            avatar_url: None,
        }
    }

    #[test]
    fn the_attempts_own_callback_gives_its_code() {
        match judge(&format!("/callback/{STATE}?code=abc-123")) {
            Ok(Callback::Code(code)) => assert_eq!(code.expose(), "abc-123"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_callback_with_another_state_or_path_is_not_ours() {
        let other = "f".repeat(64);
        for target in [
            format!("/callback/{other}?code=abc"),
            format!("/callback/{}?code=abc", &STATE[..63]),
            format!("/callback/{STATE}x?code=abc"),
            format!("/other/{STATE}?code=abc"),
            "/callback/?code=abc".to_owned(),
            "/favicon.ico".to_owned(),
            format!("/callback/{STATE}/?code=abc"),
        ] {
            assert_eq!(judge(&target).unwrap_err(), NotOurs, "{target}");
        }
    }

    #[test]
    fn a_callback_with_no_answer_two_answers_a_repeat_or_a_bad_escape_is_not_ours() {
        for query in [
            "",
            "code=",
            "code=a&error=server_error",
            "code=a&code=b",
            "error=a&error=b",
            "code=%zz",
            "error=",
        ] {
            let target = format!("/callback/{STATE}?{query}");
            assert_eq!(judge(&target).unwrap_err(), NotOurs, "{query}");
        }
    }

    #[test]
    fn declining_at_the_provider_is_a_cancellation_and_other_errors_keep_only_their_code() {
        assert!(matches!(
            judge(&format!("/callback/{STATE}?error=access_denied&error_description=User+denied")),
            Ok(Callback::Cancelled)
        ));
        match judge(&format!(
            "/callback/{STATE}?error=server_error&error_code=identity_already_exists&error_description=Identity+is+already+linked+to+person%40example.com"
        )) {
            Ok(Callback::Failed { error }) => assert_eq!(error, "identity_already_exists"),
            other => panic!("{other:?}"),
        }
        match judge(&format!("/callback/{STATE}?error=%3Cscript%3Ebad")) {
            Ok(Callback::Failed { error }) => assert_eq!(error, "scriptbad"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_code_never_shows_in_debug_output() {
        let callback = judge(&format!("/callback/{STATE}?code=very-secret-code")).unwrap();
        assert!(!format!("{callback:?}").contains("very-secret-code"));
    }

    #[test]
    fn only_identity_and_email_scopes_are_allowed_at_sign_in() {
        assert!(login_scope_allowed(Provider::GitHub, "user:email"));
        assert!(login_scope_allowed(Provider::GitHub, "read:user"));
        for scope in ["repo", "public_repo", "read:org", "workflow", "write:repo_hook", "admin:org", "gist", ""] {
            assert!(!login_scope_allowed(Provider::GitHub, scope), "{scope}");
        }
        for scope in ["openid", "email", "profile"] {
            assert!(login_scope_allowed(Provider::Google, scope), "{scope}");
        }
        assert!(!login_scope_allowed(
            Provider::Google,
            "https://www.googleapis.com/auth/drive"
        ));
    }

    #[test]
    fn the_last_sign_in_method_cannot_be_removed() {
        let one = profile(vec![identity("g", Provider::Google)]);
        assert_eq!(may_unlink(&one, "g"), Err(UnlinkRefusal::LastMethod));
        assert_eq!(may_unlink(&one, "x"), Err(UnlinkRefusal::NotLinked));

        let two = profile(vec![
            identity("g", Provider::Google),
            identity("h", Provider::GitHub),
        ]);
        assert_eq!(may_unlink(&two, "h"), Ok(()));
        assert_eq!(two.identity(Provider::GitHub).unwrap().identity_id, "h");
    }

    #[test]
    fn a_session_is_renewed_shortly_before_it_expires() {
        let session = Session {
            access_token: Secret::new("a"),
            refresh_token: Secret::new("r"),
            expires_at: Timestamp::from_unix_millis(100_000),
            profile: profile(Vec::new()),
        };
        assert!(!session.needs_refresh(Timestamp::from_unix_millis(39_999)));
        assert!(session.needs_refresh(Timestamp::from_unix_millis(40_001)));
        assert!(session.needs_refresh(Timestamp::from_unix_millis(200_000)));
    }

    #[test]
    fn only_https_pictures_from_google_and_github_image_hosts_are_allowed() {
        for url in [
            "https://lh3.googleusercontent.com/a/ACg8ocJ=s96-c",
            "https://lh6.googleusercontent.com/a",
            "https://avatars.githubusercontent.com/u/123?v=4",
            "https://avatars.githubusercontent.com",
        ] {
            assert!(avatar_url_allowed(url), "{url}");
        }
        for url in [
            "http://lh3.googleusercontent.com/a",
            "https://lh3.googleusercontent.com.evil.com/",
            "https://evil.com/?x=lh3.googleusercontent.com",
            "https://evil.com/lh3.googleusercontent.com",
            "https://lh3.googleusercontent.com@evil.com/",
            "https://user@lh3.googleusercontent.com/a",
            "https://lh3.googleusercontent.com:8443/a",
            "https://lh3.googleusercontent.com\\@evil.com/",
            "https://lh3.googleusercontent.com\\evil.com/",
            "https://LH3.googleusercontent.com/a",
            "https://lh2.googleusercontent.com/a",
            "https://pictures.example/a.png",
            "https://lh3.googleusercontent.com/a b",
            "javascript:alert(1)",
            "data:image/png;base64,AAAA",
            "",
        ] {
            assert!(!avatar_url_allowed(url), "{url}");
        }
    }

    #[test]
    fn providers_have_stable_names() {
        for provider in Provider::ALL {
            assert_eq!(Provider::parse(provider.as_str()), Some(provider));
        }
        assert_eq!(Provider::parse("GitHub"), None);
        let availability = ProviderAvailability { google: false, github: true };
        assert!(availability.allows(Provider::GitHub));
        assert!(!availability.allows(Provider::Google));
    }
}
