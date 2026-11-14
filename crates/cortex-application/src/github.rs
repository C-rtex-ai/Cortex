//! The person's GitHub connection (session 06, ADR 0041): an optional, read-only authorization to list the
//! repositories they chose and their branches, obtained by the GitHub device flow and kept sealed on its own.
//!
//! It is not the sign-in of ADR 0038 and shares nothing with it: another port, another file, another lifecycle.
//! Signing out does not disconnect GitHub and disconnecting does not sign out. The service asks for nothing until the
//! person starts a connection, never writes to GitHub, never clones or fetches, and has no token in anything it
//! returns: a view carries the login, the state and the permission it will use, and logs only name an error code.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::github::{
    AUTHORIZATION_EXPIRED, CANCELLED, CODE_EXPIRED, Capability, DeviceCode, GitHubAuthorization,
    GitHubLink, GitHubPort, GitHubTokenStore, HeadComparison, IN_PROGRESS, MAX_PAGES,
    NOT_CONFIGURED, NOT_CONNECTED, PAGE_SIZE, PERMISSION_MISSING, PollOutcome, REVOKE_URL,
    RemoteBranch, RemoteRepository, SLOW_DOWN_STEP, UNREACHABLE, VAULT_UNAVAILABLE, compare_heads,
    error, missing_permissions,
};
use cortex_domain::identity::BrowserPort;
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::ports::{ClockPort, IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;

use crate::CortexApi;

const MODULE: &str = "application.github";

/// How long a pause lasts at most between two looks at the cancel flag.
const PAUSE_STEP: Duration = Duration::from_millis(250);

/// Consecutive polls that may fail to reach GitHub before the connection gives up.
const MAX_UNREACHED_POLLS: u32 = 3;

/// What the service is built over; the composition root provides it.
pub struct GitHubDeps {
    pub api: Arc<dyn GitHubPort>,
    pub store: Arc<dyn GitHubTokenStore>,
    pub browser: Arc<dyn BrowserPort>,
    pub clock: Arc<dyn ClockPort>,
    pub ids: Arc<dyn IdPort>,
    pub log: Arc<dyn LogPort>,
    /// Waits for (at most) the given time; a test replaces it with a step of its fake clock.
    pub pause: Arc<dyn Fn(Duration) + Send + Sync>,
    /// The slug of the Cortex GitHub App (`github.com/apps/<slug>`); empty in a build without one.
    pub app_slug: String,
}

/// A page of GitHub the person can be sent to, by name: no address of the window's choosing is ever opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHubPage {
    /// Where the person chooses which repositories the App may see.
    Install,
    /// Where the person revokes the authorization.
    Revoke,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitHubState {
    NotConnected,
    Connected,
    /// GitHub no longer accepts the saved authorization; connecting again is the way out.
    Expired,
}

/// The connection as the desktop shows it. It never carries a token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubView {
    pub state: GitHubState,
    pub login: Option<String>,
    /// Whether the authorization is kept for the next run; otherwise it lasts until Cortex closes.
    pub remembered: bool,
    /// The GitHub App permissions a connection uses (`name`, `level`): what the consent shows.
    pub permissions: Vec<(&'static str, &'static str)>,
    /// A connection never writes to GitHub.
    pub writes: bool,
    /// Where the person revokes the authorization at GitHub.
    pub revoke_url: &'static str,
}

/// What the person does at GitHub to finish a connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectPrompt {
    pub user_code: String,
    pub verification_uri: String,
    pub expires_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryList {
    pub repositories: Vec<RemoteRepository>,
    /// Installations of the App the person can use; none means the App is not installed anywhere yet.
    pub installations: usize,
    /// There were more repositories than Cortex lists.
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchList {
    pub branches: Vec<RemoteBranch>,
    pub truncated: bool,
}

/// What GitHub says about the branch a project follows, apart from what Git says locally.
#[derive(Debug)]
pub enum RemoteCheck {
    NotLinked,
    NotConnected,
    Checked {
        head: String,
        comparison: HeadComparison,
    },
    /// The check failed (branch removed, no access, limit, no network, expired); the reason is the error.
    Failed(CortexError),
}

/// A project's link and both sources of truth: Git for the working tree, GitHub for the remote branch.
#[derive(Debug)]
pub struct ProjectGitHub {
    pub link: Option<GitHubLink>,
    /// The local branch and `HEAD` from Git; `None` when the folder is not a repository.
    pub local_branch: Option<String>,
    pub local_head: Option<String>,
    pub local_error: Option<CortexError>,
    pub remote: RemoteCheck,
}

#[derive(Default)]
struct Held {
    loaded: bool,
    authorization: Option<GitHubAuthorization>,
    remembered: bool,
    expired: bool,
}

/// A connection waiting for the person at GitHub.
struct Pending {
    device: DeviceCode,
    expires_at: Timestamp,
    cancelled: Arc<AtomicBool>,
}

pub struct GitHubService {
    deps: GitHubDeps,
    held: Mutex<Held>,
    pending: Mutex<Option<Pending>>,
}

impl GitHubService {
    pub fn new(deps: GitHubDeps) -> Self {
        Self {
            deps,
            held: Mutex::default(),
            pending: Mutex::default(),
        }
    }

    /// The connection. Asks nothing of GitHub. A saved authorization that cannot be opened is an error
    /// (`github.authorization_unreadable`) that disconnecting clears.
    pub fn status(&self) -> Result<GitHubView, CortexError> {
        let correlation_id = self.correlation_id();
        let mut held = lock(&self.held);
        self.load(&mut held, &correlation_id)?;
        Ok(view(&held))
    }

    /// Starts a connection: asks GitHub for a code, opens the GitHub page in the browser and returns the code the
    /// person types there. Nothing is kept yet; [`finish_connect`](Self::finish_connect) waits for the person.
    /// `github.not_configured` when this build has no GitHub App, `github.in_progress` while another is waiting.
    pub fn begin_connect(&self) -> Result<ConnectPrompt, CortexError> {
        let correlation_id = self.correlation_id();
        let now = self.deps.clock.now();
        {
            let mut slot = lock(&self.pending);
            if let Some(pending) = slot.as_ref() {
                let abandoned =
                    pending.cancelled.load(Ordering::SeqCst) || now >= pending.expires_at;
                if !abandoned {
                    return Err(error(IN_PROGRESS, &correlation_id));
                }
                *slot = None;
            }
        }
        let device = self
            .deps
            .api
            .device_code(&correlation_id)
            .inspect_err(|failure| {
                self.log_failure("github.connect_failed", failure, &correlation_id)
            })?;
        let prompt = ConnectPrompt {
            user_code: device.user_code.clone(),
            verification_uri: device.verification_uri.clone(),
            expires_at: Timestamp::from_unix_millis(
                now.as_unix_millis() + millis(device.expires_in),
            ),
        };
        // Whoever got in between while the code was asked for keeps the slot.
        {
            let mut slot = lock(&self.pending);
            if slot.is_some() {
                return Err(error(IN_PROGRESS, &correlation_id));
            }
            *slot = Some(Pending {
                expires_at: prompt.expires_at,
                device: device.clone(),
                cancelled: Arc::new(AtomicBool::new(false)),
            });
        }
        self.log(
            LogLevel::Info,
            "github.connect_started",
            None,
            &correlation_id,
        );
        // The person can also open the page by hand: the prompt carries it. A browser that does not open is no failure.
        if let Err(failure) = self
            .deps
            .browser
            .open(&device.verification_uri, &correlation_id)
        {
            self.log(
                LogLevel::Warn,
                "github.browser_not_opened",
                Some(failure.code()),
                &correlation_id,
            );
        }
        Ok(prompt)
    }

    /// Waits for the person to enter the code at GitHub, polling at the pace GitHub asks, until they finish, cancel,
    /// the code expires or GitHub stops answering. Blocks; run it off the window's thread.
    pub fn finish_connect(&self) -> Result<GitHubView, CortexError> {
        let correlation_id = self.correlation_id();
        let (device, expires_at, mut interval, cancelled) = {
            let slot = lock(&self.pending);
            let pending = slot
                .as_ref()
                .ok_or_else(|| error(CANCELLED, &correlation_id))?;
            (
                pending.device.device_code.clone(),
                pending.expires_at,
                pending.device.interval,
                Arc::clone(&pending.cancelled),
            )
        };
        let _ends = PendingEnds(&self.pending, Arc::clone(&cancelled));
        let outcome = self.poll_until_granted(
            &device,
            expires_at,
            &mut interval,
            &cancelled,
            &correlation_id,
        );
        let result = outcome.and_then(|grant| {
            let login = self.deps.api.login(&grant.access_token, &correlation_id)?;
            // A disconnect or a cancel that came while the login was read stands: nothing is kept.
            if cancelled.load(Ordering::SeqCst) {
                return Err(error(CANCELLED, &correlation_id));
            }
            let authorization =
                GitHubAuthorization::from_grant(login, grant, self.deps.clock.now());
            let mut held = lock(&self.held);
            self.keep(&mut held, authorization, &correlation_id);
            Ok(view(&held))
        });
        match &result {
            Ok(_) => self.log(
                LogLevel::Info,
                "github.connect_succeeded",
                None,
                &correlation_id,
            ),
            Err(failure) if failure.code() == CANCELLED => {
                self.log(
                    LogLevel::Info,
                    "github.connect_cancelled",
                    None,
                    &correlation_id,
                );
            }
            Err(failure) => self.log_failure("github.connect_failed", failure, &correlation_id),
        }
        result
    }

    fn poll_until_granted(
        &self,
        device: &Secret,
        expires_at: Timestamp,
        interval: &mut Duration,
        cancelled: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<cortex_domain::github::GitHubGrant, CortexError> {
        let mut unreached = 0;
        loop {
            self.wait(*interval, cancelled);
            if cancelled.load(Ordering::SeqCst) {
                return Err(error(CANCELLED, correlation_id));
            }
            if self.deps.clock.now() >= expires_at {
                return Err(error(CODE_EXPIRED, correlation_id));
            }
            match self.deps.api.poll(device, correlation_id) {
                Ok(PollOutcome::Granted(grant)) => return Ok(grant),
                Ok(PollOutcome::Pending) => unreached = 0,
                Ok(PollOutcome::SlowDown) => {
                    unreached = 0;
                    *interval += SLOW_DOWN_STEP;
                }
                // A moment without a network is not the end of the connection.
                Err(failure)
                    if failure.code() == UNREACHABLE && unreached + 1 < MAX_UNREACHED_POLLS =>
                {
                    unreached += 1;
                }
                Err(failure) => return Err(failure),
            }
        }
    }

    /// Opens `page` in the browser. `github.not_configured` for the install page of a build without a GitHub App.
    pub fn open_page(&self, page: GitHubPage) -> Result<(), CortexError> {
        let correlation_id = self.correlation_id();
        let url = match page {
            GitHubPage::Revoke => REVOKE_URL.to_owned(),
            GitHubPage::Install => {
                let slug = &self.deps.app_slug;
                if slug.is_empty() || !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
                    return Err(error(NOT_CONFIGURED, &correlation_id));
                }
                format!("https://github.com/apps/{slug}/installations/new")
            }
        };
        self.deps.browser.open(&url, &correlation_id)
    }

    /// Cancels the connection waiting for the person; `false` when there was none.
    pub fn cancel(&self) -> bool {
        match &*lock(&self.pending) {
            Some(pending) => {
                pending.cancelled.store(true, Ordering::SeqCst);
                true
            }
            None => false,
        }
    }

    /// Forgets the authorization here: the sealed copy is removed and nothing remote is asked. The person revokes it
    /// at GitHub ([`REVOKE_URL`] is in the view); the access token already given may live until it expires (8 hours
    /// at most). No checkout, project, link or sign-in session is touched.
    pub fn disconnect(&self) -> Result<GitHubView, CortexError> {
        let correlation_id = self.correlation_id();
        self.cancel();
        let mut held = lock(&self.held);
        self.deps.store.clear(&correlation_id)?;
        *held = Held {
            loaded: true,
            ..Held::default()
        };
        self.log(LogLevel::Info, "github.disconnected", None, &correlation_id);
        Ok(view(&held))
    }

    /// The repositories the App can reach for the person, from every installation whose permissions allow reading
    /// them, sorted by name and bounded (`truncated`). No installation is an answer, not an error.
    pub fn repositories(&self) -> Result<RepositoryList, CortexError> {
        let correlation_id = self.correlation_id();
        self.with_token(&correlation_id, |token| {
            self.list_repositories(token, &correlation_id)
        })
    }

    fn list_repositories(
        &self,
        token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<RepositoryList, CortexError> {
        let mut installations = Vec::new();
        for page in 1..=MAX_PAGES {
            let batch = self.deps.api.installations(token, page, correlation_id)?;
            installations.extend(batch.items);
            if !batch.has_next {
                break;
            }
        }
        let usable: Vec<_> = installations
            .iter()
            .filter(|installation| {
                missing_permissions(Capability::ListRepositories, &installation.permissions)
                    .is_empty()
            })
            .collect();
        if !installations.is_empty() && usable.is_empty() {
            return Err(error(PERMISSION_MISSING, correlation_id));
        }
        let (mut seen, mut repositories, mut truncated) = (BTreeSet::new(), Vec::new(), false);
        for installation in usable {
            for page in 1..=MAX_PAGES {
                let batch = self.deps.api.installation_repositories(
                    token,
                    installation.id,
                    page,
                    correlation_id,
                )?;
                for repository in batch.items {
                    if !seen.insert(repository.id) {
                        continue;
                    }
                    if repositories.len() >= MAX_PAGES * PAGE_SIZE {
                        truncated = true;
                    } else {
                        repositories.push(repository);
                    }
                }
                if !batch.has_next {
                    break;
                }
                truncated |= page == MAX_PAGES;
            }
        }
        repositories.sort_by_key(|repository| repository.full_name.to_lowercase());
        Ok(RepositoryList {
            repositories,
            installations: installations.len(),
            truncated,
        })
    }

    /// The branches of `full_name`, bounded. `github.repository_not_accessible` for a repository the App cannot see.
    pub fn branches(&self, full_name: &str) -> Result<BranchList, CortexError> {
        let correlation_id = self.correlation_id();
        self.with_token(&correlation_id, |token| {
            let (mut branches, mut truncated) = (Vec::new(), false);
            for page in 1..=MAX_PAGES {
                let batch = self
                    .deps
                    .api
                    .branches(token, full_name, page, &correlation_id)?;
                branches.extend(batch.items);
                if !batch.has_next {
                    break;
                }
                truncated |= page == MAX_PAGES;
            }
            Ok(BranchList {
                branches,
                truncated,
            })
        })
    }

    /// One branch of `full_name`: `github.branch_not_found` when it was removed.
    pub fn branch(&self, full_name: &str, branch: &str) -> Result<RemoteBranch, CortexError> {
        let correlation_id = self.correlation_id();
        self.with_token(&correlation_id, |token| {
            self.deps
                .api
                .branch(token, full_name, branch, &correlation_id)
        })
    }

    /// The link of `project_id` and what each source says about it: Git (through `core`) for the local branch and
    /// `HEAD`, GitHub for the tip of the linked branch. A failure of either is reported in its own field, so the
    /// local state is always shown. Without a link or a connection GitHub is not asked.
    pub fn project_status(
        &self,
        core: &CortexApi,
        project_id: &ProjectId,
    ) -> Result<ProjectGitHub, CortexError> {
        let link = core.github_link(project_id)?;
        let (local_branch, local_head, local_error) = match core.repository_changes(project_id) {
            Ok(changes) => (changes.branch, changes.head, None),
            Err(failure) => (None, None, Some(failure)),
        };
        let remote = match &link {
            None => RemoteCheck::NotLinked,
            Some(link) => match self.branch(&link.full_name, &link.branch) {
                Ok(branch) => RemoteCheck::Checked {
                    comparison: compare_heads(local_head.as_deref(), &branch.head),
                    head: branch.head,
                },
                Err(failure) if failure.code() == NOT_CONNECTED => RemoteCheck::NotConnected,
                Err(failure) => RemoteCheck::Failed(failure),
            },
        };
        Ok(ProjectGitHub {
            link,
            local_branch,
            local_head,
            local_error,
            remote,
        })
    }

    // ------------------------------------------------------------ tokens --

    /// Runs `call` with the access token. A token GitHub refuses is renewed once and the call repeated; a renewal
    /// GitHub refuses ends the authorization (`github.authorization_expired`, state `Expired`).
    fn with_token<T>(
        &self,
        correlation_id: &CorrelationId,
        call: impl Fn(&Secret) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        let token = self.token(correlation_id)?;
        match call(&token) {
            Err(failure) if failure.code() == AUTHORIZATION_EXPIRED => {
                let renewed = {
                    let mut held = lock(&self.held);
                    // Another call may have renewed it while this one was away.
                    let current = held
                        .authorization
                        .as_ref()
                        .map(|authorization| authorization.access_token.clone());
                    match current {
                        Some(current) if !current.matches(token.expose()) => current,
                        _ => {
                            self.renew(&mut held, correlation_id)?;
                            held.authorization
                                .as_ref()
                                .map(|authorization| authorization.access_token.clone())
                                .ok_or_else(|| error(AUTHORIZATION_EXPIRED, correlation_id))?
                        }
                    }
                };
                match call(&renewed) {
                    // A token GitHub still refuses after a renewal: the authorization is over, and no later call
                    // spends another single-use refresh token on it.
                    Err(failure) if failure.code() == AUTHORIZATION_EXPIRED => {
                        Err(self.expire(&mut lock(&self.held), correlation_id))
                    }
                    other => other,
                }
            }
            other => other,
        }
    }

    /// The access token to use now, renewed first when it is about to expire.
    fn token(&self, correlation_id: &CorrelationId) -> Result<Secret, CortexError> {
        let mut held = lock(&self.held);
        self.load(&mut held, correlation_id)?;
        let Some(authorization) = held.authorization.as_ref() else {
            return Err(error(
                if held.expired {
                    AUTHORIZATION_EXPIRED
                } else {
                    NOT_CONNECTED
                },
                correlation_id,
            ));
        };
        if authorization.needs_refresh(self.deps.clock.now()) {
            match self.renew(&mut held, correlation_id) {
                Ok(()) => {}
                // Offline, the token that was kept is tried: the call fails the same way or works.
                Err(failure) if failure.code() == UNREACHABLE => {}
                Err(failure) => return Err(failure),
            }
        }
        held.authorization
            .as_ref()
            .map(|authorization| authorization.access_token.clone())
            .ok_or_else(|| error(NOT_CONNECTED, correlation_id))
    }

    /// Renews the tokens (a refresh token works once, so the new pair is kept at once). With none to renew, or
    /// when GitHub refuses it, the authorization ends. Offline it stays as it was.
    fn renew(&self, held: &mut Held, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let Some(authorization) = held.authorization.clone() else {
            return Err(error(NOT_CONNECTED, correlation_id));
        };
        let Some(refresh_token) = authorization.refresh_token.as_ref() else {
            return Err(self.expire(held, correlation_id));
        };
        match self.deps.api.refresh(refresh_token, correlation_id) {
            Ok(grant) => {
                let renewed = GitHubAuthorization::from_grant(
                    authorization.login,
                    grant,
                    self.deps.clock.now(),
                );
                self.keep(held, renewed, correlation_id);
                Ok(())
            }
            Err(failure) if failure.code() == AUTHORIZATION_EXPIRED => {
                Err(self.expire(held, correlation_id))
            }
            Err(failure) => Err(failure),
        }
    }

    /// GitHub no longer accepts the authorization: it is removed here and the state says so.
    fn expire(&self, held: &mut Held, correlation_id: &CorrelationId) -> CortexError {
        if let Err(failure) = self.deps.store.clear(correlation_id) {
            self.log(
                LogLevel::Warn,
                "github.expired_not_cleared",
                Some(failure.code()),
                correlation_id,
            );
        }
        held.authorization = None;
        held.expired = true;
        self.log(
            LogLevel::Warn,
            "github.authorization_expired",
            None,
            correlation_id,
        );
        error(AUTHORIZATION_EXPIRED, correlation_id)
    }

    /// Holds `authorization` and seals it. Where it cannot be sealed it lasts until Cortex closes.
    fn keep(
        &self,
        held: &mut Held,
        authorization: GitHubAuthorization,
        correlation_id: &CorrelationId,
    ) {
        held.remembered = match self.deps.store.save(&authorization, correlation_id) {
            Ok(()) => true,
            Err(failure) => {
                let level = if failure.code() == VAULT_UNAVAILABLE {
                    LogLevel::Info
                } else {
                    LogLevel::Warn
                };
                self.log(
                    level,
                    "github.authorization_not_kept",
                    Some(failure.code()),
                    correlation_id,
                );
                // A record that is still there holds the refresh token this one replaced, which is spent.
                if failure.code() != VAULT_UNAVAILABLE {
                    let _ = self.deps.store.clear(correlation_id);
                }
                false
            }
        };
        held.authorization = Some(authorization);
        held.expired = false;
        held.loaded = true;
    }

    fn load(&self, held: &mut Held, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if held.loaded {
            return Ok(());
        }
        let loaded = self.deps.store.load(correlation_id)?;
        held.remembered = loaded.is_some();
        held.authorization = loaded;
        held.loaded = true;
        Ok(())
    }

    fn wait(&self, duration: Duration, cancelled: &AtomicBool) {
        let mut left = duration;
        while !left.is_zero() && !cancelled.load(Ordering::SeqCst) {
            let step = left.min(PAUSE_STEP);
            (self.deps.pause)(step);
            left -= step;
        }
    }

    fn correlation_id(&self) -> CorrelationId {
        CorrelationId::generate(self.deps.ids.as_ref())
    }

    fn log(
        &self,
        level: LogLevel,
        event: &'static str,
        code: Option<&'static str>,
        correlation_id: &CorrelationId,
    ) {
        let mut record = LogRecord::new(level, MODULE, event, correlation_id);
        if let Some(code) = code {
            record = record.field("code", code);
        }
        self.deps.log.log(record);
    }

    fn log_failure(
        &self,
        event: &'static str,
        failure: &CortexError,
        correlation_id: &CorrelationId,
    ) {
        self.log(LogLevel::Warn, event, Some(failure.code()), correlation_id);
    }
}

/// Empties the pending slot when a connection ends, whatever way.
struct PendingEnds<'a>(&'a Mutex<Option<Pending>>, Arc<AtomicBool>);

impl Drop for PendingEnds<'_> {
    fn drop(&mut self) {
        let mut slot = lock(self.0);
        // Only its own slot: a connection started after a cancel is not this one's to end.
        if slot
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(&pending.cancelled, &self.1))
        {
            *slot = None;
        }
    }
}

fn view(held: &Held) -> GitHubView {
    let state = match (&held.authorization, held.expired) {
        (Some(_), _) => GitHubState::Connected,
        (None, true) => GitHubState::Expired,
        (None, false) => GitHubState::NotConnected,
    };
    GitHubView {
        state,
        login: held
            .authorization
            .as_ref()
            .map(|authorization| authorization.login.clone()),
        remembered: held.authorization.is_some() && held.remembered,
        permissions: Capability::ALL
            .iter()
            .flat_map(|capability| capability.required_permissions().iter().copied())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect(),
        writes: Capability::ALL.iter().any(|capability| capability.writes()),
        revoke_url: REVOKE_URL,
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
