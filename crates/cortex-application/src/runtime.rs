//! Use cases that run an Agent on its runtime (TODO S4, S5): start, stop,
//! restart, input and output, the Processes view, and the end of every session
//! when the Core shuts down. They
//! coordinate the Agent state (`AgentManager`), the Session state
//! (`SessionRegistry`) and the runtime adapter, and never hold a lock of
//! either while calling the adapter: each step is a short transition, the
//! I/O happens between them, and the result re-enters the Core as another
//! transition (ADR 0002 §7).

use std::collections::{HashMap, HashSet};
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, PoisonError, mpsc};
use std::time::{Duration, Instant};

use cortex_domain::agent::{Agent, AgentFailure, AgentRole, InteractionMode};
use cortex_domain::agent_manager::{
    AgentManager, PauseRequest, ResumeRequest, StartRequest, StopRequest,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::feed::{FeedEntry, FeedSender};
use cortex_domain::ids::{AgentId, CorrelationId, RuntimeId, SessionId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::output::OutputSlice;
use cortex_domain::ports::{LogLevel, LogPort, LogRecord, TranscriptStore};
use cortex_domain::process::{ProcessExit, ProcessSnapshot};
use cortex_domain::redaction::Redactor;
use cortex_domain::runtime::{
    RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeStartRequest, TerminalPrompt,
    YOLO_ENV, capability_missing, unsupported_in_terminal_mode,
};
use cortex_domain::session::{CloseTicket, SessionRegistry};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::voice::{VoiceClip, checked_voice};
use cortex_domain::work::AgentWork;

use cortex_domain::permission::Action;
use cortex_domain::process::EnvVar;
use cortex_domain::secret::Secret;

use crate::agent::{ensure_orchestrator_capable, project_not_found, runtime_not_registered};
use crate::approvals::Approvals;
use crate::context::CallContext;
use crate::credentials::{MCP_TOKEN_ENV, MCP_URL_ENV};
use crate::feed::keep;
use crate::terminal::ensure_terminal_capable;
use crate::threads::on_a_thread_or_here;
use crate::usage::UsageMonitor;
use crate::{Access, CortexApi};

const MODULE: &str = "application.runtime";
/// How long a runtime may take to prove that it accepts input.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// The shutdown's global deadline: how long, in all, it waits for the runtime
/// stops and for the sessions to end.
pub(crate) const SESSIONS_END_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_INPUT_CHARS: usize = 100_000;

impl CortexApi {
    /// Starts the Agent on its runtime: `STARTING`, a Session opened (which
    /// takes a process slot) and its process launched, then `READY` once the
    /// runtime proves it accepts input. A failure at any step ends what was
    /// created and leaves the Agent `FAILED` with the cause. Idempotent
    /// (Plan §7.3): an Agent already `STARTING` or `READY` is returned as it
    /// is, without a second Session or process and without waiting. Refused
    /// with `agent.state_conflict` while the Agent is `STOPPING`, and when a
    /// stop interrupts the start; with `resource.limit_reached`, leaving the
    /// Agent as it was, when no process slot is free.
    pub fn start_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.start_agent_as(&CallContext::DESKTOP, agent_id)
    }

    /// `start_agent` for `context`, a control action.
    pub fn start_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::StartAgent, |correlation_id| {
            // An Orchestrator starts the Agents of its own project only, and
            // only once a plan with a waiting Task is stored (WIT-58).
            if context.is_orchestrator() {
                self.ensure_in_scope(context, agent_id, correlation_id)?;
                let agent = self.agents.get(agent_id, correlation_id)?;
                self.ensure_planned(agent.project_id(), correlation_id)?;
            }
            self.start_session(agent_id, "start requested", correlation_id)
        })
    }

    /// Stops the Agent: `STOPPING`, its runtime asked to end and its process
    /// tree ended after the grace period, then `STOPPED`. Idempotent (Plan
    /// §7.3): an Agent that is not running is returned as it is, and so is one
    /// another stop already owns (`STOPPING`), without waiting: that stop
    /// decides how it ends.
    pub fn stop_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.stop_agent_as(&CallContext::DESKTOP, agent_id)
    }

    /// `stop_agent` for `context`, a control action.
    pub fn stop_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::StopAgent, |correlation_id| {
            match self
                .agents
                .request_stop(agent_id, "stop requested", correlation_id)?
            {
                StopRequest::Stopping(_) => self.close_session(agent_id, correlation_id),
                StopRequest::AlreadyStopping(agent) | StopRequest::Inactive(agent) => Ok(agent),
            }
        })
    }

    /// Stops the Agent if it runs and starts it again: the same identity and
    /// config, a new Session and process. One use case under one correlation
    /// id. A stop that fails (`CRASHED`) ends the restart with its error.
    /// Refused with `agent.state_conflict` while another stop owns the Agent
    /// (`STOPPING`). It does not keep its process slot between the two halves:
    /// another start may take it, and the restart then fails with
    /// `resource.limit_reached`, the Agent `STOPPED`.
    pub fn restart_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.run_use_case("restart_agent", Access::Write, |correlation_id| {
            match self
                .agents
                .request_stop(agent_id, "restart requested", correlation_id)?
            {
                StopRequest::Stopping(_) => {
                    self.close_session(agent_id, correlation_id)?;
                }
                StopRequest::AlreadyStopping(agent) => {
                    return Err(restart_refused(&agent, correlation_id));
                }
                StopRequest::Inactive(_) => {}
            }
            self.start_session(agent_id, "restart requested", correlation_id)
        })
    }

    /// The runtime processes Cortex has alive, oldest first (the Processes
    /// view). Memory is not measured.
    pub fn list_processes(&self) -> Result<Vec<ProcessSnapshot>, CortexError> {
        self.run_use_case("list_processes", Access::Read, |_| {
            Ok(self.processes.processes())
        })
    }

    /// Delivers one input to a `READY` Agent's runtime. An Agent in terminal
    /// mode takes none: `runtime.unsupported_in_terminal_mode`, its terminal is
    /// the interface. A `BUSY` Agent takes none either: its Session runs the
    /// turn of a Task (ADR 0011), whose end must not be mistaken for another.
    pub fn send_to_agent(&self, agent_id: &AgentId, input: &str) -> Result<(), CortexError> {
        self.send_to_agent_as(&CallContext::DESKTOP, agent_id, input)
    }

    /// `send_to_agent` for `context`, a write action.
    pub fn send_to_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
        input: &str,
    ) -> Result<(), CortexError> {
        self.send_input_as(context, agent_id, input, None)
    }

    /// `send_to_agent_as` with the clip the input was recorded from, which
    /// only the console feed keeps (WIT-48).
    pub(crate) fn send_input_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
        input: &str,
        voice: Option<VoiceClip>,
    ) -> Result<(), CortexError> {
        self.run_use_case_as(context, Action::SendToAgent, |correlation_id| {
            if input.trim().is_empty() || input.chars().count() > MAX_INPUT_CHARS {
                return Err(CortexError::new(
                    "validation.invalid_input",
                    ErrorCategory::User,
                    format!("The input must have 1 to {MAX_INPUT_CHARS} characters"),
                    correlation_id,
                )
                .with_remediation("Write a non-empty message within the limit."));
            }
            let from = self.feed_sender(context, correlation_id);
            let voice = voice
                .map(|clip| checked_voice(clip, correlation_id))
                .transpose()?;
            self.deliver_input_with(agent_id, input, true, Some(from), voice, correlation_id)
        })
    }

    /// Starts a turn on a `READY` structured Agent with `input`, followed by
    /// the notice of its inbox when `with_inbox_notice` (a turn that only
    /// wakes the Agent for its inbox says that itself). `from` is who sent
    /// the input, for the Agent's console feed; a wake has no one to name.
    pub(crate) fn deliver_input(
        &self,
        agent_id: &AgentId,
        input: &str,
        with_inbox_notice: bool,
        from: Option<FeedSender>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.deliver_input_with(agent_id, input, with_inbox_notice, from, None, correlation_id)
    }

    /// `deliver_input` with the clip the input was recorded from, for the feed.
    fn deliver_input_with(
        &self,
        agent_id: &AgentId,
        input: &str,
        with_inbox_notice: bool,
        from: Option<FeedSender>,
        voice: Option<VoiceClip>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let agent = self.agents.get(agent_id, correlation_id)?;
        if agent.interaction() == InteractionMode::Terminal {
            return Err(unsupported_in_terminal_mode(correlation_id));
        }
        if agent.state() != AgentState::Ready {
            return Err(CortexError::new(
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
            .with_remediation(match agent.state() {
                AgentState::Busy => {
                    "The agent is working on a task: wait until it ends, or cancel the task."
                }
                AgentState::Paused => "The agent is paused: resume it first.",
                _ => "Start the agent and wait until it is READY.",
            }));
        }
        // The Session counts the turn, so the Orchestrator never binds a
        // Task to it while this input runs.
        let turn = self.sessions.begin_turn(agent_id, None, correlation_id)?;
        // Before the send, so the feed shows the input ahead of what it causes.
        if let Some(from) = from {
            self.feed_input(agent_id, &turn.session_id, from, input, voice);
        }
        let input = if with_inbox_notice {
            self.notifier.notify(agent_id, input, correlation_id)
        } else {
            input.to_owned()
        };
        turn.runtime.send(&input, correlation_id).inspect_err(|_| {
            self.sessions.abandon_turn(agent_id, &turn.session_id);
            // The Agent may be free for a Task again.
            self.dispatcher.wake();
        })
    }

    /// Pauses the Agent (ADR 0035): an idle `READY` Agent becomes `PAUSED`.
    /// Its process and session stay alive, so nothing is lost, but Cortex hands
    /// it nothing (no Task, no console input, no idle release) until
    /// [`Self::resume_agent`]. Only an idle Agent is paused, so no turn or
    /// attempt is ever suspended midway: an Agent that is replying or hosting
    /// a Task is refused with `agent.state_conflict`, and so is any state but
    /// `READY`. Idempotent for a `PAUSED` Agent. A terminal Agent is refused
    /// with `agent.pause_unsupported`: the user types into its CLI directly,
    /// which Cortex cannot hold.
    pub fn pause_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.run_use_case("pause_agent", Access::Write, |correlation_id| {
            let agent = self.agents.get(agent_id, correlation_id)?;
            if agent.interaction() == InteractionMode::Terminal {
                return Err(CortexError::new(
                    "agent.pause_unsupported",
                    ErrorCategory::User,
                    "A terminal agent cannot be paused",
                    correlation_id,
                )
                .with_remediation(
                    "Its CLI takes the keys typed in its terminal; stop the agent instead.",
                ));
            }
            match self.agents.request_pause(
                agent_id,
                "pause requested",
                correlation_id,
                || self.sessions.hold_if_idle(agent_id),
                || self.sessions.release_hold(agent_id),
            )? {
                PauseRequest::Paused(agent) | PauseRequest::AlreadyPaused(agent) => Ok(agent),
            }
        })
    }

    /// Resumes a `PAUSED` Agent: it is `READY` again, and a waiting Task can
    /// reach it. Idempotent for a `READY` Agent; any other state is refused
    /// with `agent.state_conflict`.
    pub fn resume_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.run_use_case("resume_agent", Access::Write, |correlation_id| {
            match self.agents.request_resume(
                agent_id,
                "resume requested",
                correlation_id,
                || self.sessions.release_hold(agent_id),
            )? {
                ResumeRequest::Resumed(agent) => {
                    // A Task may have waited for an Agent.
                    self.dispatcher.wake();
                    Ok(agent)
                }
                ResumeRequest::NotPaused(agent) => Ok(agent),
            }
        })
    }

    /// Ends the current turn of a `READY` Agent without ending its session
    /// (Plan §10.3; ADR 0009): the turn then ends as interrupted
    /// (`session.turn_failed`). With no turn running it does nothing. Refused
    /// with `runtime.capability_missing` when the Agent's runtime does not
    /// declare `interrupt` (never simulated), with
    /// `runtime.unsupported_in_terminal_mode` for a terminal Agent, and with
    /// `agent.state_conflict` unless the Agent is `READY`.
    pub fn interrupt_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.interrupt_agent_as(&CallContext::DESKTOP, agent_id)
    }

    /// `interrupt_agent` for `context`, a control action.
    pub fn interrupt_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::InterruptAgent, |correlation_id| {
            let agent = self.agents.get(agent_id, correlation_id)?;
            let runtime = self
                .runtimes
                .runtime(agent.runtime_id())
                .ok_or_else(|| runtime_not_registered(agent.runtime_id(), correlation_id))?;
            if !runtime.capabilities().interrupt {
                return Err(capability_missing(
                    agent.runtime_id().as_str(),
                    "interrupt",
                    correlation_id,
                ));
            }
            if agent.interaction() == InteractionMode::Terminal {
                return Err(unsupported_in_terminal_mode(correlation_id));
            }
            let session = (agent.state() == AgentState::Ready)
                .then(|| self.sessions.unbound_runtime(agent_id))
                .flatten()
                .ok_or_else(|| {
                    CortexError::new(
                        "agent.state_conflict",
                        ErrorCategory::User,
                        format!(
                            "Agent \"{}\" ({}) is {} and has no turn to interrupt",
                            agent.display_name(),
                            agent.agent_id(),
                            agent.state().as_str()
                        ),
                        correlation_id,
                    )
                    .with_remediation(if agent.state() == AgentState::Busy {
                        "The agent is working on a task: cancel the task to interrupt it."
                    } else {
                        "Interrupt only a READY agent."
                    })
                })?;
            session.interrupt(correlation_id)?;
            Ok(agent)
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

    /// The Agent's work phase and progress (ADR 0018): what its runtime
    /// reported in its latest turn, with the ids of that turn. In memory
    /// only; an unknown Agent, or one with no turn since its session opened,
    /// has none.
    pub fn agent_work(&self, agent_id: &AgentId) -> AgentWork {
        self.sessions.work(agent_id)
    }

    /// The question the terminal of the Agent's live session asks before
    /// its CLI takes input (QA-001); `None` when it asks nothing.
    pub fn agent_terminal_prompt(&self, agent_id: &AgentId) -> Option<TerminalPrompt> {
        self.sessions.terminal_prompt(agent_id)
    }

    /// What the runtime of a new Session gets in its environment (ADR 0008):
    /// the endpoint of the Cortex MCP server and a credential of the Session's
    /// own, issued here. Nothing while the MCP server is off.
    fn session_environment(&self, agent_id: &AgentId, session_id: &SessionId) -> Vec<EnvVar> {
        let Some(mcp) = &self.mcp else {
            return Vec::new();
        };
        let credential = self.secrets.new_secret();
        self.credentials
            .issue(credential.clone(), agent_id, session_id, &self.sessions);
        vec![
            EnvVar {
                name: MCP_URL_ENV.to_owned(),
                value: Secret::new(mcp.endpoint.clone()),
            },
            EnvVar {
                name: MCP_TOKEN_ENV.to_owned(),
                value: credential,
            },
        ]
    }

    /// Shutdown step between `DRAINING` and `STOPPED` (Plan §6.6, §51.11): no
    /// session opens any more and every session ends, whatever its Agent's
    /// state, so no runtime process outlives the Core. The blocking runtime
    /// stops (cooperative, then forced after the grace period) run in parallel,
    /// so N Agents take about one grace period, and one deadline,
    /// `SESSIONS_END_TIMEOUT`, covers waiting for them and for the registry to
    /// empty. Only the Agents this shutdown moved to `STOPPING` are finished
    /// here (`STOPPED`, or `CRASHED` if their process could not be ended), and
    /// only if their session ended in time; the others stay `STOPPING` and are
    /// logged as `runtime.shutdown_incomplete`: the next boot repairs them. A
    /// stop thread that outlives the deadline holds no lock and cannot block
    /// `STOPPED`. If the OS refuses a stop thread, that stop runs on the
    /// shutdown's own thread instead, after the ones before it and outside the
    /// deadline, and is logged as `runtime.stop_thread_not_started`: slower, but
    /// no runtime process is left running. Only the composition root calls it.
    pub fn stop_running_agents(&self, correlation_id: &CorrelationId) {
        let deadline = Instant::now() + SESSIONS_END_TIMEOUT;
        let mut moved = Vec::new();
        let mut closing = Vec::new();
        for agent_id in self.sessions.stop_accepting() {
            match self
                .agents
                .request_stop(&agent_id, "Cortex shutdown", correlation_id)
            {
                Ok(StopRequest::Stopping(_)) => moved.push(agent_id.clone()),
                // Another stop owns it, or it already crashed and its session
                // is `LOST`: the session ends all the same.
                Ok(StopRequest::AlreadyStopping(_) | StopRequest::Inactive(_)) => {}
                Err(error) => {
                    self.log_runtime_problem("runtime.shutdown_stop_failed", &agent_id, &error);
                }
            }
            closing.push((agent_id.clone(), self.sessions.begin_close(&agent_id)));
        }
        let spawn = *self
            .stop_spawn
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let (stopped, reports) = mpsc::channel();
        let mut owned = HashSet::new();
        let mut running = 0;
        for (agent_id, ticket) in closing {
            let (runtime, session_id) = match ticket {
                CloseTicket::Owned {
                    session_id,
                    runtime,
                } => (runtime, Some(session_id)),
                // Cutting a start short; the start reports its own outcome.
                CloseTicket::Await {
                    runtime: Some(runtime),
                    ..
                } => (runtime, None),
                CloseTicket::NoSession | CloseTicket::Await { runtime: None, .. } => continue,
            };
            let aborting = session_id.is_none();
            running += 1;
            if session_id.is_some() {
                owned.insert(agent_id.clone());
            }
            let sessions = Arc::clone(&self.sessions);
            let stopped = stopped.clone();
            let stop_correlation_id = correlation_id.clone();
            let stopping = agent_id.clone();
            let stop = move || {
                let outcome = guarded("stopping the session", &stop_correlation_id, || {
                    if aborting {
                        runtime.abort(&stop_correlation_id)
                    } else {
                        runtime.stop(&stop_correlation_id)
                    }
                });
                if let Some(session_id) = session_id {
                    sessions.finish(&agent_id, &session_id, &stop_correlation_id);
                }
                // Nobody listens once the deadline passed.
                let _ = stopped.send((agent_id, outcome.err()));
            };
            // A thread the OS refuses runs its stop here, after the ones before
            // it: slower, but no runtime process is left running.
            if let Some(error) = on_a_thread_or_here(spawn, "cortex-runtime-stop", stop) {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        MODULE,
                        "runtime.stop_thread_not_started",
                        correlation_id,
                    )
                    .field("agent_id", stopping.as_str())
                    .field("reason", error.to_string()),
                );
            }
        }
        drop(stopped);
        let mut stop_failures = HashMap::new();
        for _ in 0..running {
            let Ok((agent_id, failure)) =
                reports.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            else {
                break;
            };
            if owned.contains(&agent_id) {
                stop_failures.insert(agent_id, failure);
            } else if let Some(error) = failure {
                self.log_runtime_problem("runtime.stop_failed", &agent_id, &error);
            }
        }
        self.sessions
            .wait_until_empty(deadline.saturating_duration_since(Instant::now()));
        let still_open: HashSet<AgentId> = self.sessions.open_sessions().into_iter().collect();
        if !still_open.is_empty() {
            let mut ids: Vec<_> = still_open.iter().map(AgentId::as_str).collect();
            ids.sort_unstable();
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
                )
                .field("agent_ids", ids.join(",")),
            );
        }
        for agent_id in moved {
            let reported = !owned.contains(&agent_id) || stop_failures.contains_key(&agent_id);
            if still_open.contains(&agent_id) || !reported {
                continue;
            }
            let stop_failure = stop_failures.remove(&agent_id).flatten();
            if let Err(error) = self.finish_stop(&agent_id, stop_failure, correlation_id) {
                self.log_runtime_problem("runtime.shutdown_stop_failed", &agent_id, &error);
            }
        }
        // Stops of Agents that another owner finishes: nobody else reports them.
        for (agent_id, failure) in stop_failures {
            if let Some(error) = failure {
                self.log_runtime_problem("runtime.stop_failed", &agent_id, &error);
            }
        }
    }

    pub(crate) fn start_session(
        &self,
        agent_id: &AgentId,
        reason: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let agent = self.agents.get(agent_id, correlation_id)?;
        // Cheap and not atomic: a duplicate start of a running Agent never
        // fails on the validations below. `request_start` checks it again.
        if matches!(
            agent.state(),
            AgentState::Starting | AgentState::Ready | AgentState::Busy
        ) {
            return Ok(agent);
        }
        let runtime = self
            .runtimes
            .runtime(agent.runtime_id())
            .ok_or_else(|| runtime_not_registered(agent.runtime_id(), correlation_id))?;
        if agent.role() == AgentRole::Orchestrator {
            // Checked again at every start: the role was chosen at another
            // time, and an Orchestrator is never run as a Worker instead.
            ensure_orchestrator_capable(runtime.as_ref(), agent.interaction(), correlation_id)?;
            if self.mcp.is_none() {
                return Err(orchestrator_needs_mcp(correlation_id));
            }
        } else if agent.interaction() == InteractionMode::Terminal {
            ensure_terminal_capable(runtime.as_ref(), correlation_id)?;
        }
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
        // The account the session runs on (ADR 0059), chosen before admission:
        // with none free the start is refused and nothing changes.
        let account = self.accounts.choose(
            &agent,
            &self.agents.list(correlation_id)?,
            self.clock.now(),
            self.log.as_ref(),
            correlation_id,
        )?;
        // Before the first session of the Project: its folder, compressed (ADR 0043).
        self.snapshot_before_session(&agent, &project, correlation_id);
        // An Orchestrator has no tool to read a skill's files, so it gets none.
        let mut skills = if agent.role() == AgentRole::Orchestrator {
            Vec::new()
        } else {
            self.session_skills(&agent, &project, runtime.as_ref(), correlation_id)?
        };
        // A project that collaborates (WIT-22): the skill first, and the
        // `cortex` command on the `PATH` of the session.
        let joining = self.joining(&agent, runtime.as_ref(), correlation_id);
        if let Some(joining) = &joining {
            skills.insert(0, joining.skill.clone());
        }
        // The instruction files of the project that the user reviewed and
        // included (session 04): after the skills, inside the same limits.
        if agent.role() != AgentRole::Orchestrator {
            let instructions =
                self.session_instructions(&project, runtime.as_ref(), &skills, correlation_id);
            skills.extend(instructions);
        }
        // Admission and `STARTING` are one step: the session, which takes the
        // process slot, opens under the Agent's lock, so a duplicate start
        // never reaches it and a refused one changes nothing.
        let mut opened = None;
        let request = self
            .agents
            .request_start(agent_id, reason, correlation_id, || {
                opened = Some(self.sessions.open(
                    agent_id,
                    agent.runtime_id(),
                    agent.interaction(),
                    correlation_id,
                )?);
                Ok(())
            });
        match request {
            Ok(StartRequest::AlreadyActive(agent)) => return Ok(agent),
            Ok(StartRequest::Admitted(_)) => {}
            Err(error) => {
                if let Some(session_id) = &opened {
                    self.sessions.discard(agent_id, session_id);
                }
                return Err(error);
            }
        }
        let session_id = opened.expect("an admitted start opened its session");
        let mut environment = self.session_environment(agent_id, &session_id);
        if let Some(account) = account {
            if let Err(error) = self.accounts.started(agent_id, &account, correlation_id) {
                self.log_runtime_problem("accounts.assignment_not_stored", agent_id, &error);
            }
            environment.extend(account.environment);
        }
        // YOLO reaches a terminal-mode Agent as its CLI's own flag (ADR 0043):
        // Cortex cannot answer the questions that CLI asks in its terminal.
        if agent.interaction() == InteractionMode::Terminal && self.approvals.yolo() {
            environment.push(EnvVar {
                name: YOLO_ENV.to_owned(),
                value: Secret::new("1".to_owned()),
            });
        }
        if let Some(joining) = joining {
            environment.push(joining.path);
            self.note_joined(agent_id, &session_id);
        }
        let events = Arc::new(SessionEvents {
            agent_id: agent_id.clone(),
            session_id: session_id.clone(),
            interaction: agent.interaction(),
            role: agent.role(),
            correlation_id: correlation_id.clone(),
            sessions: Arc::clone(&self.sessions),
            agents: Arc::clone(&self.agents),
            log: Arc::clone(&self.log),
            approvals: Arc::clone(&self.approvals),
            transcripts: Arc::clone(&self.transcripts),
            // The secrets known now, this session's credential included.
            redactor: self.redactor(),
            runtime_id: agent.runtime_id().clone(),
            usage: Arc::clone(&self.usage),
        });
        let mut started: Option<Arc<dyn RuntimeSession>> = None;
        let opened = guarded("starting the session", correlation_id, || {
            let session: Arc<dyn RuntimeSession> = runtime
                .start(
                    RuntimeStartRequest {
                        session_id: session_id.clone(),
                        agent_id: agent_id.clone(),
                        working_dir: project.root_path().to_path_buf(),
                        config: agent.config().clone(),
                        interaction: agent.interaction(),
                        // The card measures itself once attached and resizes.
                        terminal_size: TerminalSize::default(),
                        environment,
                        skills,
                        role: agent.role(),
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
        });
        // Facts of this start apply only while its session is still the
        // Agent's: a stop may end it and a new start may open another one
        // (restart) before this thread gets here.
        let still_this_start = |agent: &Agent| {
            agent.state() == AgentState::Starting && self.sessions.is_current(agent_id, &session_id)
        };
        match opened {
            Ok(()) => match self.agents.transition_if(
                agent_id,
                still_this_start,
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
                        exited_while_starting(agent_id, agent.interaction(), correlation_id)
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
                // The process the start created is gone before the Agent
                // leaves STARTING (TODO 4.4). The session is finished only
                // after the transition: while it is registered no other start
                // can open one, so FAILED cannot hit a newer start.
                // A failed or stopped start has no use for its CLI: no grace (QA-005).
                let mut unended = None;
                if let Some(session) = started
                    && let Err(stop_error) = guarded("ending the session", correlation_id, || {
                        session.abort(correlation_id)
                    })
                {
                    self.log_runtime_problem("runtime.start_cleanup_failed", agent_id, &stop_error);
                    unended = Some(AgentFailure::from_error(&stop_error));
                }
                let failed = self.agents.transition_if(
                    agent_id,
                    still_this_start,
                    AgentState::Failed,
                    "start failed",
                    Some(AgentFailure::from_error(&error)),
                    correlation_id,
                );
                // A stop that cut this start short waits for the session to
                // finish and would then say STOPPED, with a process that may
                // still run.
                if let Some(failure) = unended
                    && let Err(error) = self.agents.transition_if(
                        agent_id,
                        |agent| {
                            agent.state() == AgentState::Stopping
                                && self.sessions.is_current(agent_id, &session_id)
                        },
                        AgentState::Crashed,
                        "process could not be ended",
                        Some(failure),
                        correlation_id,
                    )
                {
                    self.log_runtime_problem("runtime.stop_not_recorded", agent_id, &error);
                }
                self.sessions.finish(agent_id, &session_id, correlation_id);
                let failed = failed?;
                Err(match failed {
                    Some(_) => error,
                    None => stopped_while_starting(agent_id, correlation_id),
                })
            }
        }
    }

    /// Ends the session of an Agent the caller moved to `STOPPING`, then
    /// moves it to `STOPPED`; `CRASHED` if its process could not be ended, or
    /// if whoever else owns the session does not finish it in time
    /// (`runtime.stop_timed_out`).
    pub(crate) fn close_session(
        &self,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        let (finishing, mut stop_failure) = self.end_session(agent_id, correlation_id);
        if let Some(session_id) = finishing {
            // A failed abort counts only if the owner cannot finish either:
            // its own end of the process may still succeed.
            let aborted = stop_failure.take();
            let wait = *self
                .stop_wait
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if !self
                .sessions
                .wait_until_finished(agent_id, &session_id, wait)
            {
                let error = stop_timed_out(agent_id, wait, correlation_id);
                self.log_runtime_problem("runtime.stop_failed", agent_id, &error);
                stop_failure = Some(match aborted {
                    Some(cause) => error.with_cause(cause),
                    None => error,
                });
            }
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
                let stopped = guarded("stopping the session", correlation_id, || {
                    runtime.stop(correlation_id)
                });
                self.sessions.finish(agent_id, &session_id, correlation_id);
                (None, stopped.err())
            }
            CloseTicket::Await {
                session_id,
                runtime,
            } => {
                // Cutting a start short; the start reports its own outcome.
                let aborted = runtime.and_then(|runtime| {
                    guarded("stopping the session", correlation_id, || {
                        runtime.abort(correlation_id)
                    })
                    .err()
                });
                if let Some(error) = &aborted {
                    self.log_runtime_problem("runtime.stop_failed", agent_id, error);
                }
                (Some(session_id), aborted)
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

    #[cfg(test)]
    pub(crate) fn set_stop_wait(&self, wait: Duration) {
        *self
            .stop_wait
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = wait;
    }

    fn log_runtime_problem(&self, event: &'static str, agent_id: &AgentId, error: &CortexError) {
        log_problem(self.log.as_ref(), event, agent_id, error);
    }
}

/// Receives one session's events and brings them into the Core: output to
/// the Agent's buffer, terminal bytes to its session's terminal buffer, and an
/// unrequested exit to `LOST`/`CRASHED` (to `STOPPED` for the orderly exit of a
/// terminal). Fenced by the session id, so a late event of an old session
/// changes nothing.
struct SessionEvents {
    agent_id: AgentId,
    session_id: SessionId,
    interaction: InteractionMode,
    /// The Agent's role when the session started, which cannot change during
    /// it: it decides how the session's tool requests are answered.
    role: AgentRole,
    /// The start's, which caused the session.
    correlation_id: CorrelationId,
    sessions: Arc<SessionRegistry>,
    agents: Arc<AgentManager>,
    log: Arc<dyn LogPort>,
    /// Where its tool permission requests go (S13.1, ADR 0030).
    approvals: Arc<Approvals>,
    /// Keeps the console's lines for after a restart (QA-002), redacted.
    transcripts: Arc<dyn TranscriptStore>,
    redactor: Redactor,
    runtime_id: RuntimeId,
    /// Sums what the turns used, per runtime (ADR 0047).
    usage: Arc<UsageMonitor>,
}

impl RuntimeEventSink for SessionEvents {
    fn on_event(&self, event: RuntimeEvent) {
        match event {
            RuntimeEvent::Output { stream, text } => {
                if self
                    .sessions
                    .record_output(&self.agent_id, &self.session_id, stream, &text)
                {
                    self.transcripts
                        .append(&self.agent_id, stream, &self.redactor.redact(&text));
                }
            }
            RuntimeEvent::Terminal(bytes) => {
                self.sessions
                    .record_terminal(&self.agent_id, &self.session_id, &bytes);
            }
            RuntimeEvent::Activity(activity) => {
                if let Some(entry) = FeedEntry::from_activity(&activity) {
                    self.feed(entry);
                }
                self.sessions
                    .record_activity(&self.agent_id, &self.session_id, &activity);
            }
            RuntimeEvent::TerminalPrompt(prompt) => {
                self.sessions.record_terminal_prompt(
                    &self.agent_id,
                    &self.session_id,
                    Some(prompt),
                    &self.correlation_id,
                );
            }
            RuntimeEvent::Heartbeat => {
                self.sessions
                    .record_heartbeat(&self.agent_id, &self.session_id);
            }
            RuntimeEvent::Usage(used) => {
                self.usage.record_turn(self.runtime_id.as_str(), &used);
            }
            RuntimeEvent::TurnEnded(outcome) => {
                // Before the turn is counted out: that wakes the Orchestrator,
                // whose next Task must come after this entry in the feed.
                self.feed(FeedEntry::from_turn(&outcome));
                self.approvals
                    .turn_ended(&self.session_id, &self.correlation_id);
                self.sessions.record_turn(
                    &self.agent_id,
                    &self.session_id,
                    &outcome,
                    &self.correlation_id,
                );
            }
            RuntimeEvent::PermissionRequested(request) => {
                self.approvals.requested(
                    &self.agent_id,
                    &self.session_id,
                    self.role,
                    request,
                    &self.correlation_id,
                );
            }
            RuntimeEvent::PermissionWithdrawn { request_id } => {
                self.approvals
                    .withdrawn(&self.session_id, &request_id, &self.correlation_id);
            }
            RuntimeEvent::Exited(exit) => {
                self.approvals
                    .turn_ended(&self.session_id, &self.correlation_id);
                self.on_exit(exit);
            }
        }
    }
}

impl SessionEvents {
    /// Keeps a console feed entry of this session.
    fn feed(&self, entry: FeedEntry) {
        keep(
            &self.sessions,
            self.transcripts.as_ref(),
            &self.redactor,
            &self.agent_id,
            Some(&self.session_id),
            entry,
        );
    }

    /// An exit while the session opens or closes belongs to that start or
    /// stop. Of an `ACTIVE` session it is a crash: the Agent has no
    /// `COMPLETED`, and stays `STOPPING` if a stop got there first. The one
    /// exception is a terminal session whose CLI exits with code 0: the user
    /// left it from the terminal, which is an orderly end, not a crash.
    fn on_exit(&self, exit: Option<ProcessExit>) {
        if self.interaction == InteractionMode::Terminal
            && exit.is_some_and(|exit| exit.exit_code == Some(0))
            && self.sessions.claim_ended(&self.agent_id, &self.session_id)
        {
            self.end_from_terminal();
            return;
        }
        let code = exit
            .and_then(|exit| exit.exit_code)
            .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        let reason = match exit {
            Some(exit) => format!(
                "runtime process ended ({}, exit code {code})",
                exit.state.as_str()
            ),
            None => "runtime session ended".to_owned(),
        };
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
        .with_remediation(self.interaction.exit_remediation());
        let failure = AgentFailure::from_error(&cause);
        // STARTING first: the start may not have stored READY yet, and
        // checking READY first could miss the crash if it does so in between.
        // Nothing moves the Agent back to STARTING while this session exists.
        // From READY it may become BUSY (a Task) or PAUSED and back, so each is
        // tried, each only if the Agent is still there; the session is LOST,
        // so no new Task can bind to it meanwhile.
        let mut crashed = Ok(None);
        for from in [
            AgentState::Starting,
            AgentState::Ready,
            AgentState::Busy,
            AgentState::Paused,
        ] {
            crashed = self.agents.transition_from(
                &self.agent_id,
                from,
                AgentState::Crashed,
                &reason,
                Some(failure.clone()),
                &self.correlation_id,
            );
            if !matches!(crashed, Ok(None)) {
                break;
            }
        }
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

    /// The session is `CLOSING` and its process is gone, and this thread owns
    /// the closing (`claim_ended`): the Agent goes `READY → STOPPING → STOPPED`
    /// like a stop would, unless a stop of the user or of the shutdown got to
    /// the Agent first, which then decides how it ends and waits for this
    /// session to finish. This never waits for anyone: the stop that lost the
    /// session is waiting for this very exit report.
    fn end_from_terminal(&self) {
        const REASON: &str = "session ended from the terminal";
        let stop = self
            .agents
            .request_stop(&self.agent_id, REASON, &self.correlation_id);
        self.sessions
            .finish(&self.agent_id, &self.session_id, &self.correlation_id);
        match stop {
            Ok(StopRequest::Stopping(_)) => {
                if let Err(error) = self.agents.transition_from(
                    &self.agent_id,
                    AgentState::Stopping,
                    AgentState::Stopped,
                    REASON,
                    None,
                    &self.correlation_id,
                ) {
                    log_problem(
                        self.log.as_ref(),
                        "runtime.stop_not_recorded",
                        &self.agent_id,
                        &error,
                    );
                }
            }
            Ok(StopRequest::AlreadyStopping(_) | StopRequest::Inactive(_)) => {}
            Err(error) => {
                log_problem(
                    self.log.as_ref(),
                    "runtime.stop_not_recorded",
                    &self.agent_id,
                    &error,
                );
            }
        }
    }
}

/// Runs a call into a runtime adapter that opens or ends a session: one that
/// panics fails like one that errs, so its session is still finished and never
/// holds the Agent and its process slot for good.
fn guarded<T>(
    doing: &str,
    correlation_id: &CorrelationId,
    call: impl FnOnce() -> Result<T, CortexError>,
) -> Result<T, CortexError> {
    panic::catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        Err(CortexError::new(
            "runtime.adapter_panicked",
            ErrorCategory::Internal,
            format!("The runtime adapter failed unexpectedly while {doing}"),
            correlation_id,
        )
        .with_remediation("Start the agent again; if it repeats, report it with Cortex's log."))
    })
}

fn stop_timed_out(
    agent_id: &AgentId,
    wait: Duration,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "runtime.stop_timed_out",
        ErrorCategory::Integration,
        format!(
            "The session of agent {agent_id} did not end within {} s of the stop",
            wait.as_secs()
        ),
        correlation_id,
    )
    .with_remediation(
        "Its process may still be running: check the Processes view, and restart Cortex if it stays.",
    )
}

/// An Orchestrator reaches Cortex only through the MCP server: without it, it
/// would be an agent that can do nothing, and Cortex does not start it as
/// anything else.
fn orchestrator_needs_mcp(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "mcp.disabled",
        ErrorCategory::User,
        "An orchestrator needs the MCP server, which is off",
        correlation_id,
    )
    .with_remediation("Set mcp.enabled to true in config.json and restart Cortex.")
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

fn restart_refused(agent: &Agent, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "agent.state_conflict",
        ErrorCategory::User,
        format!(
            "Agent \"{}\" ({}) is {} and cannot be restarted",
            agent.display_name(),
            agent.agent_id(),
            agent.state().as_str(),
        ),
        correlation_id,
    )
    .with_remediation("Wait until the agent stops, then restart it.")
}

fn exited_while_starting(
    agent_id: &AgentId,
    interaction: InteractionMode,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "runtime.exited_unexpectedly",
        ErrorCategory::Integration,
        format!("The runtime of agent {agent_id} ended right after it became ready"),
        correlation_id,
    )
    .with_remediation(interaction.exit_remediation())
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
