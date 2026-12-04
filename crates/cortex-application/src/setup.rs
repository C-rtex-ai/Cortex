//! Runtime setup use cases (ADR 0015): the state of each runtime's CLI as the
//! Runtimes screen shows it, the first-run offer, and the install of the CLIs
//! the user selects.
//!
//! A check finds the CLI the way an Agent's start would (the adapter's
//! `health`), then asks the CLI for its version and whether it is signed in,
//! each through [`CommandPort`] with a timeout, on threads of their own,
//! never under a lock. A runtime is `ready` only when its CLI answered and
//! said it is signed in: finding the executable is not enough.
//!
//! An install job runs the selected runtimes one after the other: an existing
//! CLI is kept as it is (never replaced, never downgraded), a missing one is
//! installed with the adapter's official method, then checked again. One job
//! runs at a time; it can be cancelled, which ends the installer's process
//! tree, and the Core cancels it when it shuts down. Neither the output of a
//! sign-in check (it may name the account) nor an installer's output is ever
//! logged; the window shows the last line of an installer as its progress.

use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, RuntimeId};
use cortex_domain::ports::{ClockPort, IdPort, LogLevel, LogPort, LogRecord, RuntimeRegistryPort};
use cortex_domain::runtime::{AgentRuntime, ModelOptions};
use cortex_domain::setup::{
    CommandOutcome, CommandPort, CommandSpec, RuntimeSetup, SignIn, parse_version,
};
use cortex_domain::time::Timestamp;

use crate::threads::{Spawn, os_thread};
use crate::{Access, CortexApi};

const MODULE: &str = "application.setup";
/// How long a CLI may take to print its version or its sign-in state. The
/// first start after an update can take tens of seconds.
const PROBE_TIMEOUT: Duration = Duration::from_secs(45);
/// How long an installer may run (a CLI is a download of a few hundred MB).
const INSTALL_TIMEOUT: Duration = Duration::from_secs(20 * 60);
/// Lines this short are spinner frames, not progress worth showing.
const MIN_PROGRESS_CHARS: usize = 3;
const MAX_MESSAGE_CHARS: usize = 300;

/// What the user can do with a runtime's CLI now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupStatus {
    /// Not checked yet; a check is running.
    Checking,
    /// The CLI was not found.
    NotInstalled,
    /// Found and answering, but whether it is signed in is not known.
    Installed,
    /// Found and answering, and it says it is not signed in.
    SignInRequired,
    /// Found and answering, not signed in to any provider, but usable
    /// without one (OpenCode's free models).
    Limited,
    /// Found, answering and signed in.
    Ready,
    /// Found but not usable as it is: it does not answer, or the configured
    /// path is wrong.
    Unavailable,
}

impl SetupStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Checking => "checking",
            Self::NotInstalled => "not_installed",
            Self::Installed => "installed",
            Self::SignInRequired => "sign_in_required",
            Self::Limited => "limited",
            Self::Ready => "ready",
            Self::Unavailable => "unavailable",
        }
    }
}

/// Where an install of one runtime is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallState {
    Queued,
    /// Looking for an existing installation first.
    Checking,
    Installing,
    Verifying,
    Installed,
    /// A working CLI was there already and was kept.
    AlreadyInstalled,
    Failed,
    Cancelled,
}

impl InstallState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Checking => "checking",
            Self::Installing => "installing",
            Self::Verifying => "verifying",
            Self::Installed => "installed",
            Self::AlreadyInstalled => "already_installed",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }

    fn is_active(self) -> bool {
        matches!(
            self,
            Self::Queued | Self::Checking | Self::Installing | Self::Verifying
        )
    }
}

/// The last install of one runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallTaskView {
    pub state: InstallState,
    /// Progress while it runs; the result, or why it failed, once it ended.
    pub message: Option<String>,
    pub remediation: Option<String>,
    pub started_at: Timestamp,
    pub ended_at: Option<Timestamp>,
}

/// How a runtime's CLI can be installed, by Cortex or by hand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOffer {
    /// `winget`, `npm` or `vendor_installer`.
    pub method: &'static str,
    pub source: String,
    pub manual_command: &'static str,
    pub docs_url: &'static str,
}

/// One runtime on the Runtimes screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSetupItem {
    pub runtime_id: String,
    pub display_name: String,
    pub status: SetupStatus,
    /// A check is running (the status is the previous one's, if any).
    pub checking: bool,
    pub checked_at: Option<Timestamp>,
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
    /// What the check found, for people: why it is not usable, or what is
    /// still to do.
    pub message: Option<String>,
    pub remediation: Option<String>,
    /// `None` for a runtime Cortex cannot install.
    pub install: Option<InstallOffer>,
    /// Whether Cortex may install it now: not found, an offer, no job.
    pub can_install: bool,
    pub sign_in_command: Option<&'static str>,
    pub sign_in_required: bool,
    pub task: Option<InstallTaskView>,
}

/// Everything the Runtimes screen shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSetupView {
    /// Offer the setup on its own: it was never finished and no Agent exists.
    pub first_run: bool,
    /// An install job is running.
    pub installing: bool,
    pub runtimes: Vec<RuntimeSetupItem>,
}

/// What one check found.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Check {
    at: Timestamp,
    found: Found,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Found {
    /// `health` failed: `code` tells whether the CLI is missing.
    Missing {
        code: String,
        message: String,
        remediation: Option<String>,
    },
    /// Found, but its version check failed.
    Unresponsive {
        executable: PathBuf,
        problem: String,
    },
    Answering {
        executable: Option<PathBuf>,
        version: Option<String>,
        sign_in: SignIn,
    },
}

impl Found {
    fn is_missing(&self) -> bool {
        matches!(self, Self::Missing { code, .. } if code == "runtime.not_installed")
    }
}

#[derive(Default)]
struct Entry {
    /// The last check recorded, and the sequence number of its start.
    check: Option<(u64, Check)>,
    /// Sequence number of the last check started; a check records its
    /// result only when nothing newer was recorded.
    started: u64,
    in_flight: usize,
    task: Option<InstallTaskView>,
}

#[derive(Default)]
struct BoardState {
    entries: HashMap<String, Entry>,
    /// The cancel flag of the running job.
    job: Option<Arc<AtomicBool>>,
    stopping: bool,
}

/// The state of runtime setup, shared by the use cases and their threads.
pub(crate) struct RuntimeSetupBoard {
    state: Mutex<BoardState>,
    /// Signalled when a job ends.
    job_ended: Condvar,
    /// Set once the Core shuts down: every running probe ends.
    stop: Arc<AtomicBool>,
    commands: Arc<dyn CommandPort>,
    runtimes: Arc<dyn RuntimeRegistryPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    log: Arc<dyn LogPort>,
    /// Starts the threads of the checks and of the install job; tests replace
    /// it with one the OS refuses.
    spawn: Mutex<Spawn>,
}

impl RuntimeSetupBoard {
    pub(crate) fn new(
        commands: Arc<dyn CommandPort>,
        runtimes: Arc<dyn RuntimeRegistryPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
        log: Arc<dyn LogPort>,
    ) -> Self {
        Self {
            state: Mutex::default(),
            job_ended: Condvar::new(),
            stop: Arc::new(AtomicBool::new(false)),
            commands,
            runtimes,
            clock,
            ids,
            log,
            spawn: Mutex::new(os_thread),
        }
    }

    #[cfg(test)]
    fn set_spawn(&self, spawn: Spawn) {
        *self.spawn.lock().unwrap_or_else(PoisonError::into_inner) = spawn;
    }

    fn spawn(&self) -> Spawn {
        *self.spawn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn state(&self) -> MutexGuard<'_, BoardState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a check of each runtime that has none yet (`all`: of each one),
    /// except those an install job is working on and those a check is
    /// running for (its result is as fresh). Returns at once.
    pub(crate) fn check(self: &Arc<Self>, all: bool) {
        let mut started = Vec::new();
        {
            let mut state = self.state();
            if state.stopping {
                return;
            }
            for runtime in self.runtimes.runtimes() {
                let entry = state
                    .entries
                    .entry(runtime.runtime_id().as_str().to_owned())
                    .or_default();
                let busy = entry
                    .task
                    .as_ref()
                    .is_some_and(|task| task.state.is_active());
                if busy || entry.in_flight > 0 || !(all || entry.check.is_none()) {
                    continue;
                }
                entry.started += 1;
                entry.in_flight += 1;
                started.push((runtime, entry.started));
            }
        }
        let spawn = self.spawn();
        for (runtime, sequence) in started {
            let board = Arc::clone(self);
            let runtime_id = runtime.runtime_id().as_str().to_owned();
            let check = move || {
                let correlation_id = CorrelationId::generate(board.ids.as_ref());
                let check = board.diagnose(runtime.as_ref(), &board.stop, &correlation_id);
                let mut state = board.state();
                let entry = state
                    .entries
                    .entry(runtime.runtime_id().as_str().to_owned())
                    .or_default();
                entry.in_flight -= 1;
                if let Some(check) = check {
                    record(entry, sequence, check);
                }
            };
            if let Err(error) = spawn("cortex-setup-check", Box::new(check)) {
                self.check_not_started(&runtime_id, sequence, &error);
            }
        }
    }

    /// The thread of check `sequence` could not be created: the check is not in
    /// flight, and the runtime shows why it was not checked instead of staying
    /// "checking". Only a check asked for again (`check(true)`) tries it anew.
    fn check_not_started(&self, runtime_id: &str, sequence: u64, error: &io::Error) {
        let at = self.clock.now();
        if let Some(entry) = self.state().entries.get_mut(runtime_id) {
            entry.in_flight = entry.in_flight.saturating_sub(1);
            let found = Found::Missing {
                code: "setup.check_not_started".to_owned(),
                message: "The check could not start: the system refused to create a thread."
                    .to_owned(),
                remediation: Some("Close programs to free resources, then check again.".to_owned()),
            };
            record(entry, sequence, Check { at, found });
        }
        self.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "setup.check_not_started",
                &CorrelationId::generate(self.ids.as_ref()),
            )
            .field("runtime_id", runtime_id)
            .field("reason", error.to_string()),
        );
    }

    /// Finds the CLI as a start would, then asks it for its version and its
    /// sign-in. Blocks for at most two probe timeouts. `None` when `cancel`
    /// stopped a probe: nothing was learnt, and nothing is recorded.
    fn diagnose(
        &self,
        runtime: &dyn AgentRuntime,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Option<Check> {
        let at = self.clock.now();
        let report = match runtime.health(correlation_id) {
            Ok(report) => report,
            Err(error) => {
                return Some(Check {
                    at,
                    found: Found::Missing {
                        code: error.code().to_owned(),
                        message: error.message().to_owned(),
                        remediation: error.remediation().map(str::to_owned),
                    },
                });
            }
        };
        let Some(setup) = runtime.setup() else {
            // Nothing to ask: what health and the adapter know is all there
            // is, and it is shown (QA B-09: Cursor showed no executable).
            return Some(Check {
                at,
                found: Found::Answering {
                    executable: report.executable,
                    version: runtime.identity().cli_version,
                    sign_in: SignIn::Unknown,
                },
            });
        };
        let Some(executable) = report.executable else {
            return Some(Check {
                at,
                found: Found::Answering {
                    executable: None,
                    version: None,
                    sign_in: SignIn::Unknown,
                },
            });
        };
        let probe = |args: &[&str]| {
            let mut spec = CommandSpec::new(&executable, args, PROBE_TIMEOUT);
            spec.environment = setup
                .probe_environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
            spec
        };
        let version_spec = probe(setup.version_args);
        let version = match self
            .commands
            .run(&version_spec, &mut |_| {}, cancel, correlation_id)
        {
            Ok(outcome) if outcome.cancelled => return None,
            Ok(outcome) if outcome.succeeded() => {
                parse_version(&outcome.stdout).or_else(|| parse_version(&outcome.stderr))
            }
            Ok(outcome) => {
                return Some(Check {
                    at,
                    found: Found::Unresponsive {
                        problem: probe_problem(&executable, setup.version_args, &outcome),
                        executable,
                    },
                });
            }
            Err(error) => {
                return Some(Check {
                    at,
                    found: Found::Unresponsive {
                        problem: error.message().to_owned(),
                        executable,
                    },
                });
            }
        };
        let sign_in_spec = probe(setup.sign_in.args);
        // The answer may name the account: it is read and dropped here.
        let sign_in = match self
            .commands
            .run(&sign_in_spec, &mut |_| {}, cancel, correlation_id)
        {
            Ok(outcome) if outcome.cancelled => return None,
            Ok(outcome) if !outcome.timed_out => (setup.sign_in.read)(&outcome),
            _ => SignIn::Unknown,
        };
        Some(Check {
            at,
            found: Found::Answering {
                executable: Some(executable),
                version,
                sign_in,
            },
        })
    }

    /// Starts a job over `selected`, in order, and runs `after` on its thread
    /// once the job is over. Refused while one runs.
    fn install(
        self: &Arc<Self>,
        selected: Vec<Arc<dyn AgentRuntime>>,
        correlation_id: &CorrelationId,
        after: impl FnOnce() + Send + 'static,
    ) -> Result<(), CortexError> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut state = self.state();
            if state.stopping {
                return Err(stopping(correlation_id));
            }
            if state.job.is_some() {
                return Err(busy(correlation_id));
            }
            let now = self.clock.now();
            for runtime in &selected {
                let entry = state
                    .entries
                    .entry(runtime.runtime_id().as_str().to_owned())
                    .or_default();
                entry.task = Some(InstallTaskView {
                    state: InstallState::Queued,
                    message: None,
                    remediation: None,
                    started_at: now,
                    ended_at: None,
                });
            }
            state.job = Some(Arc::clone(&cancel));
        }
        let board = Arc::clone(self);
        let job_correlation_id = correlation_id.clone();
        let job_runtimes = selected.clone();
        let job = move || {
            for runtime in &job_runtimes {
                if cancel.load(Ordering::SeqCst) {
                    board.end_task(
                        runtime.as_ref(),
                        InstallState::Cancelled,
                        Some("Cancelled before it started.".to_owned()),
                        None,
                    );
                    continue;
                }
                board.install_one(runtime.as_ref(), &cancel, &job_correlation_id);
            }
            board.state().job = None;
            board.job_ended.notify_all();
            after();
        };
        match self.spawn()("cortex-setup-install", Box::new(job)) {
            Ok(()) => Ok(()),
            Err(error) => Err(self.abandon_job(&selected, &error, correlation_id)),
        }
    }

    /// Runs `work` as the install job (WIT-59): Ponytail and the Obscura
    /// browser install through the same job as the CLIs, so only one install
    /// runs at a time, `cancel_runtime_install` cancels it, and the Core waits
    /// for it, cancelled, when it shuts down. Refused while a job runs.
    pub(crate) fn run_job(
        self: &Arc<Self>,
        correlation_id: &CorrelationId,
        work: impl FnOnce(&dyn CommandPort, &AtomicBool) + Send + 'static,
    ) -> Result<(), CortexError> {
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut state = self.state();
            if state.stopping {
                return Err(stopping(correlation_id));
            }
            if state.job.is_some() {
                return Err(busy(correlation_id));
            }
            state.job = Some(Arc::clone(&cancel));
        }
        let board = Arc::clone(self);
        let job = move || {
            work(board.commands.as_ref(), &cancel);
            board.state().job = None;
            board.job_ended.notify_all();
        };
        self.spawn()("cortex-setup-install", Box::new(job)).map_err(|error| {
            self.state().job = None;
            self.job_ended.notify_all();
            CortexError::new(
                "setup.thread_not_started",
                ErrorCategory::Internal,
                "The install could not start: the system refused to create a thread",
                correlation_id,
            )
            .with_cause(error)
        })
    }

    /// The thread of the install job could not be created: nothing was
    /// installed, so the queued tasks fail, the job is over, and the use case
    /// answers with why.
    fn abandon_job(
        &self,
        selected: &[Arc<dyn AgentRuntime>],
        error: &io::Error,
        correlation_id: &CorrelationId,
    ) -> CortexError {
        for runtime in selected {
            self.end_task(
                runtime.as_ref(),
                InstallState::Failed,
                Some(
                    "The install could not start: the system refused to create a thread."
                        .to_owned(),
                ),
                Some("Close programs to free resources, then try again.".to_owned()),
            );
        }
        self.state().job = None;
        self.job_ended.notify_all();
        self.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "setup.install_not_started",
                correlation_id,
            )
            .field("reason", error.to_string()),
        );
        CortexError::new(
            "setup.thread_not_started",
            ErrorCategory::Internal,
            "The install could not start: the system refused to create a thread",
            correlation_id,
        )
        .with_remediation("Close programs to free resources, then try again.")
        .with_cause(io::Error::new(error.kind(), error.to_string()))
    }

    fn install_one(
        &self,
        runtime: &dyn AgentRuntime,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) {
        let runtime_id = runtime.runtime_id().as_str().to_owned();
        let name = runtime.identity().display_name;
        let Some(setup) = runtime.setup() else {
            self.end_task(
                runtime,
                InstallState::Failed,
                Some(format!("Cortex cannot install {name}.")),
                None,
            );
            return;
        };
        self.update_task(
            &runtime_id,
            InstallState::Checking,
            Some("Looking for an existing installation…".to_owned()),
        );
        let Some(before) = self.record_check(runtime, cancel, correlation_id) else {
            self.end_task(
                runtime,
                InstallState::Cancelled,
                Some("Cancelled.".to_owned()),
                None,
            );
            self.log_install(&runtime_id, &setup, "cancelled", None, correlation_id);
            return;
        };
        match &before.found {
            Found::Answering { version, .. } => {
                let message = match version {
                    Some(version) => {
                        format!("{name} {version} is already installed; Cortex kept it as it is.")
                    }
                    None => format!("{name} is already installed; Cortex kept it as it is."),
                };
                self.end_task(runtime, InstallState::AlreadyInstalled, Some(message), None);
                self.log_install(
                    &runtime_id,
                    &setup,
                    "already_installed",
                    None,
                    correlation_id,
                );
                return;
            }
            Found::Unresponsive {
                executable,
                problem,
            } => {
                // Never replace what is there: the user decides.
                self.end_task(
                    runtime,
                    InstallState::Failed,
                    Some(format!(
                        "{name} is installed at {} but does not answer ({problem}). Cortex does not replace an existing installation.",
                        executable.display()
                    )),
                    Some(format!("Repair or reinstall it by hand: {}", setup.manual_install)),
                );
                self.log_install(&runtime_id, &setup, "unresponsive", None, correlation_id);
                return;
            }
            Found::Missing { message, .. } if setup.configured_executable.is_some() => {
                // The user chose where it lives: an install elsewhere would
                // not be the one Cortex starts.
                self.end_task(
                    runtime,
                    InstallState::Failed,
                    Some(format!("{message}. Cortex does not install over a path set in config.json.")),
                    Some(format!(
                        "Fix or remove `runtimes.{runtime_id}.executable` in config.json, then restart Cortex."
                    )),
                );
                self.log_install(&runtime_id, &setup, "configured_path", None, correlation_id);
                return;
            }
            Found::Missing {
                code,
                message,
                remediation,
            } if code != "runtime.not_installed" => {
                // A configuration problem, which an install would not fix.
                self.end_task(
                    runtime,
                    InstallState::Failed,
                    Some(message.clone()),
                    remediation.clone(),
                );
                self.log_install(&runtime_id, &setup, "not_installable", None, correlation_id);
                return;
            }
            Found::Missing { .. } => {}
        }
        if cancel.load(Ordering::SeqCst) {
            self.end_task(
                runtime,
                InstallState::Cancelled,
                Some("Cancelled.".to_owned()),
                None,
            );
            return;
        }
        let spec =
            match self
                .commands
                .install_command(&setup.install, INSTALL_TIMEOUT, correlation_id)
            {
                Ok(spec) => spec,
                Err(error) => {
                    self.end_task(
                        runtime,
                        InstallState::Failed,
                        Some(format!(
                            "{}. Cortex could not install {name}.",
                            error.message()
                        )),
                        Some(format!(
                            "{} Or install it by hand: {}",
                            error.remediation().unwrap_or_default(),
                            setup.manual_install
                        )),
                    );
                    self.log_install(&runtime_id, &setup, "tool_missing", None, correlation_id);
                    return;
                }
            };
        self.update_task(
            &runtime_id,
            InstallState::Installing,
            Some(format!("Installing with {}…", setup.install.source())),
        );
        self.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "setup.install_started",
                correlation_id,
            )
            .field("runtime_id", runtime_id.as_str())
            .field("method", setup.install.kind()),
        );
        let mut on_line = |line: &str| {
            if line.chars().count() >= MIN_PROGRESS_CHARS {
                self.set_progress(&runtime_id, clip(line));
            }
        };
        let outcome = self
            .commands
            .run(&spec, &mut on_line, cancel, correlation_id);
        let outcome = match outcome {
            Ok(outcome) => outcome,
            Err(error) => {
                self.end_task(
                    runtime,
                    InstallState::Failed,
                    Some(error.message().to_owned()),
                    Some(format!("Install it by hand: {}", setup.manual_install)),
                );
                self.log_install(&runtime_id, &setup, "launch_failed", None, correlation_id);
                return;
            }
        };
        if outcome.cancelled {
            self.end_task(
                runtime,
                InstallState::Cancelled,
                Some("Cancelled; the installer was stopped.".to_owned()),
                Some(format!(
                    "Check {name} again, or install it by hand: {}",
                    setup.manual_install
                )),
            );
            self.log_install(&runtime_id, &setup, "cancelled", None, correlation_id);
            return;
        }
        self.update_task(
            &runtime_id,
            InstallState::Verifying,
            Some(format!("Checking {name}…")),
        );
        let Some(after) = self.record_check(runtime, cancel, correlation_id) else {
            self.end_task(
                runtime,
                InstallState::Cancelled,
                Some(format!(
                    "Cancelled while checking {name} after its installer ended."
                )),
                Some("Check again to see whether it is installed.".to_owned()),
            );
            self.log_install(
                &runtime_id,
                &setup,
                "cancelled",
                outcome.exit_code,
                correlation_id,
            );
            return;
        };
        let result = match (&after.found, outcome.succeeded()) {
            (Found::Answering { version, .. }, _) => {
                let message = match version {
                    Some(version) => format!("{name} {version} is installed."),
                    None => format!("{name} is installed."),
                };
                self.end_task(runtime, InstallState::Installed, Some(message), None);
                "installed"
            }
            (found, succeeded) => {
                let why = if outcome.timed_out {
                    format!(
                        "The installer did not finish within {} minutes.",
                        INSTALL_TIMEOUT.as_secs() / 60
                    )
                } else if !succeeded {
                    match (outcome.exit_code, outcome.last_line()) {
                        (Some(code), Some(line)) => {
                            format!(
                                "The installer ended with code {}: {}",
                                exit_text(code),
                                clip(line)
                            )
                        }
                        (Some(code), None) => {
                            format!("The installer ended with code {}.", exit_text(code))
                        }
                        (None, _) => "The installer was ended.".to_owned(),
                    }
                } else if found.is_missing() {
                    format!("The installer finished, but Cortex cannot find {name} yet.")
                } else {
                    format!("The installer finished, but {name} does not answer yet.")
                };
                self.end_task(
                    runtime,
                    InstallState::Failed,
                    Some(why),
                    Some(format!(
                        "Check the network and try again, or install it by hand: {}. If it is installed in another place, set `runtimes.{runtime_id}.executable` in config.json.",
                        setup.manual_install
                    )),
                );
                "failed"
            }
        };
        self.log_install(
            &runtime_id,
            &setup,
            result,
            outcome.exit_code,
            correlation_id,
        );
    }

    /// Runs a check now, on this thread, and records it; `None` when it was
    /// cancelled.
    fn record_check(
        &self,
        runtime: &dyn AgentRuntime,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Option<Check> {
        let runtime_id = runtime.runtime_id().as_str().to_owned();
        let sequence = {
            let mut state = self.state();
            let entry = state.entries.entry(runtime_id.clone()).or_default();
            entry.started += 1;
            entry.in_flight += 1;
            entry.started
        };
        let check = self.diagnose(runtime, cancel, correlation_id);
        let mut state = self.state();
        let entry = state.entries.entry(runtime_id).or_default();
        entry.in_flight -= 1;
        if let Some(check) = &check {
            record(entry, sequence, check.clone());
        }
        check
    }

    fn update_task(&self, runtime_id: &str, next: InstallState, message: Option<String>) {
        let mut state = self.state();
        if let Some(task) = state
            .entries
            .get_mut(runtime_id)
            .and_then(|entry| entry.task.as_mut())
        {
            task.state = next;
            task.message = message;
        }
    }

    fn set_progress(&self, runtime_id: &str, line: String) {
        let mut state = self.state();
        if let Some(task) = state
            .entries
            .get_mut(runtime_id)
            .and_then(|entry| entry.task.as_mut())
            && task.state == InstallState::Installing
        {
            task.message = Some(line);
        }
    }

    fn end_task(
        &self,
        runtime: &dyn AgentRuntime,
        end: InstallState,
        message: Option<String>,
        remediation: Option<String>,
    ) {
        let now = self.clock.now();
        let mut state = self.state();
        if let Some(task) = state
            .entries
            .get_mut(runtime.runtime_id().as_str())
            .and_then(|entry| entry.task.as_mut())
        {
            task.state = end;
            task.message = message;
            task.remediation = remediation;
            task.ended_at = Some(now);
        }
    }

    fn log(&self, record: LogRecord) {
        self.log.log(record);
    }

    fn log_install(
        &self,
        runtime_id: &str,
        setup: &RuntimeSetup,
        result: &str,
        exit_code: Option<i32>,
        correlation_id: &CorrelationId,
    ) {
        let level = if result == "installed" || result == "already_installed" {
            LogLevel::Info
        } else {
            LogLevel::Warn
        };
        let mut record = LogRecord::new(level, MODULE, "setup.install_finished", correlation_id)
            .field("runtime_id", runtime_id)
            .field("method", setup.install.kind())
            .field("result", result);
        if let Some(code) = exit_code {
            record = record.field("exit_code", exit_text(code));
        }
        self.log(record);
    }

    fn cancel(&self) {
        if let Some(cancel) = &self.state().job {
            cancel.store(true, Ordering::SeqCst);
        }
    }

    /// Refuses new checks and jobs, cancels the running job and its probes,
    /// and waits up to `timeout` for the job to end.
    pub(crate) fn shut_down(&self, timeout: Duration) {
        self.stop.store(true, Ordering::SeqCst);
        let mut state = self.state();
        state.stopping = true;
        if let Some(cancel) = &state.job {
            cancel.store(true, Ordering::SeqCst);
        }
        drop(
            self.job_ended
                .wait_timeout_while(state, timeout, |state| state.job.is_some()),
        );
    }

    pub(crate) fn view(&self, first_run: bool) -> RuntimeSetupView {
        let state = self.state();
        let runtimes = self
            .runtimes
            .runtimes()
            .into_iter()
            .map(|runtime| {
                let entry = state.entries.get(runtime.runtime_id().as_str());
                item(runtime.as_ref(), entry, state.job.is_some())
            })
            .collect();
        RuntimeSetupView {
            first_run,
            installing: state.job.is_some(),
            runtimes,
        }
    }
}

/// Records `check`, started as `sequence`, unless a newer one was recorded.
fn record(entry: &mut Entry, sequence: u64, check: Check) {
    if entry
        .check
        .as_ref()
        .is_none_or(|(recorded, _)| *recorded < sequence)
    {
        entry.check = Some((sequence, check));
    }
}

fn item(runtime: &dyn AgentRuntime, entry: Option<&Entry>, job_running: bool) -> RuntimeSetupItem {
    let identity = runtime.identity();
    let setup = runtime.setup();
    let check = entry
        .and_then(|entry| entry.check.as_ref())
        .map(|(_, check)| check);
    let checking = entry.is_some_and(|entry| entry.in_flight > 0);
    let required = setup.as_ref().is_some_and(|setup| setup.sign_in_required);
    let sign_in_command = setup.as_ref().map(|setup| setup.sign_in_command);
    let name = identity.display_name.clone();
    let (status, executable, version, message, remediation) = match check.map(|check| &check.found)
    {
        None => (SetupStatus::Checking, None, None, None, None),
        Some(Found::Missing { message, .. })
            if setup
                .as_ref()
                .is_some_and(|setup| setup.configured_executable.is_some()) =>
        {
            // The user chose where it lives; installing elsewhere would not fix it.
            (
                SetupStatus::Unavailable,
                None,
                None,
                Some(message.clone()),
                Some(format!(
                    "Fix or remove `runtimes.{}.executable` in config.json, then restart Cortex.",
                    identity.runtime_id.as_str()
                )),
            )
        }
        Some(
            found @ Found::Missing {
                message,
                remediation,
                ..
            },
        ) => (
            if found.is_missing() {
                SetupStatus::NotInstalled
            } else {
                SetupStatus::Unavailable
            },
            None,
            None,
            Some(message.clone()),
            remediation.clone(),
        ),
        Some(Found::Unresponsive {
            executable,
            problem,
        }) => (
            SetupStatus::Unavailable,
            Some(executable.clone()),
            None,
            Some(format!("{name} was found but does not answer: {problem}")),
            setup
                .as_ref()
                .map(|setup| format!("Repair or reinstall it by hand: {}", setup.manual_install)),
        ),
        Some(Found::Answering {
            executable,
            version,
            sign_in,
        }) => {
            let (status, message, remediation) = match (sign_in, required, sign_in_command) {
                (SignIn::SignedIn, _, _) => (SetupStatus::Ready, None, None),
                (SignIn::SignedOut, true, Some(command)) => (
                    SetupStatus::SignInRequired,
                    Some(format!("{name} is installed but not signed in.")),
                    Some(format!("Run `{command}` in a terminal, then check again.")),
                ),
                (SignIn::SignedOut, false, Some(command)) => (
                    SetupStatus::Limited,
                    Some(format!(
                        "{name} has no provider signed in: only its free models work."
                    )),
                    Some(format!("Run `{command}` in a terminal to add a provider.")),
                ),
                (_, _, Some(command)) => (
                    SetupStatus::Installed,
                    Some(format!(
                        "Cortex could not tell whether {name} is signed in."
                    )),
                    Some(format!("Run `{command}` in a terminal if it is not.")),
                ),
                (_, _, None) => (SetupStatus::Installed, None, None),
            };
            (
                status,
                executable.clone(),
                version.clone(),
                message,
                remediation,
            )
        }
    };
    let configured = setup
        .as_ref()
        .is_some_and(|setup| setup.configured_executable.is_some());
    let install = setup.as_ref().map(|setup| InstallOffer {
        method: setup.install.kind(),
        source: setup.install.source(),
        manual_command: setup.manual_install,
        docs_url: setup.docs_url,
    });
    RuntimeSetupItem {
        runtime_id: identity.runtime_id.as_str().to_owned(),
        display_name: identity.display_name,
        can_install: install.is_some()
            && !configured
            && status == SetupStatus::NotInstalled
            && !job_running,
        status,
        checking,
        checked_at: check.map(|check| check.at),
        executable,
        version,
        message,
        remediation,
        install,
        sign_in_command,
        sign_in_required: required,
        task: entry.and_then(|entry| entry.task.clone()),
    }
}

impl RuntimeSetupBoard {
    /// The model names the New agent dialog offers for a runtime: none, the
    /// names its adapter declares, or the names its CLI lists, read now with
    /// the probes' timeout. A CLI that cannot be found fails with its health's
    /// reason; one that does not answer or exits with an error fails with
    /// `runtime.models_unavailable`, never with an empty list.
    pub(crate) fn list_models(
        &self,
        runtime: &dyn AgentRuntime,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<String>, CortexError> {
        let listing = match runtime.models().options {
            ModelOptions::None => return Ok(Vec::new()),
            ModelOptions::Fixed(names) => {
                return Ok(names.iter().map(|name| (*name).to_owned()).collect());
            }
            ModelOptions::Listed(listing) => listing,
        };
        let report = runtime.health(correlation_id)?;
        let Some(executable) = report.executable else {
            return Err(models_unavailable(runtime, "its executable is not known", correlation_id));
        };
        let mut spec = CommandSpec::new(&executable, listing.args, PROBE_TIMEOUT);
        if let Some(setup) = runtime.setup() {
            spec.environment = setup
                .probe_environment
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect();
        }
        let not_cancelled = AtomicBool::new(false);
        let outcome = self
            .commands
            .run(&spec, &mut |_| {}, &not_cancelled, correlation_id)?;
        if outcome.timed_out {
            return Err(models_unavailable(runtime, "its command did not answer in time", correlation_id));
        }
        if !outcome.succeeded() {
            return Err(models_unavailable(runtime, "its command failed", correlation_id));
        }
        Ok((listing.read)(&outcome))
    }
}

fn models_unavailable(runtime: &dyn AgentRuntime, reason: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.models_unavailable",
        ErrorCategory::Integration,
        format!("Could not list the models of {}: {reason}", runtime.identity().display_name),
        correlation_id,
    )
    .with_remediation("Check that the runtime's CLI answers its version command, then open the dialog again.")
}

fn probe_problem(executable: &std::path::Path, args: &[&str], outcome: &CommandOutcome) -> String {
    let command = format!(
        "{} {}",
        executable
            .file_name()
            .map(|name| name.to_string_lossy())
            .unwrap_or_default(),
        args.join(" ")
    );
    if outcome.timed_out {
        format!(
            "`{command}` did not answer within {} s",
            PROBE_TIMEOUT.as_secs()
        )
    } else if outcome.cancelled {
        format!("`{command}` was stopped")
    } else {
        match (outcome.exit_code, outcome.last_line()) {
            (Some(code), Some(line)) => {
                format!(
                    "`{command}` ended with code {}: {}",
                    exit_text(code),
                    clip(line)
                )
            }
            (Some(code), None) => format!("`{command}` ended with code {}", exit_text(code)),
            (None, _) => format!("`{command}` was ended"),
        }
    }
}

/// An exit code as Windows tools document it: negative ones (winget's
/// `0x8A15...` errors, HRESULTs) in hexadecimal.
fn exit_text(code: i32) -> String {
    if code < 0 {
        format!("0x{:08X}", code as u32)
    } else {
        code.to_string()
    }
}

fn clip(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_MESSAGE_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn busy(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "setup.busy",
        ErrorCategory::User,
        "An install is already running",
        correlation_id,
    )
    .with_remediation("Wait for it to finish, or cancel it first.")
}

fn stopping(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "setup.stopping",
        ErrorCategory::User,
        "Cortex is shutting down",
        correlation_id,
    )
}

fn unknown_runtime(runtime_id: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "setup.unknown_runtime",
        ErrorCategory::User,
        format!("Runtime \"{runtime_id}\" is not registered or cannot be installed by Cortex"),
        correlation_id,
    )
    .with_remediation("Choose one of the runtimes the Runtimes screen lists.")
}

impl CortexApi {
    /// The state of every runtime's CLI and of the install job, and whether
    /// to offer the first-run setup. Starts, in the background, a check of
    /// each runtime never checked; a later call shows its result.
    pub fn runtime_setup(&self) -> Result<RuntimeSetupView, CortexError> {
        self.run_use_case("runtime_setup", Access::Read, |correlation_id| {
            // The record only decides whether to offer the first run: when it
            // cannot be read, the setup is not offered on its own, and the
            // screen still works.
            let finished = match self.setup_record.finished_at(correlation_id) {
                Ok(finished) => finished.is_some(),
                Err(error) => {
                    self.log.log(
                        LogRecord::new(
                            LogLevel::Warn,
                            MODULE,
                            "setup.record_unreadable",
                            correlation_id,
                        )
                        .field("code", error.code()),
                    );
                    true
                }
            };
            let first_run = !finished && self.agents.list(correlation_id)?.is_empty();
            self.runtime_setup.check(false);
            Ok(self.runtime_setup.view(first_run))
        })
    }

    /// Checks every runtime again, in the background (except one an install
    /// is working on), and the runtimes' health with it; returns at once.
    pub fn check_runtime_setup(&self) -> Result<(), CortexError> {
        self.run_use_case("check_runtime_setup", Access::Write, |_| {
            self.runtime_setup.check(true);
            self.refresh_runtime_health();
            Ok(())
        })
    }

    /// Starts installing the CLIs of `runtime_ids`, in order, in the
    /// background; returns once the job is started. Only the desktop asks:
    /// no MCP tool installs software. A CLI that is already there is kept.
    /// Refused with `setup.busy` while a job runs and with
    /// `setup.unknown_runtime` for a runtime that is not registered or
    /// declares no setup.
    pub fn install_runtimes(&self, runtime_ids: &[String]) -> Result<(), CortexError> {
        self.run_use_case("install_runtimes", Access::Write, |correlation_id| {
            let mut selected: Vec<Arc<dyn AgentRuntime>> = Vec::new();
            for runtime_id in runtime_ids {
                let runtime = RuntimeId::try_from(runtime_id.clone())
                    .ok()
                    .and_then(|id| self.runtimes.runtime(&id))
                    .filter(|runtime| runtime.setup().is_some())
                    .ok_or_else(|| unknown_runtime(runtime_id, correlation_id))?;
                if !selected
                    .iter()
                    .any(|chosen| chosen.runtime_id() == runtime.runtime_id())
                {
                    selected.push(runtime);
                }
            }
            if selected.is_empty() {
                return Err(CortexError::new(
                    "setup.nothing_selected",
                    ErrorCategory::User,
                    "No runtime was selected",
                    correlation_id,
                )
                .with_remediation("Select at least one runtime to install."));
            }
            let health = Arc::clone(&self.runtime_health);
            let runtimes = selected.clone();
            // Agents see the new CLIs once the job is over.
            self.runtime_setup
                .install(selected, correlation_id, move || {
                    for runtime in &runtimes {
                        health.refresh(runtime, true);
                    }
                })
        })
    }

    /// Cancels the running install job: the installer's process tree ends
    /// and the runtimes not reached yet are skipped. Does nothing when no job
    /// runs.
    pub fn cancel_runtime_install(&self) -> Result<(), CortexError> {
        self.run_use_case("cancel_runtime_install", Access::Read, |_| {
            self.runtime_setup.cancel();
            Ok(())
        })
    }

    /// Records that the user went through the first-run setup (installed,
    /// skipped or closed it), so it is no longer offered on its own.
    pub fn finish_runtime_setup(&self) -> Result<(), CortexError> {
        self.run_use_case("finish_runtime_setup", Access::Write, |correlation_id| {
            self.setup_record.finish(self.clock.now(), correlation_id)
        })
    }
}

#[cfg(test)]
mod tests;
