//! The Core as Tauri-managed state, shared by every command.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};

use cortex_application::{
    AccountView, CortexApi, CortexError, GitHubPage, GitHubService, IdentityService, ProjectId,
    Provider, Subscription,
};
use cortex_bootstrap::{
    AppPreferences, LaunchAtSignIn, OnboardingChange, OnboardingStore, OnboardingView,
    PreferencesStore, RunningCore, WindowStep, WorkspaceHistory, WorkspaceSwitch,
};
use tauri::{AppHandle, Runtime};

use crate::dto::{
    AccountDto, BranchListDto, ConnectPromptDto, CoreStatusDto, ErrorDto, GitHubDto, McpNoticeDto,
    McpStatusDto, PreferencesDto, ProjectGitHubDto, RepositoryListDto, UsageDto, WorkspaceDto,
    WorkspaceSwitchDto, WorkspacesDto,
};
use crate::events;

/// Either the running Core or why it did not start: the window opens in both
/// cases so the UI can show the startup error (ADR 0004). A workspace switch
/// replaces the Core (ADR 0017). Clones share it, so `main` shuts down the
/// Core that runs when the app exits, whichever it is.
#[derive(Clone)]
pub struct CoreState {
    shared: Arc<Shared>,
}

struct Shared {
    core: RwLock<Result<Arc<RunningCore>, ErrorDto>>,
    /// Keeps the event bridge subscribed until [`CoreState::release_events`].
    events: Mutex<Option<Subscription>>,
    /// Held through a whole switch and by the final shutdown, so the two
    /// never overlap. `true` once the app shut the Core down: no switch may
    /// start another after it.
    closed: Mutex<bool>,
    /// Where switches are remembered; `None` while `CORTEX_DATA_DIR` pins the
    /// workspace.
    history: Option<WorkspaceHistory>,
    /// The per-user preferences, beside `history` (S13.1); without it they
    /// live in `unsaved` until the app closes.
    preferences: Option<PreferencesStore>,
    unsaved: Mutex<AppPreferences>,
    /// The progress of the getting-started guide, beside `history` (WIT-28); without a data directory it lives in
    /// memory until the app closes, and says so (`remembered`).
    onboarding: OnboardingStore,
    /// The beta access token (the activation code), beside `history`: without a store it is not kept.
    beta_access: Option<cortex_bootstrap::BetaAccessStore>,
    /// The entry Windows starts at sign-in; tests give one of their own.
    startup: LaunchAtSignIn,
    /// The person's account (WIT-32): outside the Core, so it survives workspace switches.
    identity: Arc<IdentityService>,
    /// The person's GitHub connection (session 06): a separate authorization from the account.
    github: Arc<GitHubService>,
}

impl CoreState {
    pub fn running(core: Arc<RunningCore>, history: Option<WorkspaceHistory>) -> Self {
        Self::new(Ok(core), history, LaunchAtSignIn::for_user())
    }

    /// `running`, with `startup` as the sign-in entry instead of the real one.
    #[cfg(test)]
    pub fn running_with(
        core: Arc<RunningCore>,
        history: Option<WorkspaceHistory>,
        startup: LaunchAtSignIn,
    ) -> Self {
        Self::new(Ok(core), history, startup)
    }

    /// The stores beside `history` (preferences, the beta activation, the
    /// account) do not depend on the Core: a start that failed keeps them, so
    /// a reset of the configuration finds them (QA B-05).
    pub fn unavailable(startup_error: &CortexError, history: Option<WorkspaceHistory>) -> Self {
        Self::new(
            Err(ErrorDto::from(startup_error)),
            history,
            LaunchAtSignIn::for_user(),
        )
    }

    fn new(
        core: Result<Arc<RunningCore>, ErrorDto>,
        history: Option<WorkspaceHistory>,
        startup: LaunchAtSignIn,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                core: RwLock::new(core),
                events: Mutex::new(None),
                closed: Mutex::new(false),
                preferences: history.as_ref().map(cortex_bootstrap::preferences_beside),
                beta_access: history.as_ref().map(cortex_bootstrap::beta_access_beside),
                onboarding: history
                    .as_ref()
                    .map(cortex_bootstrap::onboarding_beside)
                    .unwrap_or_else(OnboardingStore::volatile),
                unsaved: Mutex::new(AppPreferences::default()),
                startup,
                identity: Arc::new(cortex_bootstrap::identity_beside(history.as_ref())),
                github: Arc::new(cortex_bootstrap::github_beside(history.as_ref())),
                history,
            }),
        }
    }

    fn current(&self) -> Result<Arc<RunningCore>, ErrorDto> {
        self.shared
            .core
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The data directory of the Core that runs now (WIT-48: its voice clips).
    pub fn data_dir(&self) -> Result<std::path::PathBuf, ErrorDto> {
        Ok(self.current()?.data_dir().to_path_buf())
    }

    /// Whether a Core runs (or ran, once shut down): `false` when it did not
    /// start or a switch left none.
    pub fn has_core(&self) -> bool {
        self.current().is_ok()
    }

    pub fn status(&self) -> CoreStatusDto {
        self.status_with_home(home().as_deref())
    }

    /// `status` with the home directory that `data_dir_display` abbreviates.
    pub fn status_with_home(&self, home: Option<&str>) -> CoreStatusDto {
        let version = env!("CARGO_PKG_VERSION");
        match self.current() {
            Ok(core) => {
                let data_dir = core.data_dir().to_string_lossy().into_owned();
                CoreStatusDto {
                    version,
                    phase: Some(core.api().phase().as_str()),
                    startup_error: None,
                    data_dir_display: Some(abbreviate_home(&data_dir, home)),
                    data_dir: Some(data_dir),
                    mcp: core.mcp_endpoint().map(|endpoint| McpStatusDto {
                        endpoint: endpoint.to_owned(),
                        public_url: core.mcp_public_url().map(str::to_owned),
                    }),
                    mcp_notice: core.mcp_notice().map(|notice| McpNoticeDto {
                        code: notice.code,
                        message: notice.message.clone(),
                        remediation: notice.remediation.clone(),
                    }),
                }
            }
            Err(startup_error) => CoreStatusDto {
                version,
                phase: None,
                startup_error: Some(startup_error),
                data_dir: None,
                data_dir_display: None,
                mcp: None,
                mcp_notice: None,
            },
        }
    }

    /// Runs one Cortex API call on a blocking thread: `start_agent` waits up
    /// to 60 s and nothing may stall the window's thread. With the Core
    /// unavailable it rejects with the startup error instead.
    pub async fn call<T, F>(&self, call: F) -> Result<T, ErrorDto>
    where
        T: Send + 'static,
        F: FnOnce(&CortexApi) -> Result<T, CortexError> + Send + 'static,
    {
        let core = self.current()?;
        tauri::async_runtime::spawn_blocking(move || {
            call(core.api()).map_err(|error| ErrorDto::from(&error))
        })
        .await
        .map_err(|error| ErrorDto::task_failed(&error))?
    }

    /// Runs one account call on a blocking thread: signing in waits for the browser for up to five minutes.
    async fn account<F>(&self, call: F) -> Result<AccountDto, ErrorDto>
    where
        F: FnOnce(&IdentityService) -> Result<AccountView, CortexError> + Send + 'static,
    {
        let identity = Arc::clone(&self.shared.identity);
        tauri::async_runtime::spawn_blocking(move || {
            call(&identity)
                .map(|view| AccountDto::from(&view))
                .map_err(|error| ErrorDto::from(&error))
        })
        .await
        .map_err(|error| ErrorDto::task_failed(&error))?
    }

    /// The account, renewing its session when due.
    pub async fn account_status(&self) -> Result<AccountDto, ErrorDto> {
        self.account(IdentityService::status).await
    }

    /// The signed-in person's picture as a `data:` URI, or `None`; fetched on a blocking thread.
    pub async fn account_avatar(&self) -> Result<Option<String>, ErrorDto> {
        let identity = Arc::clone(&self.shared.identity);
        tauri::async_runtime::spawn_blocking(move || {
            identity.avatar().map_err(|error| ErrorDto::from(&error))
        })
        .await
        .map_err(|error| ErrorDto::task_failed(&error))?
    }

    /// Signs in with `provider` in the browser; returns once the person finishes, cancels or the time runs out.
    pub async fn sign_in(&self, provider: Provider) -> Result<AccountDto, ErrorDto> {
        self.account(move |identity| identity.sign_in(provider))
            .await
    }

    /// Cancels the sign-in or link in progress; `false` when there was none.
    pub fn cancel_sign_in(&self) -> bool {
        self.shared.identity.cancel()
    }

    /// Adds `provider` as another sign-in method of the account, in the browser.
    pub async fn link_identity(&self, provider: Provider) -> Result<AccountDto, ErrorDto> {
        self.account(move |identity| identity.link(provider)).await
    }

    /// Removes the sign-in method `identity_id`; the last one stays.
    pub async fn unlink_identity(&self, identity_id: String) -> Result<AccountDto, ErrorDto> {
        self.account(move |identity| identity.unlink(&identity_id))
            .await
    }

    /// Signs out; the projects and Agents are not touched.
    pub async fn sign_out(&self) -> Result<AccountDto, ErrorDto> {
        self.account(IdentityService::sign_out).await
    }

    // ------------------------------------------------------------ github --
    // The GitHub connection (session 06, ADR 0041) is outside the Core like the account, and a separate
    // authorization from it. Every call runs on a blocking thread: connecting waits for the person for minutes and
    // each remote call has its own time limit.

    async fn github_call<T, F>(&self, call: F) -> Result<T, ErrorDto>
    where
        T: Send + 'static,
        F: FnOnce(&GitHubService) -> Result<T, CortexError> + Send + 'static,
    {
        let github = Arc::clone(&self.shared.github);
        tauri::async_runtime::spawn_blocking(move || {
            call(&github).map_err(|error| ErrorDto::from(&error))
        })
        .await
        .map_err(|error| ErrorDto::task_failed(&error))?
    }

    pub async fn github_status(&self) -> Result<GitHubDto, ErrorDto> {
        self.github_call(|github| github.status().map(|view| GitHubDto::from(&view)))
            .await
    }

    /// Asks GitHub for a code and opens its page; nothing is kept until the person finishes.
    pub async fn github_begin_connect(&self) -> Result<ConnectPromptDto, ErrorDto> {
        self.github_call(|github| {
            github
                .begin_connect()
                .map(|prompt| ConnectPromptDto::from(&prompt))
        })
        .await
    }

    /// Waits for the person to enter the code at GitHub.
    pub async fn github_finish_connect(&self) -> Result<GitHubDto, ErrorDto> {
        self.github_call(|github| github.finish_connect().map(|view| GitHubDto::from(&view)))
            .await
    }

    /// Cancels the connection waiting for the person; `false` when there was none.
    pub fn github_cancel(&self) -> bool {
        self.shared.github.cancel()
    }

    /// Opens a named GitHub page in the browser.
    pub async fn github_open_page(&self, page: GitHubPage) -> Result<(), ErrorDto> {
        self.github_call(move |github| github.open_page(page)).await
    }

    pub async fn github_disconnect(&self) -> Result<GitHubDto, ErrorDto> {
        self.github_call(|github| github.disconnect().map(|view| GitHubDto::from(&view)))
            .await
    }

    pub async fn github_repositories(&self) -> Result<RepositoryListDto, ErrorDto> {
        self.github_call(|github| {
            github
                .repositories()
                .map(|list| RepositoryListDto::from(&list))
        })
        .await
    }

    pub async fn github_branches(&self, full_name: String) -> Result<BranchListDto, ErrorDto> {
        self.github_call(move |github| {
            github
                .branches(&full_name)
                .map(|list| BranchListDto::from(&list))
        })
        .await
    }

    /// A project's link and what Git and GitHub each say about it.
    pub async fn project_github(
        &self,
        project_id: ProjectId,
    ) -> Result<ProjectGitHubDto, ErrorDto> {
        let core = self.current()?;
        self.github_call(move |github| {
            github
                .project_status(core.api(), &project_id)
                .map(|status| ProjectGitHubDto::from(&status))
        })
        .await
    }

    /// What each CLI reports about its plan limits (ADR 0042), from the
    /// monitor's cache; `refresh` reads the CLIs again now. Never waits for a
    /// CLI, and is no use case of the Core: it answers in any phase.
    pub fn usage(&self, refresh: bool) -> Result<UsageDto, ErrorDto> {
        let core = self.current()?;
        let monitor = core.usage();
        let snapshot = if refresh {
            monitor.refresh()
        } else {
            monitor.snapshot()
        };
        Ok(UsageDto::from(&snapshot))
    }

    /// The workspaces a switch can go back to (ADR 0017).
    pub fn workspaces(&self) -> Result<WorkspacesDto, ErrorDto> {
        let core = self.current()?;
        let recent = match &self.shared.history {
            Some(history) => cortex_bootstrap::recent_workspaces(history, core.data_dir())
                .map_err(|error| ErrorDto::from(&error))?,
            None => Vec::new(),
        };
        let home = home();
        Ok(WorkspacesDto {
            recent: recent
                .iter()
                .map(|path| {
                    let path = path.to_string_lossy().into_owned();
                    WorkspaceDto {
                        path_display: abbreviate_home(&path, home.as_deref()),
                        path,
                    }
                })
                .collect(),
            remembered: self.shared.history.is_some(),
        })
    }

    /// The per-user preferences (S13.1) with the real state of the sign-in
    /// entry, read from the registry each time.
    pub fn preferences(&self) -> Result<PreferencesDto, ErrorDto> {
        let saved = match &self.shared.preferences {
            Some(store) => store.load().map_err(|error| ErrorDto::from(&error))?,
            None => lock(&self.shared.unsaved).clone(),
        };
        Ok(self.preferences_dto(saved))
    }

    /// The progress of the getting-started guide (WIT-28). A record that cannot be read is an error the window shows.
    pub fn onboarding(&self) -> Result<OnboardingView, ErrorDto> {
        self.shared
            .onboarding
            .load()
            .map_err(|error| ErrorDto::from(&error))
    }

    /// Applies one step of the guide and keeps it; nothing changes when the write fails.
    pub fn update_onboarding(&self, change: &OnboardingChange) -> Result<OnboardingView, ErrorDto> {
        self.shared
            .onboarding
            .update(change)
            .map_err(|error| ErrorDto::from(&error))
    }

    /// The beta access token of this install, or `None` before its activation (the activation code of the beta page).
    pub fn beta_access_token(&self) -> Result<Option<String>, ErrorDto> {
        match &self.shared.beta_access {
            Some(store) => store.load().map_err(|error| ErrorDto::from(&error)),
            None => Ok(None),
        }
    }

    /// Keeps the activation code once `verify` (the beta service) accepted it: the host checks it itself, so the
    /// activation screen is not the only gate (QA S-01). Without a data directory there is nowhere to keep it, and
    /// the service is not asked.
    pub fn activate_beta(
        &self,
        token: &str,
        verify: impl FnOnce(&str) -> Result<(), CortexError>,
    ) -> Result<(), ErrorDto> {
        if self.shared.beta_access.is_some() {
            verify(token).map_err(|error| ErrorDto::from(&error))?;
        }
        self.store_beta_access_token(token)
    }

    /// Keeps the activation code, sealed. Without a data directory there is nowhere to keep it.
    pub fn store_beta_access_token(&self, token: &str) -> Result<(), ErrorDto> {
        match &self.shared.beta_access {
            Some(store) => store.save(token).map_err(|error| ErrorDto::from(&error)),
            None => Err(ErrorDto::system(
                "beta.not_saved",
                "The activation code cannot be kept: Cortex has no data directory to keep it in."
                    .to_owned(),
                "Check that Cortex can write to its data directory, then try again.",
            )),
        }
    }

    /// Whether this launch invites feedback (Phase 4.1). Nothing is invited when the preferences cannot be read.
    pub fn feedback_invitation_due(&self) -> bool {
        match &self.shared.preferences {
            Some(store) => store.feedback_invitation_due().unwrap_or(false),
            None => false,
        }
    }

    /// Keeps a feedback entry the beta backend confirmed: the reminder never returns. Without a saved file there is
    /// nothing to keep, and no reminder is ever shown either.
    pub fn record_feedback_submitted(&self) -> Result<(), ErrorDto> {
        match &self.shared.preferences {
            Some(store) => store
                .record_feedback_submitted()
                .map_err(|error| ErrorDto::from(&error)),
            None => Ok(()),
        }
    }

    /// Saves the preferences, then makes the sign-in entry say what
    /// `launch_at_sign_in` asks. A default workspace is checked, kept for the
    /// next start, and never opened now.
    pub fn update_preferences(
        &self,
        preferences: AppPreferences,
        launch_at_sign_in: bool,
    ) -> Result<PreferencesDto, ErrorDto> {
        // The settings form does not carry the feedback reminder's state, so the saved state is kept.
        let kept = match &self.shared.preferences {
            Some(store) => store.load().unwrap_or_default(),
            None => lock(&self.shared.unsaved).clone(),
        };
        let preferences = AppPreferences {
            has_completed_first_launch: kept.has_completed_first_launch,
            has_submitted_feedback: kept.has_submitted_feedback,
            ..preferences
        };
        match &self.shared.preferences {
            Some(store) => store
                .save(&preferences)
                .map_err(|error| ErrorDto::from(&error))?,
            None => {
                if let Some(workspace) = &preferences.default_workspace {
                    cortex_bootstrap::check_default_workspace(workspace)
                        .map_err(|error| ErrorDto::from(&error))?;
                }
                *lock(&self.shared.unsaved) = preferences.clone();
            }
        }
        let startup = &self.shared.startup;
        let changed = if launch_at_sign_in {
            std::env::current_exe().and_then(|executable| startup.enable(&executable))
        } else {
            startup.disable()
        };
        changed.map_err(|error| {
            ErrorDto::system(
                "startup.not_changed",
                format!("Windows' sign-in entry for Cortex could not be changed: {error}"),
                "Check that you can edit HKEY_CURRENT_USER\\Software\\Microsoft\\Windows\\CurrentVersion\\Run.",
            )
        })?;
        Ok(self.preferences_dto(preferences))
    }

    fn preferences_dto(&self, preferences: AppPreferences) -> PreferencesDto {
        let launch_at_sign_in = std::env::current_exe()
            .and_then(|executable| self.shared.startup.is_enabled_for(&executable))
            .unwrap_or(false);
        PreferencesDto {
            notify_task_completed: preferences.notify_task_completed,
            notify_task_failed: preferences.notify_task_failed,
            notify_approval_required: preferences.notify_approval_required,
            default_workspace_missing: preferences
                .default_workspace
                .as_ref()
                .is_some_and(|path| !path.exists()),
            default_workspace: preferences
                .default_workspace
                .map(|path| path.to_string_lossy().into_owned()),
            card_width: preferences.card_width,
            card_height: preferences.card_height,
            launch_at_sign_in,
            remembered: self.shared.preferences.is_some(),
            logs_dir: self
                .logs_dir()
                .map(|dir| dir.to_string_lossy().into_owned()),
        }
    }

    /// The logs folder of the workspace that runs.
    pub fn logs_dir(&self) -> Option<PathBuf> {
        self.current().ok().map(|core| core.data_dir().join("logs"))
    }

    /// Moves the Core to the workspace `target` (ADR 0017), on a blocking
    /// thread: the shutdown waits for the running Agents to stop. The bridge
    /// forwards the old Core's events until the new Core replaces it, so the
    /// window sees those Agents stop. `Err` means the target was refused and
    /// nothing changed; otherwise every view must reload, and `error` says
    /// why the target does not run, when it does not.
    pub async fn switch_workspace<R: Runtime>(
        &self,
        app: AppHandle<R>,
        target: PathBuf,
    ) -> Result<WorkspaceSwitchDto, ErrorDto> {
        let state = self.clone();
        tauri::async_runtime::spawn_blocking(move || state.switch_blocking(app, target))
            .await
            .map_err(|error| ErrorDto::task_failed(&error))?
    }

    fn switch_blocking<R: Runtime>(
        &self,
        app: AppHandle<R>,
        target: PathBuf,
    ) -> Result<WorkspaceSwitchDto, ErrorDto> {
        let closed = self.closed();
        if *closed {
            return Err(ErrorDto::closing());
        }
        let current = self.current()?;
        let history = self.shared.history.as_ref();
        let (core, error) = match cortex_bootstrap::switch_workspace(&current, target, history) {
            WorkspaceSwitch::Refused(error) => return Err(ErrorDto::from(&error)),
            WorkspaceSwitch::Switched(core) => (Ok(Arc::new(core)), None),
            WorkspaceSwitch::Restored { core, error } => (Ok(Arc::new(core)), Some(error)),
            WorkspaceSwitch::NotStopped(error) => (Err(ErrorDto::from(&error)), Some(error)),
            WorkspaceSwitch::Failed {
                error,
                restore_error,
            } => (Err(ErrorDto::from(&restore_error)), Some(error)),
        };
        self.release_events();
        *self
            .shared
            .core
            .write()
            .unwrap_or_else(PoisonError::into_inner) = core;
        self.forward_events(app);
        drop(closed);
        Ok(WorkspaceSwitchDto {
            status: self.status(),
            error: error.as_ref().map(ErrorDto::from),
        })
    }

    /// Puts aside the `config.json` that kept the Core from starting, as
    /// `config.json.invalid`, and starts a Core over the same data directory,
    /// which recreates the file with default values (QA-010). Refused unless
    /// the startup error is `config.invalid`: a working configuration is
    /// never reset.
    pub async fn reset_configuration<R: Runtime>(
        &self,
        app: AppHandle<R>,
        options: cortex_bootstrap::BootOptions,
    ) -> Result<CoreStatusDto, ErrorDto> {
        let state = self.clone();
        tauri::async_runtime::spawn_blocking(move || state.reset_blocking(app, options))
            .await
            .map_err(|error| ErrorDto::task_failed(&error))?
    }

    fn reset_blocking<R: Runtime>(
        &self,
        app: AppHandle<R>,
        options: cortex_bootstrap::BootOptions,
    ) -> Result<CoreStatusDto, ErrorDto> {
        let closed = self.closed();
        if *closed {
            return Err(ErrorDto::closing());
        }
        match self.current() {
            Err(error) if error.code == "config.invalid" => {
                cortex_bootstrap::set_aside_config(&options)
                    .map_err(|error| ErrorDto::from(&error))?;
            }
            // A damaged record moves aside the same way (QA B-06).
            Err(error) if error.code == "storage.corrupt_record" => {
                cortex_bootstrap::set_aside_corrupt_records(&options)
                    .map_err(|error| ErrorDto::from(&error))?;
            }
            _ => {
                return Err(ErrorDto::system(
                    "config.reset_refused",
                    "Only a configuration that kept Cortex from starting can be reset".to_owned(),
                    "Change the setting in Settings or in config.json instead.",
                ));
            }
        }
        // A test never touches the home folder of the machine (QA B-01).
        #[cfg(not(test))]
        let start = cortex_bootstrap::start;
        #[cfg(test)]
        let start = cortex_bootstrap::start_isolated;
        let core = start(options)
            .map(Arc::new)
            .map_err(|error| ErrorDto::from(&error));
        *self
            .shared
            .core
            .write()
            .unwrap_or_else(PoisonError::into_inner) = core;
        self.forward_events(app);
        drop(closed);
        Ok(self.status())
    }

    /// Shuts down the Core that runs now, for good: the app is exiting. A
    /// switch in progress finishes first, and none starts afterwards. The
    /// bridge goes first, also the one such a switch has just subscribed.
    /// Without a Core it does nothing; repeated calls are no-ops.
    pub fn shutdown(&self) -> Result<(), CortexError> {
        let mut closed = self.closed();
        *closed = true;
        self.release_events();
        match self.current() {
            Ok(core) => core.shutdown(),
            Err(_) => Ok(()),
        }
    }

    /// Records that the window could not be opened; does nothing without a Core
    /// (its startup error was already reported).
    pub fn window_unavailable(&self) {
        if let Ok(core) = self.current() {
            core.record_window_unavailable();
        }
    }

    /// Records a step of the window's way out; does nothing without a Core.
    pub fn window_step(&self, step: WindowStep, window: Option<&str>) {
        if let Ok(core) = self.current() {
            core.record_window_step(step, window);
        }
    }

    /// Records that a closed window did not end the app in time; does nothing
    /// without a Core.
    pub fn window_close_stalled(&self, waited_secs: u32) {
        if let Ok(core) = self.current() {
            core.record_window_close_stalled(waited_secs);
        }
    }

    /// Forwards the Core's events to the window; does nothing without a Core.
    pub fn forward_events<R: Runtime>(&self, app: AppHandle<R>) {
        if let Ok(core) = self.current() {
            *self.subscription() = Some(events::subscribe(core.api(), app));
        }
    }

    /// Stops forwarding. The shutdown stops the Agents and so publishes events
    /// the closing window can no longer receive; call this before it.
    pub fn release_events(&self) {
        drop(self.subscription().take());
    }

    fn subscription(&self) -> MutexGuard<'_, Option<Subscription>> {
        self.shared
            .events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn closed(&self) -> MutexGuard<'_, bool> {
        self.shared
            .closed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

fn home() -> Option<String> {
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .and_then(|home| home.into_string().ok())
}

/// Writes the leading `home` of `path` as `~` (Windows paths compare without
/// regard to case); a path that merely shares the text, like `C:\Users\artur2`
/// next to `C:\Users\artur`, is left alone.
fn abbreviate_home(path: &str, home: Option<&str>) -> String {
    let home = home
        .map(|home| home.trim_end_matches(['\\', '/']))
        .filter(|home| !home.is_empty());
    let Some(home) = home else {
        return path.to_owned();
    };
    let Some(prefix) = path.get(..home.len()) else {
        return path.to_owned();
    };
    let same = if cfg!(windows) {
        prefix.eq_ignore_ascii_case(home)
    } else {
        prefix == home
    };
    let rest = &path[home.len()..];
    if same && (rest.is_empty() || rest.starts_with(['\\', '/'])) {
        format!("~{rest}")
    } else {
        path.to_owned()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::abbreviate_home;

    #[test]
    fn the_home_directory_becomes_a_tilde() {
        assert_eq!(
            abbreviate_home(
                r"C:\Users\artur\AppData\Local\Cortex",
                Some(r"C:\Users\artur")
            ),
            r"~\AppData\Local\Cortex"
        );
        assert_eq!(
            abbreviate_home("/home/artur/.local/share/Cortex", Some("/home/artur/")),
            "~/.local/share/Cortex"
        );
        assert_eq!(
            abbreviate_home(r"C:\Users\artur", Some(r"C:\Users\artur")),
            "~"
        );
    }

    #[test]
    fn a_path_outside_the_home_or_without_a_home_is_unchanged() {
        let outside = r"D:\Data\Cortex";
        assert_eq!(abbreviate_home(outside, Some(r"C:\Users\artur")), outside);
        assert_eq!(abbreviate_home(outside, None), outside);
        assert_eq!(abbreviate_home(outside, Some("")), outside);
        // Same text, different directory.
        let sibling = r"C:\Users\artur2\Cortex";
        assert_eq!(abbreviate_home(sibling, Some(r"C:\Users\artur")), sibling);
        // A multi-byte character at the cut must not panic.
        assert_eq!(abbreviate_home("é", Some("abc")), "é");
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_match_the_home_without_regard_to_case() {
        assert_eq!(
            abbreviate_home(r"c:\users\ARTUR\Cortex", Some(r"C:\Users\artur")),
            r"~\Cortex"
        );
    }
}
