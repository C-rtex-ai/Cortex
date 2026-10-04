//! Use cases that run an Agent on its runtime (TODO S4): start, stop, input
//! and output, and the end of every session when the Core shuts down. They
//! coordinate the Agent state (`AgentManager`), the Session state
//! (`SessionRegistry`) and the runtime adapter, and never hold a lock of
//! either while calling the adapter: each step is a short transition, the
//! I/O happens between them, and the result re-enters the Core as another
//! transition (ADR 0002 §7).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::agent::{Agent, AgentFailure};
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::output::OutputSlice;
use cortex_domain::ports::{LogLevel, LogPort, LogRecord};
use cortex_domain::process::ProcessExit;
use cortex_domain::runtime::{RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeStartRequest};
use cortex_domain::session::{CloseTicket, SessionRegistry};

use crate::agent::{project_not_found, runtime_not_registered};
use crate::{Access, CortexApi};

const MODULE: &str = "application.runtime";
/// How long a runtime may take to prove that it accepts input.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the shutdown waits for the sessions to end once their processes
/// were asked to.
const SESSIONS_END_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_INPUT_CHARS: usize = 100_000;

impl CortexApi {
    /// Starts the Agent on its runtime: `STARTING`, a Session opened and its
    /// process launched, then `READY` once the runtime proves it accepts
    /// input. A failure at any step ends what was created and leaves the
    /// Agent `FAILED` with the cause. Refused with `agent.state_conflict`
    /// unless the Agent is `CREATED`, `STOPPED`, `FAILED` or `CRASHED`, and
    /// also when a stop interrupts the start.
    pub fn start_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.run_use_case("start_agent", Access::Write, |correlation_id| {
            self.start_session(agent_id, correlation_id)
        })
    }

    /// Stops the Agent: `STOPPING`, its runtime asked to end and its process
    /// tree ended after the grace period, then `STOPPED`. Refused with
    /// `agent.state_conflict` unless the Agent is `STARTING` or `READY`.
    pub fn stop_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.run_use_case("stop_agent", Access::Write, |correlation_id| {
            self.agents.request_transition(
                agent_id,
                AgentState::Stopping,
                "stop requested",
                correlation_id,
            )?;
            self.close_session(agent_id, correlation_id)
        })
    }

    /// Delivers one input to a `READY` Agent's runtime.
    pub fn send_to_agent(&self, agent_id: &AgentId, input: &str) -> Result<(), CortexError> {
        self.run_use_case("send_to_agent", Access::Write, |correlation_id| {
            if input.trim().is_empty() || input.chars().count() > MAX_INPUT_CHARS {
                return Err(CortexError::new(
                    "validation.invalid_input",
                    ErrorCategory::User,
                    format!("The input must have 1 to {MAX_INPUT_CHARS} characters"),
                    correlation_id,
                )
                .with_remediation("Write a non-empty message within the limit."));
            }
            let agent = self.agents.get(agent_id, correlation_id)?;
            let runtime = (agent.state() == AgentState::Ready)
                .then(|| self.sessions.active_runtime(agent_id))
                .flatten()
                .ok_or_else(|| {
                    CortexError::new(
                        "agent.state_conflict",
                        ErrorCategory::User,
                        format!(
                            "Agent \"{}\" ({}) is {} and cannot receive input",
                            agent.display_name(),
                            agent.agent_id(),
                            agent.state().as_str()
                        ),
                        correlation_id,
                    )
                    .with_remediation("Start the agent and wait until it is READY.")
                })?;
            runtime.send(input, correlation_id)
        })
    }

    /// The Agent's output after the cursor `after` (all of it for `None`),
    /// bounded, from its current and earlier sessions (`agent.output`, Plan
    /// §18.7). It is never persisted.
    pub fn agent_output(
        &self,
        agent_id: &AgentId,
        after: Option<u64>,
    ) -> Result<OutputSlice, CortexError> {
        self.run_use_case("agent_output", Access::Read, |correlation_id| {
            self.agents.get(agent_id, correlation_id)?;
            Ok(self.sessions.output(agent_id, after))
        })
    }

    /// Shutdown step between `DRAINING` and `STOPPED` (Plan §6.6): no session
    /// opens any more and every session ends, whatever its Agent's state, so
    /// no runtime process outlives the Core. It returns once no session is
    /// left, or after `SESSIONS_END_TIMEOUT`, which is logged. Only the
    /// composition root calls it.
    pub fn stop_running_agents(&self, correlation_id: &CorrelationId) {
        let mut stopping = Vec::new();
        for agent_id in self.sessions.stop_accepting() {
            match self.agents.request_transition(
                &agent_id,
                AgentState::Stopping,
                "Cortex shutdown",
                correlation_id,
            ) {
                Ok(_) => {}
                // Already being stopped, or its start has not reached STARTING
                // yet: the session ends all the same.
                Err(error) if error.code() == "agent.state_conflict" => {}
                Err(error) => {
                    self.log_runtime_problem("runtime.shutdown_stop_failed", &agent_id, &error);
                }
            }
            let (_, stop_failure) = self.end_session(&agent_id, correlation_id);
            stopping.push((agent_id, stop_failure));
        }
        if !self.sessions.wait_until_empty(SESSIONS_END_TIMEOUT) {
            self.log.log(
                LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "runtime.shutdown_incomplete",
                    correlation_id,
                )
                .field(
                    "reason",
                    format!(
                        "sessions still open after {} s",
                        SESSIONS_END_TIMEOUT.as_secs()
                    ),
                ),
            );
        }
        for (agent_id, stop_failure) in stopping {
            if let Err(error) = self.finish_stop(&agent_id, stop_failure, correlation_id) {
                self.log_runtime_problem("runtime.shutdown_stop_failed", &agent_id, &error);
            }
        }
    }

    fn start_session(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let agent = self.agents.get(agent_id, correlation_id)?;
        let runtime = self
            .runtimes
            .runtime(agent.runtime_id())
            .ok_or_else(|| runtime_not_registered(agent.runtime_id(), correlation_id))?;
        let project = self
            .projects
            .get(agent.project_id(), correlation_id)?
            .ok_or_else(|| project_not_found(agent.project_id(), correlation_id))?;
        if !self
            .filesystem
            .is_directory(project.root_path(), correlation_id)?
        {
            return Err(root_gone(project.root_path(), correlation_id));
        }
        let session_id = self
            .sessions
            .open(agent_id, agent.runtime_id(), correlation_id)?;
        if let Err(error) = self.agents.request_transition(
            agent_id,
            AgentState::Starting,
            "start requested",
            correlation_id,
        ) {
            self.sessions.discard(agent_id, &session_id);
            return Err(error);
        }
        let events = Arc::new(SessionEvents {
            agent_id: agent_id.clone(),
            session_id: session_id.clone(),
            correlation_id: correlation_id.clone(),
            sessions: Arc::clone(&self.sessions),
            agents: Arc::clone(&self.agents),
            log: Arc::clone(&self.log),
        });
        let mut started: Option<Arc<dyn RuntimeSession>> = None;
        let opened = (|| {
            let session: Arc<dyn RuntimeSession> = runtime
                .start(
                    RuntimeStartRequest {
                        session_id: session_id.clone(),
                        agent_id: agent_id.clone(),
                        working_dir: project.root_path().to_path_buf(),
                        config: agent.config().clone(),
                    },
                    events,
                    correlation_id,
                )?
                .into();
            started = Some(Arc::clone(&session));
            self.sessions
                .attach(agent_id, &session_id, Arc::clone(&session), correlation_id)?;
            session.wait_ready(READY_TIMEOUT, correlation_id)?;
            self.sessions
                .activate(agent_id, &session_id, correlation_id)
        })();
        match opened {
            Ok(()) => match self.agents.transition_from(
                agent_id,
                AgentState::Starting,
                AgentState::Ready,
                "runtime ready",
                None,
                correlation_id,
            ) {
                Ok(Some(agent)) => Ok(agent),
                // Right after the session opened, its process ended (the
                // Agent is CRASHED) or a stop took the session over.
                Ok(None) => Err(
                    if self.agents.get(agent_id, correlation_id)?.state() == AgentState::Crashed {
                        exited_while_starting(agent_id, correlation_id)
                    } else {
                        stopped_while_starting(agent_id, correlation_id)
                    },
                ),
                Err(error) => {
                    // READY could not be stored: the session must not outlive
                    // the start, and the Agent can still be stopped.
                    if let (_, Some(stop_error)) = self.end_session(agent_id, correlation_id) {
                        self.log_runtime_problem(
                            "runtime.start_cleanup_failed",
                            agent_id,
                            &stop_error,
                        );
                    }
                    Err(error)
                }
            },
            Err(error) => {
                // What the start created is gone before the Agent leaves
                // STARTING (TODO 4.4).
                if let Some(session) = started
                    && let Err(stop_error) = session.stop(correlation_id)
                {
                    self.log_runtime_problem("runtime.start_cleanup_failed", agent_id, &stop_error);
                }
                self.sessions.finish(agent_id, &session_id, correlation_id);
                let failed = self.agents.transition_from(
                    agent_id,
                    AgentState::Starting,
                    AgentState::Failed,
                    "start failed",
                    Some(AgentFailure::from_error(&error)),
                    correlation_id,
                )?;
                Err(match failed {
                    Some(_) => error,
                    None => stopped_while_starting(agent_id, correlation_id),
                })
            }
        }
    }

    /// Ends the session of an Agent the caller moved to `STOPPING`, then
    /// moves it to `STOPPED`; `CRASHED` if its process could not be ended.
    fn close_session(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let (finishing, stop_failure) = self.end_session(agent_id, correlation_id);
        if let Some(session_id) = finishing {
            self.sessions.wait_until_finished(agent_id, &session_id);
        }
        self.finish_stop(agent_id, stop_failure, correlation_id)
    }

    /// Ends what a stop owns of the Agent's session: the process and the
    /// session itself when it is `ACTIVE`, or the process of a start still
    /// opening it (that start then ends the session). Never waits for another
    /// owner; returns the session such an owner is finishing, and why a
    /// process could not be ended.
    fn end_session(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> (Option<SessionId>, Option<CortexError>) {
        match self.sessions.begin_close(agent_id) {
            CloseTicket::NoSession => (None, None),
            CloseTicket::Owned {
                session_id,
                runtime,
            } => {
                let stopped = runtime.stop(correlation_id);
                self.sessions.finish(agent_id, &session_id, correlation_id);
                (None, stopped.err())
            }
            CloseTicket::Await {
                session_id,
                runtime,
            } => {
                // Cutting a start short; the start reports its own outcome.
                if let Some(runtime) = runtime
                    && let Err(error) = runtime.stop(correlation_id)
                {
                    self.log_runtime_problem("runtime.stop_failed", agent_id, &error);
                }
                (Some(session_id), None)
            }
        }
    }

    /// `STOPPING → STOPPED` once the session is gone, or `CRASHED` when its
    /// process could not be ended.
    fn finish_stop(
        &self,
        agent_id: &AgentId,
        stop_failure: Option<CortexError>,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let (to, reason, failure) = match &stop_failure {
            None => (AgentState::Stopped, "stopped", None),
            Some(error) => (
                AgentState::Crashed,
                "process could not be ended",
                Some(AgentFailure::from_error(error)),
            ),
        };
        let moved = self.agents.transition_from(
            agent_id,
            AgentState::Stopping,
            to,
            reason,
            failure,
            correlation_id,
        )?;
        match (stop_failure, moved) {
            (Some(error), _) => Err(error),
            (None, Some(agent)) => Ok(agent),
            (None, None) => self.agents.get(agent_id, correlation_id),
        }
    }

    fn log_runtime_problem(&self, event: &'static str, agent_id: &AgentId, error: &CortexError) {
        log_problem(self.log.as_ref(), event, agent_id, error);
    }
}

/// Receives one session's events and brings them into the Core: output to
/// the Agent's buffer, and an unrequested exit to `LOST`/`CRASHED`. Fenced by
/// the session id, so a late event of an old session changes nothing.
struct SessionEvents {
    agent_id: AgentId,
    session_id: SessionId,
    /// The start's, which caused the session.
    correlation_id: CorrelationId,
    sessions: Arc<SessionRegistry>,
    agents: Arc<AgentManager>,
    log: Arc<dyn LogPort>,
}

impl RuntimeEventSink for SessionEvents {
    fn on_event(&self, event: RuntimeEvent) {
        match event {
            RuntimeEvent::Output { stream, text } => {
                self.sessions
                    .record_output(&self.agent_id, &self.session_id, stream, &text);
            }
            RuntimeEvent::Exited(exit) => self.on_exit(exit),
        }
    }
}

impl SessionEvents {
    /// An exit while the session opens or closes belongs to that start or
    /// stop. Of an `ACTIVE` session it is a crash: the Agent has no
    /// `COMPLETED`, and stays `STOPPING` if a stop got there first.
    fn on_exit(&self, exit: ProcessExit) {
        let code = exit
            .exit_code
            .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        let reason = format!(
            "runtime process ended ({}, exit code {code})",
            exit.state.as_str()
        );
        if !self.sessions.mark_lost(
            &self.agent_id,
            &self.session_id,
            &reason,
            &self.correlation_id,
        ) {
            return;
        }
        let cause = CortexError::new(
            "runtime.exited_unexpectedly",
            ErrorCategory::Integration,
            format!("The runtime process ended without being asked to (exit code {code})"),
            &self.correlation_id,
        )
        .with_remediation("Look at the agent's output for the reason, then start it again.");
        let failure = AgentFailure::from_error(&cause);
        // STARTING first: the start may not have stored READY yet, and
        // checking READY first could miss the crash if it does so in between.
        // Nothing moves the Agent back to STARTING while this session exists.
        let crashed = self
            .agents
            .transition_from(
                &self.agent_id,
                AgentState::Starting,
                AgentState::Crashed,
                &reason,
                Some(failure.clone()),
                &self.correlation_id,
            )
            .and_then(|crashed| match crashed {
                Some(agent) => Ok(Some(agent)),
                None => self.agents.transition_from(
                    &self.agent_id,
                    AgentState::Ready,
                    AgentState::Crashed,
                    &reason,
                    Some(failure),
                    &self.correlation_id,
                ),
            });
        if let Err(error) = crashed {
            log_problem(
                self.log.as_ref(),
                "runtime.crash_not_recorded",
                &self.agent_id,
                &error,
            );
        }
        self.sessions
            .finish(&self.agent_id, &self.session_id, &self.correlation_id);
    }
}

/// A runtime problem no caller receives (shutdown, cleanup, a crash noticed
/// on a Process Manager thread): the log is where an operator finds it.
fn log_problem(log: &dyn LogPort, event: &'static str, agent_id: &AgentId, error: &CortexError) {
    log.log(
        LogRecord::new(LogLevel::Error, MODULE, event, error.correlation_id())
            .field("agent_id", agent_id.as_str())
            .field("code", error.code())
            .field("message", error.message()),
    );
}

fn exited_while_starting(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.exited_unexpectedly",
        ErrorCategory::Integration,
        format!("The runtime of agent {agent_id} ended right after it became ready"),
        correlation_id,
    )
    .with_remediation("Look at the agent's output for the reason, then start it again.")
}

fn stopped_while_starting(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!("Agent {agent_id} was stopped while it was starting"),
        correlation_id,
    )
    .with_remediation("Start the agent again.")
}

fn root_gone(root_path: &Path, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "project.invalid_root",
        ErrorCategory::User,
        format!(
            "Project root \"{}\" is no longer an existing directory",
            root_path.display()
        ),
        correlation_id,
    )
    .with_remediation("Restore the folder, or create a project at its new location.")
}

#[cfg(test)]
mod tests;
