//! Ponytail as default infrastructure (WIT-59, ADR 0058): the Ponytail page's
//! state and the install of Ponytail for the runtimes the user selects.
//!
//! The state is what the files of each runtime say now (`PonytailPort`),
//! beside whether that runtime's CLI is on this machine (the runtime setup's
//! last check). An install runs the runtime's own plugin commands, one after
//! another, as the install job of runtime setup: one job at a time, cancelled
//! with the CLI installs, and by the Core when it shuts down. Only the
//! desktop asks; no MCP tool installs software. The commands' output is shown
//! as progress and never logged.

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, RuntimeId};
use cortex_domain::ponytail::{
    Integration, Ledger, PONYTAIL_VERSION, PonytailPort,
};
use cortex_domain::ports::{LogLevel, LogPort, LogRecord};
use cortex_domain::setup::{CommandPort, CommandSpec};
use serde::Serialize;

use crate::setup::SetupStatus;
use crate::{Access, CortexApi};

const MODULE: &str = "application.ponytail";
const MAX_PROGRESS_CHARS: usize = 300;

/// Where Ponytail stands, over the runtimes whose CLI is on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PonytailState {
    /// Installed, enabled and running its hooks for every one of them.
    Working,
    /// Installed for some, or its hooks wait for a person to trust them.
    Incomplete,
    NotInstalled,
    /// A runtime's files could not be read, or the last install failed.
    IntegrationError,
}

/// The last install for one runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PonytailTask {
    /// `queued`, `installing`, `installed`, `failed` or `cancelled`.
    pub state: &'static str,
    pub message: Option<String>,
}

/// Ponytail for one runtime, as the page shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PonytailRuntime {
    #[serde(flatten)]
    pub integration: Integration,
    pub display_name: String,
    /// The runtime's CLI was found by the last check.
    pub present: bool,
    pub outdated: bool,
    pub task: Option<PonytailTask>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PonytailView {
    pub state: PonytailState,
    /// The version Cortex installs.
    pub version: &'static str,
    pub runtimes: Vec<PonytailRuntime>,
    pub active_mode: Option<String>,
    pub default_mode: String,
    pub ledger: Ledger,
    /// An install job runs (this one or a CLI's).
    pub installing: bool,
}

/// The state Ponytail's page and installs share.
pub(crate) struct Ponytails {
    port: Arc<dyn PonytailPort>,
    tasks: Arc<Mutex<HashMap<String, PonytailTask>>>,
}

impl Ponytails {
    pub(crate) fn new(port: Arc<dyn PonytailPort>) -> Self {
        Self {
            port,
            tasks: Arc::default(),
        }
    }
}

/// The page's verdict: an error first, then nothing installed, then
/// everything working.
pub fn overall(runtimes: &[PonytailRuntime]) -> PonytailState {
    let present: Vec<&PonytailRuntime> = runtimes.iter().filter(|runtime| runtime.present).collect();
    if present.iter().any(|runtime| {
        runtime.integration.problem.is_some()
            || runtime.task.as_ref().is_some_and(|task| task.state == "failed")
    }) {
        PonytailState::IntegrationError
    } else if !present.iter().any(|runtime| runtime.integration.installed) {
        PonytailState::NotInstalled
    } else if present.iter().all(|runtime| runtime.integration.working()) {
        PonytailState::Working
    } else {
        PonytailState::Incomplete
    }
}

impl CortexApi {
    /// Ponytail on this machine: per runtime, its ledger and its mode. Reads
    /// files only, so the page asks it every few seconds.
    pub fn ponytail_status(&self) -> Result<PonytailView, CortexError> {
        self.run_use_case("ponytail_status", Access::Read, |_| {
            // A runtime never checked is checked now, in the background.
            self.runtime_setup.check(false);
            let setup = self.runtime_setup.view(false);
            let report = self.ponytails.port.report();
            let tasks = lock(&self.ponytails.tasks).clone();
            let runtimes: Vec<PonytailRuntime> = report
                .integrations
                .into_iter()
                .map(|integration| {
                    let item = setup
                        .runtimes
                        .iter()
                        .find(|item| item.runtime_id == integration.runtime_id);
                    PonytailRuntime {
                        display_name: item.map_or_else(
                            || integration.runtime_id.to_owned(),
                            |item| item.display_name.clone(),
                        ),
                        present: item.is_some_and(|item| {
                            !matches!(item.status, SetupStatus::NotInstalled | SetupStatus::Checking)
                        }),
                        outdated: integration.outdated(),
                        task: tasks.get(integration.runtime_id).cloned(),
                        integration,
                    }
                })
                .collect();
            Ok(PonytailView {
                state: overall(&runtimes),
                version: PONYTAIL_VERSION,
                runtimes,
                active_mode: report.active_mode,
                default_mode: report.default_mode,
                ledger: report.ledger,
                installing: setup.installing,
            })
        })
    }

    /// Installs (or updates) Ponytail for `runtime_ids`, in order, in the
    /// background with each runtime's own CLI; returns once the job started.
    /// Refused with `setup.busy` while an install runs, and with
    /// `ponytail.not_installable` for a runtime Cortex cannot install it for
    /// (Cursor's hooks, a CLI that is not found, nothing to update).
    pub fn install_ponytail(&self, runtime_ids: &[String]) -> Result<(), CortexError> {
        self.run_use_case("install_ponytail", Access::Write, |correlation_id| {
            let mut steps: Vec<(String, Vec<CommandSpec>)> = Vec::new();
            for runtime_id in runtime_ids {
                if steps.iter().any(|(chosen, _)| chosen == runtime_id) {
                    continue;
                }
                let runtime = RuntimeId::try_from(runtime_id.clone())
                    .ok()
                    .and_then(|id| self.runtimes.runtime(&id))
                    .ok_or_else(|| not_installable(runtime_id, "it is not a registered runtime", correlation_id))?;
                let executable = runtime
                    .health(correlation_id)
                    .ok()
                    .and_then(|report| report.executable)
                    .ok_or_else(|| not_installable(runtime_id, "its CLI was not found", correlation_id))?;
                let commands = self.ponytails.port.install_commands(runtime_id, &executable);
                if commands.is_empty() {
                    return Err(not_installable(
                        runtime_id,
                        "Cortex cannot install it there, or it is installed already",
                        correlation_id,
                    ));
                }
                steps.push((runtime_id.clone(), commands));
            }
            if steps.is_empty() {
                return Err(CortexError::new(
                    "ponytail.nothing_selected",
                    ErrorCategory::User,
                    "No runtime was selected",
                    correlation_id,
                ));
            }
            let tasks = Arc::clone(&self.ponytails.tasks);
            let queued: Vec<String> = steps.iter().map(|(runtime_id, _)| runtime_id.clone()).collect();
            // Before the job starts, so its first progress is never overwritten.
            let before: Vec<Option<PonytailTask>> = queued
                .iter()
                .map(|runtime_id| {
                    lock(&tasks).insert(runtime_id.clone(), PonytailTask { state: "queued", message: None })
                })
                .collect();
            let log = Arc::clone(&self.log);
            let job_correlation_id = correlation_id.clone();
            let started = self.runtime_setup.run_job(correlation_id, move |commands, cancel| {
                for (runtime_id, specs) in steps {
                    let outcome = install_one(commands, &specs, cancel, &job_correlation_id, &|line| {
                        set(&tasks, &runtime_id, "installing", Some(clip(line)));
                    });
                    let (state, message) = match &outcome {
                        Ok(()) => ("installed", None),
                        Err(None) => ("cancelled", Some("Cancelled.".to_owned())),
                        Err(Some(why)) => ("failed", Some(why.clone())),
                    };
                    set(&tasks, &runtime_id, state, message);
                    log_install(log.as_ref(), &runtime_id, state, &job_correlation_id);
                }
            });
            if started.is_err() {
                // Refused (another install runs): the tasks are what they were.
                let mut tasks = lock(&self.ponytails.tasks);
                for (runtime_id, task) in queued.into_iter().zip(before) {
                    match task {
                        Some(task) => tasks.insert(runtime_id, task),
                        None => tasks.remove(&runtime_id),
                    };
                }
            }
            started
        })
    }
}

/// Runs the commands of one runtime in order and stops at the first that
/// fails. `Err(None)`: cancelled.
fn install_one(
    commands: &dyn CommandPort,
    specs: &[CommandSpec],
    cancel: &AtomicBool,
    correlation_id: &CorrelationId,
    progress: &dyn Fn(&str),
) -> Result<(), Option<String>> {
    for spec in specs {
        if cancel.load(std::sync::atomic::Ordering::SeqCst) {
            return Err(None);
        }
        let shown = format!(
            "{} {}",
            spec.executable
                .file_name()
                .map(|name| name.to_string_lossy())
                .unwrap_or_default(),
            spec.args.join(" ")
        );
        progress(&shown);
        let outcome = commands
            .run(spec, &mut |line| progress(line), cancel, correlation_id)
            .map_err(|error| Some(format!("`{shown}` could not start: {}", error.message())))?;
        if outcome.cancelled {
            return Err(None);
        }
        if outcome.timed_out {
            return Err(Some(format!("`{shown}` did not finish in time")));
        }
        if !outcome.succeeded() {
            let why = outcome.last_line().map(clip).unwrap_or_default();
            return Err(Some(format!("`{shown}` failed: {why}")));
        }
    }
    Ok(())
}

fn set(tasks: &Mutex<HashMap<String, PonytailTask>>, runtime_id: &str, state: &'static str, message: Option<String>) {
    lock(tasks).insert(runtime_id.to_owned(), PonytailTask { state, message });
}

fn log_install(log: &dyn LogPort, runtime_id: &str, outcome: &str, correlation_id: &CorrelationId) {
    let level = if outcome == "installed" { LogLevel::Info } else { LogLevel::Warn };
    log.log(
        LogRecord::new(level, MODULE, "ponytail.install_finished", correlation_id)
            .field("runtime_id", runtime_id)
            .field("outcome", outcome),
    );
}

fn not_installable(runtime_id: &str, why: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "ponytail.not_installable",
        ErrorCategory::User,
        format!("Cortex cannot install Ponytail for \"{runtime_id}\": {why}"),
        correlation_id,
    )
    .with_remediation("Install it by hand with the command the Ponytail page shows.")
}

fn clip(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_PROGRESS_CHARS) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
