//! Browser sessions (WIT-59, ADR 0058): the Obscura browser for the
//! orchestrator, through the Cortex MCP server, and the Browser page.
//!
//! Only an Agent opens a session (it owns the process, under its Session) and
//! only the orchestrator may (`use_browser`); an Agent acts on its own
//! sessions only. Addresses are `http(s)` only, at most [`MAX_SESSIONS`] are
//! open, and Obscura's tools are limited to navigation ([`BROWSER_ACTIONS`]).
//! The install downloads the pinned archive as the install job of runtime
//! setup, and every session ends when the Core starts to drain.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cortex_domain::browser::{
    BROWSER_ACTIONS, BrowserInstall, BrowserPort, BrowserSession, MAX_SESSIONS, valid_url,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::permission::Action;
use cortex_domain::process::ProcessOwner;
use serde::Serialize;
use serde_json::{Value, json};

use crate::context::{CallContext, Caller};
use crate::{Access, CortexApi};

/// Minutes an idle session stays open (the adapter's reaper closes it).
pub const IDLE_MINUTES: u64 = 10;

/// The last install of Obscura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserInstallTask {
    /// `downloading`, `installed`, `failed` or `cancelled`.
    pub state: &'static str,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub message: Option<String>,
}

/// Everything the Browser page shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BrowserView {
    pub install: BrowserInstall,
    pub task: Option<BrowserInstallTask>,
    pub sessions: Vec<BrowserSession>,
    pub max_sessions: usize,
    pub idle_minutes: u64,
    /// An install job runs (this one or another).
    pub installing: bool,
}

pub(crate) struct Browsers {
    pub(crate) port: Arc<dyn BrowserPort>,
    task: Arc<Mutex<Option<BrowserInstallTask>>>,
}

impl Browsers {
    pub(crate) fn new(port: Arc<dyn BrowserPort>) -> Self {
        Self {
            port,
            task: Arc::default(),
        }
    }
}

impl CortexApi {
    /// Whether Obscura is installed, the last install and the open sessions.
    pub fn browser_view(&self) -> Result<BrowserView, CortexError> {
        self.run_use_case("browser_view", Access::Read, |_| {
            Ok(BrowserView {
                install: self.browsers.port.installation(),
                task: lock(&self.browsers.task).clone(),
                sessions: self.browsers.port.sessions(),
                max_sessions: MAX_SESSIONS,
                idle_minutes: IDLE_MINUTES,
                installing: self.runtime_setup.view(false).installing,
            })
        })
    }

    /// Downloads and installs Obscura in the background (desktop only);
    /// returns once the job started. Refused with `setup.busy` while an
    /// install runs.
    pub fn install_browser(&self) -> Result<(), CortexError> {
        self.run_use_case("install_browser", Access::Write, |correlation_id| {
            let port = Arc::clone(&self.browsers.port);
            let task = Arc::clone(&self.browsers.task);
            let previous = lock(&task).replace(BrowserInstallTask {
                state: "downloading",
                done_bytes: 0,
                total_bytes: 0,
                message: None,
            });
            let job_correlation_id = correlation_id.clone();
            let job_task = Arc::clone(&task);
            let started = self.runtime_setup.run_job(correlation_id, move |_, cancel| {
                let progress = |done: u64, total: u64| {
                    if let Some(task) = lock(&job_task).as_mut() {
                        task.done_bytes = done;
                        task.total_bytes = total;
                    }
                };
                let outcome = port.install(&progress, cancel, &job_correlation_id);
                let mut task = lock(&job_task);
                if let Some(task) = task.as_mut() {
                    (task.state, task.message) = match outcome {
                        Ok(()) => ("installed", None),
                        Err(error) if error.code() == "browser.install_cancelled" => {
                            ("cancelled", Some("Cancelled.".to_owned()))
                        }
                        Err(error) => ("failed", Some(error.message().to_owned())),
                    };
                }
            });
            if started.is_err() {
                *lock(&task) = previous;
            }
            started
        })
    }

    /// Ends a session from the Browser page.
    pub fn close_browser_session(&self, session_id: &str) -> Result<(), CortexError> {
        self.run_use_case("close_browser_session", Access::Read, |correlation_id| {
            self.browsers.port.close(session_id, correlation_id);
            Ok(())
        })
    }

    /// Opens a session for the calling Agent and, with `url`, navigates
    /// there; the session and what the page answered.
    pub fn browser_open_as(
        &self,
        context: &CallContext,
        url: Option<&str>,
    ) -> Result<(BrowserSession, Option<String>), CortexError> {
        self.run_use_case_as(context, Action::UseBrowser, |correlation_id| {
            let Caller::Agent { agent_id, session_id } = context.caller() else {
                return Err(CortexError::new(
                    "browser.agent_only",
                    ErrorCategory::User,
                    "Only an agent opens a browser session: it owns the session's process",
                    correlation_id,
                ));
            };
            if let Some(url) = url {
                check_url(url, correlation_id)?;
            }
            if self.browsers.port.sessions().len() >= MAX_SESSIONS {
                return Err(CortexError::new(
                    "browser.too_many_sessions",
                    ErrorCategory::User,
                    format!("{MAX_SESSIONS} browser sessions are open already"),
                    correlation_id,
                )
                .with_remediation("Close one with browser_close first."));
            }
            let owner = ProcessOwner {
                session_id: session_id.clone(),
                agent_id: agent_id.clone(),
            };
            let session = self.browsers.port.open(owner, correlation_id)?;
            let page = match url {
                Some(url) => {
                    let navigated = self.browsers.port.call(
                        &session.session_id,
                        "navigate",
                        json!({ "url": url }),
                        correlation_id,
                    );
                    match navigated {
                        Ok(page) => Some(page),
                        Err(error) => {
                            self.browsers.port.close(&session.session_id, correlation_id);
                            return Err(error);
                        }
                    }
                }
                None => None,
            };
            let session = self
                .browsers
                .port
                .sessions()
                .into_iter()
                .find(|open| open.session_id == session.session_id)
                .unwrap_or(session);
            Ok((session, page))
        })
    }

    /// One navigation action in a session of the calling Agent.
    pub fn browser_action_as(
        &self,
        context: &CallContext,
        session_id: &str,
        action: &str,
        arguments: Value,
    ) -> Result<String, CortexError> {
        self.run_use_case_as(context, Action::UseBrowser, |correlation_id| {
            if !BROWSER_ACTIONS.contains(&action) {
                return Err(CortexError::new(
                    "browser.unknown_action",
                    ErrorCategory::User,
                    format!("\"{action}\" is not a browser action; use one of {}", BROWSER_ACTIONS.join(", ")),
                    correlation_id,
                ));
            }
            if !arguments.is_object() {
                return Err(CortexError::new(
                    "browser.invalid_arguments",
                    ErrorCategory::User,
                    "The arguments of a browser action are an object",
                    correlation_id,
                ));
            }
            if action == "navigate" {
                check_url(arguments["url"].as_str().unwrap_or_default(), correlation_id)?;
            }
            self.own_session(context, session_id, correlation_id)?;
            self.browsers.port.call(session_id, action, arguments, correlation_id)
        })
    }

    /// Ends a session of the calling Agent.
    pub fn browser_close_as(&self, context: &CallContext, session_id: &str) -> Result<(), CortexError> {
        self.run_use_case_as(context, Action::UseBrowser, |correlation_id| {
            self.own_session(context, session_id, correlation_id)?;
            self.browsers.port.close(session_id, correlation_id);
            Ok(())
        })
    }

    /// The calling Agent's open sessions.
    pub fn browser_sessions_as(&self, context: &CallContext) -> Result<Vec<BrowserSession>, CortexError> {
        self.run_use_case_as(context, Action::UseBrowser, |_| {
            Ok(self
                .browsers
                .port
                .sessions()
                .into_iter()
                .filter(|session| owns(context, session))
                .collect())
        })
    }

    /// One page as Markdown, without a session.
    pub fn browser_fetch_as(&self, context: &CallContext, url: &str) -> Result<String, CortexError> {
        self.run_use_case_as(context, Action::UseBrowser, |correlation_id| {
            check_url(url, correlation_id)?;
            self.browsers.port.fetch(url, correlation_id)
        })
    }

    fn own_session(
        &self,
        context: &CallContext,
        session_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let owned = self
            .browsers
            .port
            .sessions()
            .iter()
            .any(|session| session.session_id == session_id && owns(context, session));
        if owned {
            Ok(())
        } else {
            // Another Agent's session is not named to the caller.
            Err(CortexError::new(
                "browser.unknown_session",
                ErrorCategory::User,
                format!("No browser session \"{session_id}\" of yours is open"),
                correlation_id,
            )
            .with_remediation("Open one with browser_open; an idle session closes after 10 minutes."))
        }
    }
}

/// Whether the caller may act on `session`: the Agent that opened it, or the
/// user.
fn owns(context: &CallContext, session: &BrowserSession) -> bool {
    match context.caller() {
        Caller::Agent { agent_id, .. } => *agent_id == session.owner.agent_id,
        Caller::User | Caller::Client { .. } => true,
        Caller::Hook { .. } => false,
    }
}

fn check_url(url: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
    if valid_url(url) {
        Ok(())
    } else {
        Err(CortexError::new(
            "browser.invalid_url",
            ErrorCategory::User,
            "A browser address is an http or https URL with a host, without spaces, of at most 2048 characters",
            correlation_id,
        ))
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
