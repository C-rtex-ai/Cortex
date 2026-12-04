//! Collaboration (WIT-22, ADR 0037): always on for every project, set up when
//! Cortex starts, when the workspace changes and when a project is created. The
//! Agents of that project started afterwards get the collaboration skill and
//! the `cortex` command on their `PATH`, which talks to the Cortex endpoint
//! with the credential of their own session. They can then see their peers,
//! message them over the Message Bus (ADR 0025) and delegate Tasks to them.
//!
//! A delegation is an Objective of one Task assigned to the peer, so the
//! Orchestrator, its Supervisor, the retry policy, the approvals and the Tasks
//! screen all apply as they do to any Task; this module adds only the record
//! of who asked whom (the loop guard) and the way the outcome returns.
//!
//! One thread per Core, shaped like the Supervisor's, does the rest in rounds
//! that read state and keep nothing that matters: it puts the outcome of each
//! settled delegation in its requester's inbox, once, and wakes an idle Agent
//! that has messages waiting, within the limits of the [`WakeLedger`]. Events
//! only wake it; a missed event costs a later round, a restart loses nothing.

use std::collections::HashMap;
use std::panic::{self, AssertUnwindSafe};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cortex_domain::agent::{Agent, AgentRole, InteractionMode};
use cortex_domain::collaboration::{
    Ask, CollaborationLog, DEFAULT_TIMEOUT_SECS, Delegation, MAX_INSTRUCTION_BYTES,
    MAX_TITLE_CHARS, NewDelegation, Outcome, SKILL_NAME, SKILL_VERSION, Wake, WakeLedger,
    delegated_task_text, outcome_text,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::ids::{AgentId, CorrelationId, DelegationId, ProjectId, SessionId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::message::{Message, MessageKind, inbox_notice};
use cortex_domain::permission::Action;
use cortex_domain::ports::{IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::process::EnvVar;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::skill::SkillRef;
use cortex_domain::supervision::TIMEOUT_SECS_RANGE;
use cortex_domain::task::{Objective, Task, TaskState};
use serde_json::json;

use crate::agent::project_not_found;
use crate::context::{CallContext, Caller};
use crate::orchestration::{CreateObjectiveRequest, CreateTaskRequest};
use crate::{Access, CortexApi};

const MODULE: &str = "application.collaboration";
const SOURCE: &str = "Collaboration";
/// How many delegations and messages the view of a project lists.
const FEED_LIMIT: usize = 20;
/// The wait before another round after one that could not deliver something.
const RETRY_AFTER_ERROR: Duration = Duration::from_secs(10);
/// How long `DRAINING` waits for the round in progress (a wake may wait for
/// the runtime to take its input).
const PAUSE_TIMEOUT: Duration = Duration::from_secs(30);

/// How an Agent stands in the collaboration of its project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// Its live session has the `cortex` command and the skill.
    Joined,
    /// It runs, but its session started before the collaboration was on:
    /// restarting it joins it.
    NeedsRestart,
    /// It is not running: it joins when it starts.
    NotRunning,
    /// Its runtime does not run the `cortex` command.
    Unsupported,
    /// A terminal-mode Agent: its approvals happen in its own console.
    Terminal,
    /// The Orchestrator: it reaches Cortex through the MCP tools, not the
    /// `cortex` command, so there is nothing for it to join. It reads its
    /// inbox and answers with `read_messages` and `post_message`.
    Coordinator,
}

impl Standing {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Joined => "joined",
            Self::NeedsRestart => "needs_restart",
            Self::NotRunning => "not_running",
            Self::Unsupported => "unsupported",
            Self::Terminal => "terminal",
            Self::Coordinator => "orchestrator",
        }
    }
}

/// An Agent of a collaborating project and what can be done with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    pub agent_id: AgentId,
    pub display_name: String,
    pub runtime_id: String,
    pub state: AgentState,
    pub standing: Standing,
    /// A message to it will be read: it is running and joined.
    pub can_message: bool,
    /// A Task delegated to it will run: it is running and its runtime runs
    /// Tasks. It need not be joined for that.
    pub can_delegate: bool,
}

/// A delegation and where it stands, from the Task that carries it out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationView {
    pub delegation: Delegation,
    pub from_name: String,
    pub to_name: String,
    /// `waiting`, `running`, `completed`, `awaiting_approval` (the delegate
    /// answered but a person must still approve the Task), `failed` or
    /// `cancelled`.
    pub state: &'static str,
    /// The delegate's answer, once its turn ended well.
    pub answer: Option<String>,
    /// Why it failed or was cancelled.
    pub reason: Option<String>,
}

/// Everything the Collaboration section of the window and `get_collaboration`
/// show for one project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollaborationView {
    pub project_id: ProjectId,
    pub enabled: bool,
    /// Why it cannot work now, as a stable code and a sentence.
    pub problem: Option<(&'static str, String)>,
    pub skill_name: &'static str,
    pub skill_version: &'static str,
    pub participants: Vec<Participant>,
    /// Newest first.
    pub delegations: Vec<DelegationView>,
    /// The messages of the project's channel, newest first.
    pub messages: Vec<Message>,
}

/// What `list_peers` answers an Agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peers {
    pub project_id: ProjectId,
    pub enabled: bool,
    pub me: Option<Participant>,
    pub peers: Vec<Participant>,
}

/// A delegation as an Agent asks for it.
#[derive(Debug, Clone)]
pub struct DelegateRequest {
    pub to: AgentId,
    pub title: String,
    pub instruction: String,
    pub timeout_secs: Option<u32>,
    /// Project-relative paths the Task writes, leased while it runs.
    pub paths: Vec<String>,
}

/// What a session gets when its project collaborates.
pub(crate) struct Joining {
    pub(crate) skill: SkillRef,
    pub(crate) path: EnvVar,
}

#[derive(Default)]
struct Roster {
    /// The session of each Agent that started with the `cortex` command.
    joined: HashMap<AgentId, SessionId>,
    wakes: WakeLedger,
    /// The newest message a held wake was announced for.
    held: HashMap<AgentId, u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Paused,
    Running,
    Stopped,
}

struct MonitorState {
    mode: Mode,
    pending: bool,
    in_round: bool,
}

struct Signal {
    state: Mutex<MonitorState>,
    changed: Condvar,
}

impl Signal {
    fn lock(&self) -> MutexGuard<'_, MonitorState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake(&self) {
        let mut state = self.lock();
        state.pending = true;
        self.changed.notify_all();
    }
}

/// The collaboration engine of a Core: owns its thread and the roster of
/// joined sessions.
pub(crate) struct Collaborators {
    signal: Arc<Signal>,
    thread: Mutex<Option<JoinHandle<()>>>,
    roster: Mutex<Roster>,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
}

impl Collaborators {
    /// Starts the thread, paused until the Core is `READY`.
    pub(crate) fn start(api: Weak<CortexApi>, log: Arc<dyn LogPort>, ids: Arc<dyn IdPort>) -> Self {
        let signal = Arc::new(Signal {
            state: Mutex::new(MonitorState {
                mode: Mode::Paused,
                pending: false,
                in_round: false,
            }),
            changed: Condvar::new(),
        });
        let worker = Arc::clone(&signal);
        let worker_log = Arc::clone(&log);
        let worker_ids = Arc::clone(&ids);
        let thread = match thread::Builder::new()
            .name("cortex-collaboration".to_owned())
            .spawn(move || run(&worker, &api, worker_log.as_ref(), worker_ids.as_ref()))
        {
            Ok(spawned) => Some(spawned),
            Err(_) => {
                log.log(
                    LogRecord::new(
                        LogLevel::Error,
                        MODULE,
                        "collaboration.not_started",
                        &CorrelationId::generate(ids.as_ref()),
                    )
                    .field("message", "the collaboration thread could not be created"),
                );
                None
            }
        };
        Self {
            signal,
            thread: Mutex::new(thread),
            roster: Mutex::new(Roster::default()),
            log,
            ids,
        }
    }

    /// The subscriber that wakes the engine when something it reacts to
    /// happens.
    pub(crate) fn waker(&self) -> CollaborationWake {
        CollaborationWake(Arc::clone(&self.signal))
    }

    /// Asks for a round now.
    #[cfg(test)]
    pub(crate) fn wake(&self) {
        self.signal.wake();
    }

    pub(crate) fn resume(&self) {
        let mut state = self.signal.lock();
        if state.mode == Mode::Paused {
            state.mode = Mode::Running;
            state.pending = true;
            self.signal.changed.notify_all();
        }
    }

    /// The Core drains: no new round, and the one in progress is over when
    /// this returns, or `PAUSE_TIMEOUT` passed.
    pub(crate) fn pause(&self) {
        let mut state = self.signal.lock();
        if state.mode == Mode::Running {
            state.mode = Mode::Paused;
        }
        let (_state, waited) = self
            .signal
            .changed
            .wait_timeout_while(state, PAUSE_TIMEOUT, |state| state.in_round)
            .unwrap_or_else(PoisonError::into_inner);
        if waited.timed_out() {
            self.log.log(LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "collaboration.pause_timeout",
                &CorrelationId::generate(self.ids.as_ref()),
            ));
        }
    }

    /// Ends the thread and waits for it, unless the caller is that thread.
    /// Idempotent.
    pub(crate) fn stop(&self) {
        {
            let mut state = self.signal.lock();
            state.mode = Mode::Stopped;
            self.signal.changed.notify_all();
        }
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }

    fn roster(&self) -> MutexGuard<'_, Roster> {
        self.roster.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that `session_id` of `agent_id` started with the `cortex` command.
    pub(crate) fn join(&self, agent_id: &AgentId, session_id: &SessionId) {
        self.roster()
            .joined
            .insert(agent_id.clone(), session_id.clone());
    }
}

impl Drop for Collaborators {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
impl Collaborators {
    /// Waits until no round runs or is asked for, at most 5 s.
    pub(crate) fn wait_quiet(&self) {
        let state = self.signal.lock();
        let _quiet = self
            .signal
            .changed
            .wait_timeout_while(state, Duration::from_secs(5), |state| {
                state.mode == Mode::Running && (state.pending || state.in_round)
            })
            .unwrap_or_else(PoisonError::into_inner);
    }

    /// Whether the thread was joined: nothing of the engine runs.
    pub(crate) fn ended(&self) -> bool {
        self.thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }
}

/// Wakes the engine when a message arrives, an Agent becomes `READY`, a Task
/// settles or a person changes the collaboration. Waking only sets a flag, so
/// it never blocks the publisher.
pub(crate) struct CollaborationWake(Arc<Signal>);

impl EventSubscriber for CollaborationWake {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        if matches!(
            event.event_type,
            event_types::MESSAGE_SENT
                | event_types::MESSAGE_ACKED
                | event_types::AGENT_READY
                | event_types::TASK_COMPLETED
                | event_types::TASK_FAILED
                | event_types::TASK_CANCELLED
                | event_types::TASK_BLOCKED
                | event_types::COLLABORATION_CHANGED
        ) {
            self.0.wake();
        }
        Ok(())
    }
}

fn run(signal: &Signal, api: &Weak<CortexApi>, log: &dyn LogPort, ids: &dyn IdPort) {
    let mut next: Option<Duration> = None;
    loop {
        {
            let mut state = signal.lock();
            loop {
                match state.mode {
                    Mode::Stopped => return,
                    Mode::Running if state.pending => break,
                    Mode::Running => {
                        if let Some(timeout) = next {
                            let (woken, waited) = signal
                                .changed
                                .wait_timeout(state, timeout)
                                .unwrap_or_else(PoisonError::into_inner);
                            state = woken;
                            if waited.timed_out() {
                                state.pending = true;
                            }
                        } else {
                            state = signal
                                .changed
                                .wait(state)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                    }
                    Mode::Paused => {
                        state = signal
                            .changed
                            .wait(state)
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
            }
            state.pending = false;
            state.in_round = true;
        }
        // A panic in a round (a bug) must neither end the engine nor leave
        // `in_round` set, which `pause` waits on.
        let round = panic::catch_unwind(AssertUnwindSafe(|| {
            api.upgrade().map(|api| api.collaborate())
        }));
        next = match round {
            Ok(Some(next)) => next,
            Ok(None) => None,
            Err(_) => {
                log.log(LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "collaboration.round_panicked",
                    &CorrelationId::generate(ids),
                ));
                Some(RETRY_AFTER_ERROR)
            }
        };
        let mut state = signal.lock();
        state.in_round = false;
        signal.changed.notify_all();
    }
}

impl CortexApi {
    /// `get_collaboration_as` for the desktop window.
    pub fn get_collaboration(
        &self,
        project_id: &ProjectId,
    ) -> Result<CollaborationView, CortexError> {
        self.get_collaboration_as(&CallContext::DESKTOP, project_id)
    }

    /// `get_delegation_as` for the desktop window: every delegation, newest
    /// first.
    pub fn list_delegations(&self) -> Result<Vec<DelegationView>, CortexError> {
        self.get_delegation_as(&CallContext::DESKTOP, None)
    }

    /// `set_collaboration_as` for the desktop window (no MCP tool does it).
    pub fn set_collaboration(
        &self,
        project_id: &ProjectId,
        enabled: bool,
    ) -> Result<CollaborationView, CortexError> {
        self.set_collaboration_as(&CallContext::DESKTOP, project_id, enabled)
    }

    /// The collaboration of `project_id` for the window or a client of the
    /// user: whether it is on, why it cannot work, who takes part and the
    /// latest delegations and messages. An Agent sees its own project only.
    pub fn get_collaboration_as(
        &self,
        context: &CallContext,
        project_id: &ProjectId,
    ) -> Result<CollaborationView, CortexError> {
        self.run_use_case_as(context, Action::GetCollaboration, |correlation_id| {
            self.ensure_own_project(context, project_id, correlation_id)?;
            self.collaboration_view(project_id, correlation_id)
        })
    }

    /// Sets up the collaboration of `project_id`, as Cortex does for every
    /// project when it starts. Collaboration is always on, so turning it off is
    /// refused. Turning it on checks that the MCP server runs (the `cortex`
    /// command talks to it), then does what the start does for the project (see
    /// [`Self::keep_collaboration_on`]). Agents already running keep what they
    /// started with: those that need a restart to join say so.
    pub fn set_collaboration_as(
        &self,
        context: &CallContext,
        project_id: &ProjectId,
        enabled: bool,
    ) -> Result<CollaborationView, CortexError> {
        self.run_use_case_as(context, Action::SetCollaboration, |correlation_id| {
            if self.projects.get(project_id, correlation_id)?.is_none() {
                return Err(project_not_found(project_id, correlation_id));
            }
            if !enabled {
                return Err(CortexError::new(
                    "collaboration.always_on",
                    ErrorCategory::User,
                    "Collaboration is always on for every project, so it cannot be turned off",
                    correlation_id,
                )
                .with_remediation(
                    "Collaboration is set up when Cortex starts; there is nothing to turn off.",
                ));
            }
            self.collaboration_ready(correlation_id)?;
            self.keep_collaboration_on(std::slice::from_ref(project_id), correlation_id)?;
            self.collaboration_view(project_id, correlation_id)
        })
    }

    /// Sets up collaboration for every project. Cortex does it when it starts,
    /// and a switch of workspace starts the Core again, so each workspace is
    /// checked. Best effort: a failure is logged, and the projects it could not
    /// set up stay off until the next check, so a start never waits for it.
    pub fn keep_collaboration_on_all(&self, correlation_id: &CorrelationId) {
        match self.projects.list(correlation_id) {
            Ok(projects) => {
                let ids: Vec<ProjectId> = projects
                    .iter()
                    .map(|project| project.project_id().clone())
                    .collect();
                self.keep_collaboration_or_log(&ids, correlation_id);
            }
            Err(error) => self.log_setup_failure(&error, correlation_id),
        }
    }

    /// [`Self::keep_collaboration_on`] with a failure logged instead of
    /// returned: a new project exists even when its collaboration cannot be set
    /// up yet.
    pub(crate) fn keep_collaboration_or_log(
        &self,
        projects: &[ProjectId],
        correlation_id: &CorrelationId,
    ) {
        if let Err(error) = self.keep_collaboration_on(projects, correlation_id) {
            self.log_setup_failure(&error, correlation_id);
        }
    }

    fn log_setup_failure(&self, error: &CortexError, correlation_id: &CorrelationId) {
        self.log.log(
            LogRecord::new(
                LogLevel::Warn,
                MODULE,
                "collaboration.setup_failed",
                correlation_id,
            )
            .field("code", error.code()),
        );
    }

    /// Sets up collaboration for `projects`. It fails unless it could work: the
    /// MCP server runs and the `cortex` command is next to the app. Then the
    /// skill is compared with the text Cortex ships and written again when it is
    /// missing or changed, and each project that was off is turned on, with an
    /// event for it. A project that fails here stays off, and says why.
    pub(crate) fn keep_collaboration_on(
        &self,
        projects: &[ProjectId],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if projects.is_empty() {
            return Ok(());
        }
        self.collaboration_ready(correlation_id)?;
        let installed = self.collaboration_assets.install_skill(correlation_id)?;
        if installed.repaired {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "collaboration.skill_repaired",
                    correlation_id,
                )
                .field("digest", installed.digest.as_str()),
            );
        }
        let turned_on = self.change_collaboration(correlation_id, |log| {
            let turned_on: Vec<ProjectId> = projects
                .iter()
                .filter(|project| log.set_enabled(project, true))
                .cloned()
                .collect();
            let changed = !turned_on.is_empty();
            (turned_on, changed)
        })?;
        for project_id in turned_on {
            self.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    "collaboration.enabled",
                    correlation_id,
                )
                .field("project_id", project_id.as_str()),
            );
            self.publish(
                event_types::COLLABORATION_CHANGED,
                SOURCE,
                correlation_id,
                json!({
                    "project_id": project_id.as_str(),
                    "enabled": true,
                    "skill_repaired": installed.repaired,
                }),
            );
        }
        Ok(())
    }

    /// The Agents the caller can reach: an Agent asks for its own project's;
    /// the user names one.
    pub fn list_peers_as(
        &self,
        context: &CallContext,
        project_id: Option<&ProjectId>,
    ) -> Result<Peers, CortexError> {
        self.run_use_case_as(context, Action::ListPeers, |correlation_id| {
            let (project_id, me) = self.peers_scope(context, project_id, correlation_id)?;
            let enabled = self
                .collaboration
                .load(correlation_id)?
                .is_enabled(&project_id);
            let is_agent = me.is_some();
            let mut participants = self.participants(&project_id, correlation_id)?;
            let mine = me.and_then(|me| {
                participants
                    .iter()
                    .position(|participant| participant.agent_id == me)
                    .map(|at| participants.remove(at))
            });
            if is_agent && !enabled {
                // Off, the Agents of a project do not see each other; a person still does.
                participants.clear();
            }
            Ok(Peers {
                enabled,
                project_id,
                me: mine,
                peers: participants,
            })
        })
    }

    /// Asks a peer, for the Agent the caller is, to do a Task: an Objective
    /// of one Task assigned to the peer, recorded as a delegation. Refused
    /// unless the project collaborates and the peer is a running Agent of the
    /// project that runs Tasks, and when it would make a cycle, a chain longer
    /// than three Agents or too many open delegations. The Task runs under the
    /// peer's own permissions and approvals: asking grants nothing.
    pub fn delegate_task_as(
        &self,
        context: &CallContext,
        request: DelegateRequest,
    ) -> Result<DelegationView, CortexError> {
        self.run_use_case_as(context, Action::DelegateTask, |correlation_id| {
            let Caller::Agent { agent_id, .. } = context.caller() else {
                return Err(CortexError::new(
                    "delegation.agent_only",
                    ErrorCategory::User,
                    "Only an Agent delegates a Task to a peer",
                    correlation_id,
                )
                .with_remediation(
                    "Create an objective (create_objective) to give work to an Agent.",
                ));
            };
            self.delegate_task(agent_id, request, correlation_id)
        })
    }

    /// The delegations of the caller: the Agent's own, asked or received, or
    /// the user's, every one of `project_id`; one when `delegation_id` names it.
    pub fn get_delegation_as(
        &self,
        context: &CallContext,
        delegation_id: Option<&DelegationId>,
    ) -> Result<Vec<DelegationView>, CortexError> {
        self.run_use_case_as(context, Action::GetDelegation, |correlation_id| {
            let log = self.collaboration.load(correlation_id)?;
            let objectives = self.orchestrator.list(correlation_id)?;
            let mine = match context.caller() {
                Caller::Agent { agent_id, .. } => Some(agent_id.clone()),
                Caller::User | Caller::Client { .. } | Caller::Hook { .. } => None,
            };
            let mut views = Vec::new();
            for delegation in log.delegations().iter().rev() {
                if delegation_id.is_some_and(|wanted| wanted != delegation.delegation_id()) {
                    continue;
                }
                if mine
                    .as_ref()
                    .is_some_and(|me| delegation.from() != me && delegation.to() != me)
                {
                    continue;
                }
                views.push(self.delegation_view(delegation, &objectives, correlation_id));
                if views.len() >= FEED_LIMIT {
                    break;
                }
            }
            match (delegation_id, views.is_empty()) {
                (Some(delegation_id), true) => Err(CortexError::new(
                    "delegation.not_found",
                    ErrorCategory::User,
                    format!("No delegation {delegation_id} for you"),
                    correlation_id,
                )
                .with_remediation("List your delegations (`cortex delegations`) for their ids.")),
                _ => Ok(views),
            }
        })
    }

    /// The project of the Agent behind `context`; `None` for the user.
    pub fn caller_project(&self, context: &CallContext) -> Result<Option<ProjectId>, CortexError> {
        let Caller::Agent { agent_id, .. } = context.caller() else {
            return Ok(None);
        };
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        Ok(Some(
            self.agents
                .get(agent_id, &correlation_id)?
                .project_id()
                .clone(),
        ))
    }

    /// What the session of `agent` gets when its project collaborates: the
    /// skill, checked against the text Cortex ships, and the `PATH` that finds
    /// the `cortex` command. `None` when it does not collaborate, or cannot
    /// (the MCP server is off, the runtime does not run the command, the
    /// Agent is in terminal mode); the session then starts as it always did.
    pub(crate) fn joining(
        &self,
        agent: &Agent,
        runtime: &dyn AgentRuntime,
        correlation_id: &CorrelationId,
    ) -> Option<Joining> {
        let capabilities = runtime.capabilities();
        if self.mcp.is_none()
            || !capabilities.cortex_cli
            || !capabilities.skills
            || agent.interaction() != InteractionMode::Structured
            // An Orchestrator has no shell: it coordinates through Cortex tools.
            || agent.role() == AgentRole::Orchestrator
        {
            return None;
        }
        let enabled = self
            .collaboration
            .load(correlation_id)
            .map(|log| log.is_enabled(agent.project_id()));
        match enabled {
            Ok(true) => {}
            Ok(false) => return None,
            Err(error) => {
                self.log_collaboration_problem("collaboration.join_failed", agent, &error);
                return None;
            }
        }
        let joining = self
            .collaboration_assets
            .install_skill(correlation_id)
            .and_then(|installed| {
                if installed.repaired {
                    self.log.log(
                        LogRecord::new(
                            LogLevel::Warn,
                            MODULE,
                            "collaboration.skill_repaired",
                            correlation_id,
                        )
                        .field("digest", installed.digest.as_str()),
                    );
                }
                Ok(Joining {
                    skill: installed.skill,
                    path: self.collaboration_assets.cli_path(correlation_id)?,
                })
            });
        match joining {
            Ok(joining) => Some(joining),
            Err(error) => {
                self.log_collaboration_problem("collaboration.join_failed", agent, &error);
                None
            }
        }
    }

    /// The folders besides its project an Agent's turn may read: where the
    /// skill of collaboration sits, for an Agent of a collaborating project.
    pub(crate) fn readable_folders(&self, agent_id: &AgentId) -> Vec<std::path::PathBuf> {
        if self.is_joined(agent_id) {
            vec![self.collaboration_assets.skill_folder()]
        } else {
            Vec::new()
        }
    }

    /// Records that `session_id` of `agent_id` started with the command.
    pub(crate) fn note_joined(&self, agent_id: &AgentId, session_id: &SessionId) {
        self.collaborators.join(agent_id, session_id);
    }

    /// One round of the engine: puts the outcome of each settled delegation in
    /// its requester's inbox, wakes the idle Agents that have messages
    /// waiting, and returns how long until a held wake may go, if any.
    pub(crate) fn collaborate(&self) -> Option<Duration> {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let mut retry = false;
        if let Err(error) = self.deliver_outcomes(&correlation_id) {
            self.log_problem("collaboration.deliver_failed", &error);
            retry = true;
        }
        let held = match self.wake_idle_agents(&correlation_id) {
            Ok(held) => held,
            Err(error) => {
                self.log_problem("collaboration.wake_failed", &error);
                retry = true;
                None
            }
        };
        match (retry, held) {
            (true, _) => Some(RETRY_AFTER_ERROR),
            (false, held) => held,
        }
    }

    fn log_problem(&self, event: &'static str, error: &CortexError) {
        self.log.log(
            LogRecord::new(LogLevel::Warn, MODULE, event, error.correlation_id())
                .field("code", error.code()),
        );
    }

    fn log_collaboration_problem(&self, event: &'static str, agent: &Agent, error: &CortexError) {
        self.log.log(
            LogRecord::new(LogLevel::Warn, MODULE, event, error.correlation_id())
                .field("agent_id", agent.agent_id().as_str())
                .field("code", error.code()),
        );
    }

    /// Fails unless collaboration could work now.
    fn collaboration_ready(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        if self.mcp.is_none() {
            return Err(CortexError::new(
                "collaboration.mcp_off",
                ErrorCategory::User,
                "Collaboration needs the Cortex MCP server, which is off",
                correlation_id,
            )
            .with_remediation(
                "Turn the MCP server on in Cortex's config (mcp.enabled) and restart Cortex.",
            ));
        }
        self.collaboration_assets.cli_path(correlation_id).map(drop)
    }

    /// Runs `change` on the stored log under the collaboration's lock and
    /// writes it back when `change` says it changed something.
    fn change_collaboration<T>(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut CollaborationLog) -> (T, bool),
    ) -> Result<T, CortexError> {
        let _writer = self
            .collaboration_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut log = self.collaboration.load(correlation_id)?;
        let (result, changed) = change(&mut log);
        if changed {
            log.prune();
            self.collaboration.save(&log, correlation_id)?;
        }
        Ok(result)
    }

    /// An Agent may look at its own project only.
    fn ensure_own_project(
        &self,
        context: &CallContext,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Caller::Agent { agent_id, .. } = context.caller() else {
            return Ok(());
        };
        let own = self.agents.get(agent_id, correlation_id)?;
        if own.project_id() == project_id {
            return Ok(());
        }
        Err(CortexError::new(
            "collaboration.out_of_scope",
            ErrorCategory::User,
            format!("Agent {agent_id} does not belong to project {project_id}"),
            correlation_id,
        )
        .with_remediation("An Agent sees the collaboration of its own project only."))
    }

    /// The project `list_peers` looks at, and the asking Agent.
    fn peers_scope(
        &self,
        context: &CallContext,
        project_id: Option<&ProjectId>,
        correlation_id: &CorrelationId,
    ) -> Result<(ProjectId, Option<AgentId>), CortexError> {
        match (context.caller(), project_id) {
            (Caller::Agent { agent_id, .. }, wanted) => {
                let own = self.agents.get(agent_id, correlation_id)?;
                if let Some(wanted) = wanted {
                    self.ensure_own_project(context, wanted, correlation_id)?;
                }
                Ok((own.project_id().clone(), Some(agent_id.clone())))
            }
            (_, Some(project_id)) => {
                if self.projects.get(project_id, correlation_id)?.is_none() {
                    return Err(project_not_found(project_id, correlation_id));
                }
                Ok((project_id.clone(), None))
            }
            (_, None) => Err(CortexError::new(
                "validation.invalid_arguments",
                ErrorCategory::User,
                "Name the project (project_id)",
                correlation_id,
            )
            .with_remediation("List the projects (list_projects) for their ids.")),
        }
    }

    /// Every Agent of `project_id` and how it stands.
    fn participants(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<Participant>, CortexError> {
        let mut participants = Vec::new();
        for agent in self.agents.list(correlation_id)? {
            if agent.project_id() != project_id {
                continue;
            }
            // An Orchestrator coordinates through Cortex tools and has no
            // shell, so it never joins; but the Workers it created must see it
            // to report to it, and a message to it is read once it is running.
            // It takes no Task: it only coordinates (`ensure_can_run_tasks`).
            if agent.role() == AgentRole::Orchestrator {
                participants.push(Participant {
                    agent_id: agent.agent_id().clone(),
                    display_name: agent.display_name().to_string(),
                    runtime_id: agent.runtime_id().to_string(),
                    state: agent.state(),
                    standing: Standing::Coordinator,
                    can_message: matches!(agent.state(), AgentState::Ready | AgentState::Busy),
                    can_delegate: false,
                });
                continue;
            }
            let runtime = self.runtimes.runtime(agent.runtime_id());
            let capabilities = runtime
                .as_ref()
                .map(|runtime| runtime.capabilities())
                .unwrap_or_default();
            let active = matches!(agent.state(), AgentState::Ready | AgentState::Busy);
            let joined = self.is_joined(agent.agent_id());
            let standing = if agent.interaction() == InteractionMode::Terminal {
                Standing::Terminal
            } else if !capabilities.cortex_cli || !capabilities.skills {
                Standing::Unsupported
            } else if joined {
                Standing::Joined
            } else if active {
                Standing::NeedsRestart
            } else {
                Standing::NotRunning
            };
            let can_delegate = active
                && self
                    .ensure_can_run_tasks(agent.agent_id(), project_id, correlation_id)
                    .is_ok();
            participants.push(Participant {
                agent_id: agent.agent_id().clone(),
                display_name: agent.display_name().to_string(),
                runtime_id: agent.runtime_id().to_string(),
                state: agent.state(),
                standing,
                can_message: active && standing == Standing::Joined,
                can_delegate,
            });
        }
        Ok(participants)
    }

    /// Whether the live session of `agent_id` started with the command.
    fn is_joined(&self, agent_id: &AgentId) -> bool {
        self.collaborators
            .roster()
            .joined
            .get(agent_id)
            .is_some_and(|session_id| self.sessions.is_live(agent_id, session_id))
    }

    fn collaboration_view(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<CollaborationView, CortexError> {
        let log = self.collaboration.load(correlation_id)?;
        let objectives = self.orchestrator.list(correlation_id)?;
        let participants = self.participants(project_id, correlation_id)?;
        let delegations = log
            .delegations()
            .iter()
            .rev()
            .filter(|delegation| delegation.project_id() == project_id)
            .take(FEED_LIMIT)
            .map(|delegation| self.delegation_view(delegation, &objectives, correlation_id))
            .collect();
        let messages = self
            .messages
            .load(correlation_id)?
            .messages()
            .iter()
            .rev()
            .filter(|message| message.channel().project_id() == project_id)
            .take(FEED_LIMIT)
            .cloned()
            .collect();
        let problem = self
            .collaboration_ready(correlation_id)
            .err()
            .map(|error| (error.code(), error.message().to_owned()));
        Ok(CollaborationView {
            project_id: project_id.clone(),
            enabled: log.is_enabled(project_id),
            problem,
            skill_name: SKILL_NAME,
            skill_version: SKILL_VERSION,
            participants,
            delegations,
            messages,
        })
    }

    fn delegation_view(
        &self,
        delegation: &Delegation,
        objectives: &[Objective],
        correlation_id: &CorrelationId,
    ) -> DelegationView {
        let name = |agent_id: &AgentId| {
            self.agents.get(agent_id, correlation_id).map_or_else(
                |_| agent_id.to_string(),
                |agent| agent.display_name().to_string(),
            )
        };
        let settled = objectives
            .iter()
            .find(|objective| objective.objective_id() == delegation.objective_id())
            .and_then(|objective| {
                objective
                    .tasks()
                    .iter()
                    .find(|task| task.task_id() == delegation.task_id())
                    .map(|task| (objective, task))
            })
            .map(|(objective, task)| settle(objective, task));
        let (state, answer, reason) = settled.map_or(("cancelled", None, None), |settled| {
            (settled.state, settled.answer, settled.reason)
        });
        DelegationView {
            from_name: name(delegation.from()),
            to_name: name(delegation.to()),
            delegation: delegation.clone(),
            state,
            answer,
            reason,
        }
    }

    fn delegate_task(
        &self,
        requester_id: &AgentId,
        request: DelegateRequest,
        correlation_id: &CorrelationId,
    ) -> Result<DelegationView, CortexError> {
        let invalid = |code: &'static str, message: String| {
            CortexError::new(code, ErrorCategory::User, message, correlation_id)
        };
        let requester = self.agents.get(requester_id, correlation_id)?;
        let project_id = requester.project_id().clone();
        let log = self.collaboration.load(correlation_id)?;
        if !log.is_enabled(&project_id) {
            return Err(invalid(
                "collaboration.disabled",
                format!("Collaboration is off for the project of Agent {requester_id}"),
            )
            .with_remediation(
                "Restart Cortex: collaboration is set up for every project when it starts.",
            ));
        }
        let title = request.title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            return Err(invalid(
                "delegation.invalid_title",
                format!("The title must have 1 to {MAX_TITLE_CHARS} characters"),
            )
            .with_remediation("Give the work a short title."));
        }
        if request.instruction.trim().is_empty()
            || request.instruction.len() > MAX_INSTRUCTION_BYTES
        {
            return Err(invalid(
                "delegation.invalid_instruction",
                format!("The instruction must have 1 to {MAX_INSTRUCTION_BYTES} bytes"),
            )
            .with_remediation("Say what to do in fewer words, or split it into two delegations."));
        }
        let timeout = request.timeout_secs.unwrap_or(DEFAULT_TIMEOUT_SECS);
        let (shortest, longest) = TIMEOUT_SECS_RANGE;
        if !(shortest..=longest).contains(&timeout) {
            return Err(invalid(
                "delegation.invalid_timeout",
                format!("The timeout must be {shortest} to {longest} seconds"),
            ));
        }
        let peer = self.agents.get(&request.to, correlation_id)?;
        if peer.project_id() != &project_id {
            return Err(invalid(
                "delegation.out_of_scope",
                format!("Agent {} is not in your project", request.to),
            )
            .with_remediation("Choose a peer from `cortex peers`."));
        }
        if !matches!(peer.state(), AgentState::Ready | AgentState::Busy) {
            return Err(invalid(
                "delegation.peer_not_running",
                format!(
                    "Agent \"{}\" ({}) is {}",
                    peer.display_name(),
                    peer.agent_id(),
                    peer.state().as_str()
                ),
            )
            .with_remediation("Choose a running peer from `cortex peers`."));
        }
        self.ensure_can_run_tasks(peer.agent_id(), &project_id, correlation_id)?;

        let objectives = self.orchestrator.list(correlation_id)?;
        let carrying = chain_carried_by(&requester, &objectives, &log);
        let chain = log.admit(
            &Ask {
                from: requester.agent_id(),
                to: peer.agent_id(),
                carrying: &carrying,
            },
            |delegation| delegation.notified_at().is_none(),
            correlation_id,
        )?;

        let delegation_id = DelegationId::generate(self.ids.as_ref());
        let instruction = self.redactor().redact(request.instruction.trim());
        let view = self.create_objective_in(
            &CallContext::DESKTOP,
            CreateObjectiveRequest {
                project_id: project_id.clone(),
                title: clip_chars(
                    &format!("Delegated by {}: {title}", requester.display_name()),
                    200,
                ),
                tasks: vec![CreateTaskRequest {
                    key: "delegated".to_owned(),
                    title: title.to_owned(),
                    description: delegated_task_text(
                        requester.display_name().as_str(),
                        &delegation_id,
                        &instruction,
                    ),
                    task_type: None,
                    priority: None,
                    depends_on: Vec::new(),
                    assigned_agent_id: Some(peer.agent_id().clone()),
                    requirements: Vec::new(),
                    outputs: Vec::new(),
                    paths: request.paths,
                    timeout_secs: Some(timeout),
                    max_retries: None,
                    model: None,
                }],
            },
            correlation_id,
        )?;
        let task = view
            .tasks
            .first()
            .map(|task| task.task.task_id().clone())
            .ok_or_else(|| {
                CortexError::new(
                    "delegation.not_created",
                    ErrorCategory::Internal,
                    "The Objective of the delegation has no Task",
                    correlation_id,
                )
            })?;
        let delegation = Delegation::new(NewDelegation {
            delegation_id,
            project_id: project_id.clone(),
            from: requester.agent_id().clone(),
            to: peer.agent_id().clone(),
            chain,
            objective_id: view.objective.objective_id().clone(),
            task_id: task,
            title: title.to_owned(),
            correlation_id: correlation_id.clone(),
            created_at: self.clock.now(),
        });
        // shortcut: a crash between the Objective and this record leaves a
        // Task whose outcome nobody delivers; it still shows in the Tasks screen.
        let recorded = self.change_collaboration(correlation_id, |log| {
            log.record(delegation.clone());
            ((), true)
        });
        if let Err(error) = recorded {
            // No delegation without its record: the Task must not run.
            let _ = self.cancel_objective_as(&CallContext::DESKTOP, delegation.objective_id());
            return Err(error);
        }
        self.publish(
            event_types::DELEGATION_CREATED,
            SOURCE,
            correlation_id,
            json!({
                "delegation_id": delegation.delegation_id().as_str(),
                "project_id": project_id.as_str(),
                "from": delegation.from().as_str(),
                "to": delegation.to().as_str(),
                "objective_id": delegation.objective_id().as_str(),
                "task_id": delegation.task_id().as_str(),
            }),
        );
        Ok(self.delegation_view(
            &delegation,
            &self.orchestrator.list(correlation_id)?,
            correlation_id,
        ))
    }

    /// Puts the outcome of each settled delegation in its requester's inbox,
    /// once.
    fn deliver_outcomes(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let log = self.collaboration.load(correlation_id)?;
        let waiting: Vec<&Delegation> = log
            .delegations()
            .iter()
            .filter(|delegation| delegation.notified_at().is_none())
            .collect();
        if waiting.is_empty() {
            return Ok(());
        }
        let objectives = self.orchestrator.list(correlation_id)?;
        let mut failure = None;
        for delegation in waiting {
            let view = self.delegation_view(delegation, &objectives, correlation_id);
            let outcome = match view.state {
                "completed" | "awaiting_approval" => Outcome::Completed {
                    answer: view.answer.as_deref(),
                    awaiting_approval: view.state == "awaiting_approval",
                },
                "failed" => Outcome::Failed {
                    reason: view.reason.as_deref().unwrap_or("it failed"),
                },
                "cancelled" => Outcome::Cancelled {
                    reason: view.reason.as_deref().unwrap_or("it was cancelled"),
                },
                _ => continue,
            };
            if let Err(error) = self.deliver_outcome(delegation, &view, &outcome, correlation_id) {
                failure = Some(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    fn deliver_outcome(
        &self,
        delegation: &Delegation,
        view: &DelegationView,
        outcome: &Outcome<'_>,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let requester_here = self.agents.get(delegation.from(), correlation_id).is_ok();
        if requester_here {
            let body = outcome_text(&view.to_name, delegation, outcome);
            self.post_core_message(
                delegation.project_id(),
                delegation.from(),
                MessageKind::Status,
                body,
                Some(format!("delegation:{}", delegation.delegation_id())),
                delegation.correlation_id(),
            )?;
        }
        let now = self.clock.now();
        let marked = self.change_collaboration(correlation_id, |log| {
            let marked = log.mark_notified(delegation.delegation_id(), now);
            (marked, marked)
        })?;
        if marked {
            self.publish(
                event_types::DELEGATION_FINISHED,
                SOURCE,
                delegation.correlation_id(),
                json!({
                    "delegation_id": delegation.delegation_id().as_str(),
                    "project_id": delegation.project_id().as_str(),
                    "from": delegation.from().as_str(),
                    "to": delegation.to().as_str(),
                    "state": outcome.state(),
                }),
            );
        }
        Ok(())
    }

    /// Wakes every idle, joined Agent of a collaborating project that has
    /// messages waiting and may be woken now; returns how long until the
    /// nearest held wake may go. An Orchestrator has no command to join with:
    /// it is woken without it, and for a status too, since following what its
    /// Workers report is all it does.
    fn wake_idle_agents(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Duration>, CortexError> {
        let log = self.collaboration.load(correlation_id)?;
        if log.enabled_projects().is_empty() {
            return Ok(None);
        }
        let messages = self.messages.load(correlation_id)?;
        let now = self.clock.now();
        let mut next: Option<i64> = None;
        for agent in self.agents.list(correlation_id)? {
            let coordinator = agent.role() == AgentRole::Orchestrator;
            if !log.is_enabled(agent.project_id())
                || agent.state() != AgentState::Ready
                || !(coordinator || self.is_joined(agent.agent_id()))
            {
                continue;
            }
            let waiting = messages.waiting_for(agent.agent_id(), now);
            let Some(newest) = messages.newest_waking_for(agent.agent_id(), now, coordinator)
            else {
                continue;
            };
            let decision = self
                .collaborators
                .roster()
                .wakes
                .decide(agent.agent_id(), newest, now);
            match decision {
                Wake::Covered => {}
                Wake::Held { until, reason } => {
                    let announce = {
                        let mut roster = self.collaborators.roster();
                        roster.held.insert(agent.agent_id().clone(), newest) != Some(newest)
                    };
                    if announce {
                        self.publish(
                            event_types::COLLABORATION_WAKE_HELD,
                            SOURCE,
                            correlation_id,
                            json!({
                                "agent_id": agent.agent_id().as_str(),
                                "project_id": agent.project_id().as_str(),
                                "reason": reason,
                                "until": until.to_rfc3339(),
                            }),
                        );
                    }
                    let wait = until.as_unix_millis() - now.as_unix_millis();
                    next = Some(next.map_or(wait, |soonest| soonest.min(wait)));
                }
                Wake::Now => {
                    let sent = self.run_use_case("collaboration_wake", Access::Write, |cid| {
                        self.deliver_input(agent.agent_id(), &wake_text(waiting), false, None, cid)
                    });
                    match sent {
                        Ok(()) => {
                            {
                                let mut roster = self.collaborators.roster();
                                roster.wakes.record(agent.agent_id(), newest, now);
                                roster.held.remove(agent.agent_id());
                            }
                            self.publish(
                                event_types::COLLABORATION_WOKE,
                                SOURCE,
                                correlation_id,
                                json!({
                                    "agent_id": agent.agent_id().as_str(),
                                    "project_id": agent.project_id().as_str(),
                                    "waiting": waiting,
                                }),
                            );
                        }
                        // It took a turn since the round began: a later round
                        // finds it idle again, and its end wakes the engine.
                        Err(error) if error.code() == "agent.state_conflict" => {}
                        Err(error) => {
                            self.log_collaboration_problem(
                                "collaboration.wake_failed",
                                &agent,
                                &error,
                            );
                        }
                    }
                }
            }
        }
        Ok(next
            .map(|millis| Duration::from_millis(u64::try_from(millis.max(1_000)).unwrap_or(1_000))))
    }
}

/// What a wake says to the Agent: the notice of its inbox, nothing else.
fn wake_text(waiting: usize) -> String {
    inbox_notice(waiting).unwrap_or_default()
}

/// The chain of the delegation `agent` is carrying out, empty when it works
/// for a person or on a Task nobody delegated.
fn chain_carried_by(
    agent: &Agent,
    objectives: &[Objective],
    log: &CollaborationLog,
) -> Vec<AgentId> {
    let Some(execution_id) = agent.current_execution_id() else {
        return Vec::new();
    };
    objectives
        .iter()
        .flat_map(Objective::executions)
        .find(|execution| execution.execution_id() == execution_id)
        .and_then(|execution| log.of_task(execution.task_id()))
        .map(|delegation| delegation.chain().to_vec())
        .unwrap_or_default()
}

struct Settled {
    state: &'static str,
    answer: Option<String>,
    reason: Option<String>,
}

/// Where a delegation stands, from its Task and the attempts of the Task.
fn settle(objective: &Objective, task: &Task) -> Settled {
    let latest = objective
        .executions_of(task.task_id())
        .into_iter()
        .next_back();
    let answer = latest
        .and_then(|execution| execution.result())
        .and_then(|result| result.text.clone())
        .or_else(|| task.result().and_then(|result| result.text.clone()));
    let reason = task
        .cause()
        .map(|cause| cause.message.clone())
        .filter(|message| !message.is_empty());
    let (state, answer, reason) = match task.status() {
        TaskState::Completed => ("completed", answer, None),
        // The attempt ended well and nobody approved it yet (ADR 0020).
        TaskState::Blocked if latest.is_some_and(|execution| execution.result().is_some()) => {
            ("awaiting_approval", answer, None)
        }
        TaskState::Blocked | TaskState::Failed => ("failed", None, reason),
        TaskState::Cancelled => ("cancelled", None, reason),
        TaskState::Running => ("running", None, None),
        _ => ("waiting", None, None),
    };
    Settled {
        state,
        answer,
        reason,
    }
}

fn clip_chars(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

#[cfg(test)]
mod tests;
