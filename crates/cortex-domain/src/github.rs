//! Access to GitHub repositories (session 06, ADR 0041): a separate, optional and read-only authorization.
//!
//! It is not the sign-in of ADR 0038. Signing in with GitHub proves who the person is (`user:email`) and its
//! provider token is dropped; this authorization is a GitHub App user token obtained by the device flow, kept in
//! its own sealed file, and only used to list the repositories the person chose and their branches. It asks for no
//! OAuth scope (an App has permissions, set once on the App, not per request) and its only permission is
//! `metadata: read`. Nothing here writes to GitHub.

use std::time::Duration;

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{CorrelationId, ProjectId};
use crate::secret::Secret;
use crate::time::Timestamp;

/// OAuth scopes asked in the device flow: none. A GitHub App's reach is what its installation allows.
pub const DEVICE_FLOW_SCOPES: &str = "";

/// Where the person revokes the authorization at GitHub (revoking through the API needs the App's client secret,
/// which the desktop never holds).
pub const REVOKE_URL: &str = "https://github.com/settings/apps/authorizations";

/// A token whose access part has less than this left is renewed before it is used.
pub const REFRESH_MARGIN_MILLIS: i64 = 60_000;

/// The least a device-flow poll waits, whatever GitHub answered.
pub const MIN_POLL_INTERVAL: Duration = Duration::from_secs(1);

/// What `slow_down` adds to the interval (GitHub's documented 5 s).
pub const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// Pages read of one list, and rows per page: bounds a list at 1000 rows.
pub const MAX_PAGES: usize = 10;
pub const PAGE_SIZE: usize = 100;

pub const NOT_CONFIGURED: &str = "github.not_configured";
pub const IN_PROGRESS: &str = "github.in_progress";
pub const CANCELLED: &str = "github.cancelled";
pub const CODE_EXPIRED: &str = "github.code_expired";
pub const NOT_CONNECTED: &str = "github.not_connected";
pub const UNREACHABLE: &str = "github.unreachable";
pub const AUTHORIZATION_EXPIRED: &str = "github.authorization_expired";
pub const PERMISSION_MISSING: &str = "github.permission_missing";
pub const RATE_LIMITED: &str = "github.rate_limited";
pub const REPOSITORY_NOT_ACCESSIBLE: &str = "github.repository_not_accessible";
pub const BRANCH_NOT_FOUND: &str = "github.branch_not_found";
pub const REMOTE_MISMATCH: &str = "github.remote_mismatch";
pub const REPOSITORY_MOVED: &str = "github.repository_moved";
pub const VAULT_UNAVAILABLE: &str = "github.vault_unavailable";
pub const AUTHORIZATION_UNREADABLE: &str = "github.authorization_unreadable";
pub const SERVICE_FAILED: &str = "github.service_failed";

/// A GitHub error of Cortex with its fixed message; never carries a token, a code or an address.
pub fn error(code: &'static str, correlation_id: &CorrelationId) -> CortexError {
    let (category, message, remediation) = match code {
        NOT_CONFIGURED => (
            ErrorCategory::Integration,
            "GitHub access is not set up in this build of Cortex",
            "Nothing to do on your side: this build has no GitHub App registered yet.",
        ),
        IN_PROGRESS => (
            ErrorCategory::User,
            "A GitHub connection is already waiting for you",
            "Finish it in the browser or cancel it, then try again.",
        ),
        CANCELLED => (
            ErrorCategory::User,
            "The GitHub connection was cancelled",
            "Connect again when you want to.",
        ),
        CODE_EXPIRED => (
            ErrorCategory::User,
            "The GitHub code expired before it was entered",
            "Connect again to get a new code.",
        ),
        NOT_CONNECTED => (
            ErrorCategory::User,
            "Cortex is not connected to GitHub",
            "Connect GitHub in My Account, then try again.",
        ),
        UNREACHABLE => (
            ErrorCategory::Integration,
            "GitHub cannot be reached",
            "Check the internet connection and retry. Your connection is kept.",
        ),
        AUTHORIZATION_EXPIRED => (
            ErrorCategory::User,
            "GitHub no longer accepts the saved authorization",
            "Connect GitHub again.",
        ),
        PERMISSION_MISSING => (
            ErrorCategory::User,
            "The Cortex GitHub App lacks the permission to read this",
            "Review the App's permissions and repositories on GitHub, then retry.",
        ),
        RATE_LIMITED => (
            ErrorCategory::Integration,
            "GitHub is limiting requests for now",
            "Wait a little and retry.",
        ),
        REPOSITORY_NOT_ACCESSIBLE => (
            ErrorCategory::User,
            "The repository does not exist or the Cortex GitHub App cannot see it",
            "Add the repository to the App's installation on GitHub, then retry.",
        ),
        BRANCH_NOT_FOUND => (
            ErrorCategory::User,
            "The branch no longer exists on GitHub",
            "Choose another branch.",
        ),
        REPOSITORY_MOVED => (
            ErrorCategory::User,
            "The repository was renamed or moved on GitHub",
            "Point the folder's remote at the new name (`git remote set-url`), then link the repository again.",
        ),
        REMOTE_MISMATCH => (
            ErrorCategory::User,
            "No remote of this project's folder points to that repository",
            "Choose the repository this folder was cloned from, or clone it yourself first.",
        ),
        VAULT_UNAVAILABLE => (
            ErrorCategory::Integration,
            "This system cannot keep the GitHub authorization sealed, so it lasts until Cortex closes",
            "Connect again after the next start.",
        ),
        AUTHORIZATION_UNREADABLE => (
            ErrorCategory::Integration,
            "The saved GitHub authorization cannot be read",
            "Disconnect and connect GitHub again.",
        ),
        _ => (
            ErrorCategory::Integration,
            "GitHub answered in a way Cortex does not understand",
            "Try again later.",
        ),
    };
    CortexError::new(code, category, message, correlation_id).with_remediation(remediation)
}

/// What the person can do with the connection. Every one only reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    ListRepositories,
    ListBranches,
}

impl Capability {
    pub const ALL: [Self; 2] = [Self::ListRepositories, Self::ListBranches];

    /// The App permissions (`name`, `level`) the capability needs: just `metadata: read`.
    pub fn required_permissions(self) -> &'static [(&'static str, &'static str)] {
        &[("metadata", "read")]
    }

    /// No capability of this session writes to GitHub.
    pub fn writes(self) -> bool {
        false
    }
}

/// Whether `level` grants at least `needed` (`read` < `write` < `admin`).
fn covers(level: &str, needed: &str) -> bool {
    let rank = |value: &str| ["read", "write", "admin"].iter().position(|l| *l == value);
    matches!((rank(level), rank(needed)), (Some(have), Some(want)) if have >= want)
}

/// The permissions `capability` needs that an installation's `permissions` do not grant.
pub fn missing_permissions(
    capability: Capability,
    granted: &[(String, String)],
) -> Vec<&'static str> {
    capability
        .required_permissions()
        .iter()
        .filter(|(name, needed)| {
            !granted
                .iter()
                .any(|(have, level)| have == name && covers(level, needed))
        })
        .map(|(name, _)| *name)
        .collect()
}

/// The answer to the device-code request: what the person types at GitHub.
#[derive(Debug, Clone)]
pub struct DeviceCode {
    pub device_code: Secret,
    /// Short code the person types; not a secret, but shown only to the person.
    pub user_code: String,
    pub verification_uri: String,
    pub interval: Duration,
    pub expires_in: Duration,
}

/// The tokens GitHub gave. The refresh part is absent when the App's tokens do not expire.
#[derive(Debug, Clone)]
pub struct GitHubGrant {
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
    pub expires_in_secs: Option<i64>,
    pub refresh_expires_in_secs: Option<i64>,
}

/// What is kept, sealed, between runs.
#[derive(Debug, Clone)]
pub struct GitHubAuthorization {
    /// The GitHub login, shown to the person.
    pub login: String,
    pub access_token: Secret,
    pub refresh_token: Option<Secret>,
    /// `None`: the access token does not expire.
    pub access_expires_at: Option<Timestamp>,
    pub refresh_expires_at: Option<Timestamp>,
}

impl GitHubAuthorization {
    pub fn from_grant(login: String, grant: GitHubGrant, now: Timestamp) -> Self {
        let at = |secs: Option<i64>| {
            secs.map(|secs| {
                Timestamp::from_unix_millis(now.as_unix_millis() + secs.saturating_mul(1000))
            })
        };
        Self {
            login,
            access_expires_at: at(grant.expires_in_secs),
            refresh_expires_at: at(grant.refresh_expires_in_secs),
            access_token: grant.access_token,
            refresh_token: grant.refresh_token,
        }
    }

    /// Whether the access token is about to expire, or has, at `now`.
    pub fn needs_refresh(&self, now: Timestamp) -> bool {
        self.access_expires_at
            .is_some_and(|at| at.as_unix_millis() - now.as_unix_millis() < REFRESH_MARGIN_MILLIS)
    }
}

/// One answer of a device-flow poll that is not an error.
#[derive(Debug, Clone)]
pub enum PollOutcome {
    Granted(GitHubGrant),
    /// Not yet: poll again after `interval`.
    Pending,
    /// Poll again after a longer interval.
    SlowDown,
}

/// What a GitHub error code of the poll means for the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollJudgement {
    Wait,
    Slower,
    Fail(&'static str),
}

pub fn judge_poll(error: &str) -> PollJudgement {
    match error {
        "authorization_pending" => PollJudgement::Wait,
        "slow_down" => PollJudgement::Slower,
        "expired_token" | "token_expired" => PollJudgement::Fail(CODE_EXPIRED),
        "access_denied" => PollJudgement::Fail(CANCELLED),
        "device_flow_disabled"
        | "incorrect_client_credentials"
        | "unsupported_grant_type"
        | "incorrect_device_code" => PollJudgement::Fail(NOT_CONFIGURED),
        _ => PollJudgement::Fail(SERVICE_FAILED),
    }
}

/// A repository the App can see for the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepository {
    pub id: u64,
    /// `owner/name`.
    pub full_name: String,
    pub private: bool,
    pub default_branch: String,
    pub html_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteBranch {
    pub name: String,
    /// The full id of the branch's tip on GitHub.
    pub head: String,
}

/// An installation of the App the person can use, with the permissions it was granted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub id: u64,
    pub permissions: Vec<(String, String)>,
}

/// A page of a list, and whether GitHub has a next one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_next: bool,
}

/// The repository and branch a project follows (kept per project, in the Core).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubLink {
    pub repository_id: u64,
    pub full_name: String,
    pub branch: String,
}

/// How a local `HEAD` stands against the tip of the linked branch on GitHub. Without a fetch Cortex cannot say
/// "ahead" or "behind", only whether the two commits are the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeadComparison {
    Same,
    Differs,
    /// The local repository has no commit.
    NoLocalCommit,
}

/// `local_head` is Git's short id; `remote_head` the full one.
pub fn compare_heads(local_head: Option<&str>, remote_head: &str) -> HeadComparison {
    match local_head {
        None => HeadComparison::NoLocalCommit,
        Some(local) if !local.is_empty() && remote_head.starts_with(local) => HeadComparison::Same,
        Some(_) => HeadComparison::Differs,
    }
}

/// `owner/name` of a remote URL that points to github.com, or `None` for any other host or shape. Accepts
/// `https://github.com/o/r(.git)`, `ssh://git@github.com/o/r(.git)` and `git@github.com:o/r(.git)`; whatever
/// credentials the URL carries are dropped and never returned.
pub fn parse_github_remote(url: &str) -> Option<String> {
    let url = url.trim();
    let scheme_len = ["https://", "http://", "ssh://"]
        .iter()
        .find(|scheme| {
            url.get(..scheme.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(scheme))
        })
        .map(|scheme| scheme.len());
    let path = if let Some(rest) = scheme_len.map(|len| &url[len..]) {
        let (authority, path) = rest.split_once('/')?;
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        path
    } else {
        let (authority, path) = url.split_once(':')?;
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        if !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        path
    };
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    is_full_name(path).then(|| path.to_owned())
}

/// Whether `branch` is a name that can be asked of GitHub: bounded, no control character, and no empty, `.` or `..`
/// segment, so encoded into a URL path it cannot climb to another one.
pub fn is_branch_name(branch: &str) -> bool {
    !branch.is_empty()
        && branch.chars().count() <= 255
        && !branch.chars().any(char::is_control)
        && branch
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

/// Whether `name` is `owner/name` made only of the characters GitHub allows, so it can sit in a URL path.
pub fn is_full_name(name: &str) -> bool {
    let plain = |part: &str| {
        !part.is_empty()
            && part != "."
            && part != ".."
            && part
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    name.split_once('/')
        .is_some_and(|(owner, repo)| plain(owner) && plain(repo))
}

/// What a non-success HTTP answer of the GitHub API means, before the caller says what was being asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiFailure {
    /// A limit (primary or secondary); `retry_in_secs` when GitHub says when.
    RateLimited {
        retry_in_secs: Option<u64>,
    },
    /// The token is not accepted (expired, revoked).
    Unauthorized,
    /// The App lacks a permission or the installation does not cover the resource.
    PermissionMissing,
    NotFound,
    Other,
}

/// Classifies an answer by its status, its `retry-after`, `x-ratelimit-remaining` and `x-ratelimit-reset`
/// headers, and its `message`. `now_epoch_secs` turns a reset instant into a wait.
pub fn classify_response(
    status: u16,
    retry_after: Option<&str>,
    remaining: Option<&str>,
    reset: Option<&str>,
    message: &str,
    now_epoch_secs: u64,
) -> ApiFailure {
    let message = message.to_ascii_lowercase();
    let limited = status == 429
        || (status == 403
            && (remaining.is_some_and(|value| value.trim() == "0")
                || retry_after.is_some()
                || message.contains("rate limit")
                || message.contains("abuse")));
    if limited {
        let retry_in_secs = retry_after
            .and_then(|value| value.trim().parse::<u64>().ok())
            .or_else(|| {
                reset
                    .and_then(|value| value.trim().parse::<u64>().ok())
                    .map(|at| at.saturating_sub(now_epoch_secs))
            });
        return ApiFailure::RateLimited { retry_in_secs };
    }
    match status {
        401 => ApiFailure::Unauthorized,
        403 => ApiFailure::PermissionMissing,
        404 => ApiFailure::NotFound,
        _ => ApiFailure::Other,
    }
}

/// The GitHub API and its device flow. Implementations never log or return a token or a device code.
pub trait GitHubPort: Send + Sync {
    /// Starts the device flow; `Err(github.not_configured)` when the build has no App.
    fn device_code(&self, correlation_id: &CorrelationId) -> Result<DeviceCode, CortexError>;
    /// One poll of the device flow.
    fn poll(
        &self,
        device_code: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<PollOutcome, CortexError>;
    /// Renews the tokens; `Err(github.authorization_expired)` when GitHub refuses the refresh token.
    fn refresh(
        &self,
        refresh_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<GitHubGrant, CortexError>;
    /// The login of the token's person.
    fn login(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError>;
    fn installations(
        &self,
        access_token: &Secret,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<Installation>, CortexError>;
    fn installation_repositories(
        &self,
        access_token: &Secret,
        installation_id: u64,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<RemoteRepository>, CortexError>;
    fn branches(
        &self,
        access_token: &Secret,
        full_name: &str,
        page: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Page<RemoteBranch>, CortexError>;
    fn branch(
        &self,
        access_token: &Secret,
        full_name: &str,
        branch: &str,
        correlation_id: &CorrelationId,
    ) -> Result<RemoteBranch, CortexError>;
}

/// Where the authorization is kept between runs: sealed for this OS user, or nowhere.
pub trait GitHubTokenStore: Send + Sync {
    fn load(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<GitHubAuthorization>, CortexError>;
    fn save(
        &self,
        authorization: &GitHubAuthorization,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    fn clear(&self, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// The repository and branch each project follows.
pub trait GitHubLinkRepository: Send + Sync {
    fn get(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Option<GitHubLink>, CortexError>;
    fn set(
        &self,
        project_id: &ProjectId,
        link: &GitHubLink,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
    /// Removes the link; a project without one is not an error.
    fn remove(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_capability_reads_only_and_needs_just_metadata_read() {
        for capability in Capability::ALL {
            assert!(!capability.writes());
            assert_eq!(capability.required_permissions(), &[("metadata", "read")]);
        }
        assert_eq!(DEVICE_FLOW_SCOPES, "");
    }

    #[test]
    fn a_missing_or_weaker_permission_is_named() {
        let granted = |name: &str, level: &str| vec![(name.to_owned(), level.to_owned())];
        let capability = Capability::ListRepositories;
        assert!(missing_permissions(capability, &granted("metadata", "read")).is_empty());
        assert!(missing_permissions(capability, &granted("metadata", "write")).is_empty());
        assert_eq!(
            missing_permissions(capability, &granted("contents", "read")),
            vec!["metadata"]
        );
        assert_eq!(missing_permissions(capability, &[]), vec!["metadata"]);
        assert_eq!(
            missing_permissions(capability, &granted("metadata", "none")),
            vec!["metadata"]
        );
    }

    #[test]
    fn each_poll_error_has_a_fixed_meaning() {
        assert_eq!(judge_poll("authorization_pending"), PollJudgement::Wait);
        assert_eq!(judge_poll("slow_down"), PollJudgement::Slower);
        assert_eq!(
            judge_poll("expired_token"),
            PollJudgement::Fail(CODE_EXPIRED)
        );
        assert_eq!(judge_poll("access_denied"), PollJudgement::Fail(CANCELLED));
        assert_eq!(
            judge_poll("device_flow_disabled"),
            PollJudgement::Fail(NOT_CONFIGURED)
        );
        assert_eq!(
            judge_poll("incorrect_client_credentials"),
            PollJudgement::Fail(NOT_CONFIGURED)
        );
        assert_eq!(judge_poll("who_knows"), PollJudgement::Fail(SERVICE_FAILED));
    }

    #[test]
    fn github_remotes_are_read_in_every_shape_and_credentials_are_dropped() {
        for url in [
            "https://github.com/acme/widgets.git",
            "https://github.com/acme/widgets",
            "https://github.com/acme/widgets/",
            "https://ghp_secret123456789012345678@github.com/acme/widgets.git",
            "https://user:pass@github.com/acme/widgets.git",
            "ssh://git@github.com/acme/widgets.git",
            "git@github.com:acme/widgets.git",
            "HTTPS://GitHub.com/acme/widgets",
        ] {
            assert_eq!(
                parse_github_remote(url).as_deref(),
                Some("acme/widgets"),
                "{url}"
            );
        }
        for url in [
            "https://gitlab.com/acme/widgets.git",
            "https://github.com.evil.example/acme/widgets",
            "https://evil.example/github.com/acme/widgets",
            "git@bitbucket.org:acme/widgets.git",
            "https://github.com/acme",
            "https://github.com/../widgets",
            "/home/me/widgets",
            "C:\\work\\widgets",
            "",
        ] {
            assert_eq!(parse_github_remote(url), None, "{url}");
        }
    }

    #[test]
    fn a_full_name_is_two_plain_parts_and_nothing_that_climbs_a_path() {
        assert!(is_full_name("acme/widgets"));
        assert!(is_full_name("a-b_c.d/e.f"));
        for name in [
            "",
            "acme",
            "acme/",
            "/widgets",
            "../widgets",
            "acme/..",
            "a/b/c",
            "a b/c",
            "a/b?x=1",
        ] {
            assert!(!is_full_name(name), "{name:?}");
        }
    }

    #[test]
    fn a_branch_name_cannot_climb_a_url_path() {
        for branch in ["main", "feature/x", "release-1.2", "a.b/c_d", "ünï/ok"] {
            assert!(is_branch_name(branch), "{branch:?}");
        }
        let long = "b".repeat(256);
        for branch in [
            "",
            "/x",
            "x/",
            "a//b",
            ".",
            "..",
            "a/../b",
            "a/./b",
            "bad\nname",
            long.as_str(),
        ] {
            assert!(!is_branch_name(branch), "{branch:?}");
        }
    }

    #[test]
    fn limits_are_told_from_missing_permissions_and_missing_resources() {
        let at =
            |status, retry: Option<&str>, remaining: Option<&str>, reset: Option<&str>, msg| {
                classify_response(status, retry, remaining, reset, msg, 1_000)
            };
        assert_eq!(
            at(403, None, Some("0"), Some("1090"), ""),
            ApiFailure::RateLimited {
                retry_in_secs: Some(90)
            }
        );
        assert_eq!(
            at(429, Some("30"), None, None, ""),
            ApiFailure::RateLimited {
                retry_in_secs: Some(30)
            }
        );
        assert_eq!(
            at(
                403,
                None,
                None,
                None,
                "You have exceeded a secondary rate limit"
            ),
            ApiFailure::RateLimited {
                retry_in_secs: None
            }
        );
        assert_eq!(
            at(
                403,
                None,
                Some("4000"),
                None,
                "Resource not accessible by integration"
            ),
            ApiFailure::PermissionMissing
        );
        assert_eq!(
            at(401, None, None, None, "Bad credentials"),
            ApiFailure::Unauthorized
        );
        assert_eq!(at(404, None, None, None, "Not Found"), ApiFailure::NotFound);
        assert_eq!(at(500, None, None, None, ""), ApiFailure::Other);
    }

    #[test]
    fn a_local_head_is_the_same_commit_only_when_it_prefixes_the_remote_one() {
        let remote = "abc1234def5678900000000000000000000000ff";
        assert_eq!(compare_heads(Some("abc1234"), remote), HeadComparison::Same);
        assert_eq!(
            compare_heads(Some("abc9999"), remote),
            HeadComparison::Differs
        );
        assert_eq!(compare_heads(Some(""), remote), HeadComparison::Differs);
        assert_eq!(compare_heads(None, remote), HeadComparison::NoLocalCommit);
    }

    #[test]
    fn a_grant_expires_from_the_instant_it_was_given_and_is_renewed_early() {
        let now = Timestamp::from_unix_millis(1_000_000);
        let grant = GitHubGrant {
            access_token: Secret::new("ghu_x"),
            refresh_token: Some(Secret::new("ghr_x")),
            expires_in_secs: Some(28_800),
            refresh_expires_in_secs: Some(15_897_600),
        };
        let kept = GitHubAuthorization::from_grant("octo".to_owned(), grant, now);
        assert_eq!(
            kept.access_expires_at.map(Timestamp::as_unix_millis),
            Some(1_000_000 + 28_800_000)
        );
        assert!(!kept.needs_refresh(now));
        assert!(kept.needs_refresh(Timestamp::from_unix_millis(1_000_000 + 28_800_000 - 59_000)));
        let eternal = GitHubAuthorization {
            access_expires_at: None,
            ..kept
        };
        assert!(!eternal.needs_refresh(Timestamp::from_unix_millis(i64::MAX / 2)));
    }

    #[test]
    fn debug_output_of_a_device_code_hides_the_secret() {
        let code = DeviceCode {
            device_code: Secret::new("devicecode-secret-value"),
            user_code: "WDJB-MJHT".to_owned(),
            verification_uri: "https://github.com/login/device".to_owned(),
            interval: Duration::from_secs(5),
            expires_in: Duration::from_secs(900),
        };
        assert!(!format!("{code:?}").contains("devicecode-secret-value"));
    }
}
