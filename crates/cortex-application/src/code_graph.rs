//! The code graph of each project (WIT-58, ADR 0057). One background thread
//! updates the graphs, one project at a time: a request waits a short debounce
//! (several ends of work in a row make one update), a request for a project
//! that is updating runs once more after it, and nothing ever blocks the
//! command that asked. The status is kept beside each graph, so a restart
//! resumes an update it cut short, and a failed update leaves the previous
//! graph answering. Agents and the planner read the graph through
//! [`CortexApi::ask_code_graph_as`].

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::json;

use cortex_domain::code_graph::{
    CodeGraphPort, GraphQuestion, GraphState, GraphStatus, MAX_QUESTION_CHARS,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::ids::{AgentId, CorrelationId, EventId, ObjectiveId, ProjectId};
use cortex_domain::permission::Action;
use cortex_domain::ports::{IdPort, LogLevel, LogRecord};
use cortex_domain::project::Project;
use cortex_domain::task::ObjectiveStatus;

use crate::agent::project_not_found;
use crate::{CallContext, CortexApi};

const SOURCE: &str = "application.code_graph";
/// Several ends of work in a row make one update.
const DEBOUNCE: Duration = if cfg!(test) {
    Duration::from_millis(30)
} else {
    Duration::from_secs(3)
};

/// A project's graph, as the window and the agents see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeGraphView {
    pub project_id: ProjectId,
    pub status: GraphStatus,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Paused,
    Running,
    Stopped,
}

struct Queue {
    mode: Mode,
    /// Projects waiting for an update: when it is due, and why.
    pending: HashMap<ProjectId, (Instant, String)>,
    /// The project updating now, and the switch that ends its process.
    running: Option<(ProjectId, Arc<AtomicBool>)>,
    /// The statuses read or written since the start.
    statuses: HashMap<ProjectId, GraphStatus>,
    /// Whether the statuses on disk were read for updates cut short.
    recovered: bool,
}

/// The ids of the graph thread's own facts. Not the Core's generator: the
/// thread runs beside every command, and drawing from that generator would
/// change the ids the commands get from one run to the next.
struct GraphIds(AtomicU64);

impl IdPort for GraphIds {
    fn new_id(&self) -> String {
        format!(
            "graph-{}-{}",
            std::process::id(),
            self.0.fetch_add(1, Ordering::Relaxed)
        )
    }
}

pub(crate) struct CodeGraphs {
    port: Arc<dyn CodeGraphPort>,
    ids: GraphIds,
    queue: Mutex<Queue>,
    changed: Condvar,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl CodeGraphs {
    /// Starts the thread, paused until the Core is `READY`.
    pub(crate) fn start(port: Arc<dyn CodeGraphPort>, api: Weak<CortexApi>) -> Arc<Self> {
        let graphs = Arc::new(Self {
            port,
            ids: GraphIds(AtomicU64::new(1)),
            queue: Mutex::new(Queue {
                mode: Mode::Paused,
                pending: HashMap::new(),
                running: None,
                statuses: HashMap::new(),
                recovered: false,
            }),
            changed: Condvar::new(),
            thread: Mutex::new(None),
        });
        let worker = Arc::clone(&graphs);
        // Without a thread no graph updates; everything else works.
        if let Ok(handle) = thread::Builder::new()
            .name("cortex-code-graph".to_owned())
            .spawn(move || worker.run(&api))
        {
            *graphs.thread.lock().unwrap_or_else(PoisonError::into_inner) = Some(handle);
        }
        graphs
    }

    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks for an update of `project_id`; returns at once.
    pub(crate) fn request(&self, project_id: &ProjectId, reason: &str) {
        let mut queue = self.lock();
        if queue.mode == Mode::Stopped {
            return;
        }
        queue
            .pending
            .entry(project_id.clone())
            .or_insert_with(|| (Instant::now() + DEBOUNCE, reason.to_owned()));
        self.changed.notify_all();
    }

    pub(crate) fn resume(&self) {
        let mut queue = self.lock();
        if queue.mode == Mode::Paused {
            queue.mode = Mode::Running;
            self.changed.notify_all();
        }
    }

    /// The Core drains: no new update, and the one running is cancelled (its
    /// process tree ends). What waited is kept as `queued` for the next start.
    pub(crate) fn pause(&self) {
        let mut queue = self.lock();
        if queue.mode == Mode::Running {
            queue.mode = Mode::Paused;
        }
        if let Some((_, cancel)) = &queue.running {
            cancel.store(true, Ordering::SeqCst);
        }
        self.changed.notify_all();
    }

    pub(crate) fn stop(&self, api: &CortexApi) {
        let pending: Vec<ProjectId> = {
            let mut queue = self.lock();
            queue.mode = Mode::Stopped;
            if let Some((_, cancel)) = &queue.running {
                cancel.store(true, Ordering::SeqCst);
            }
            self.changed.notify_all();
            std::mem::take(&mut queue.pending).into_keys().collect()
        };
        let correlation_id = CorrelationId::generate(&self.ids);
        for project_id in pending {
            if let Some(project) = project_of(api, &project_id, &correlation_id) {
                let mut status = self.stored_status(&project);
                status.state = GraphState::Queued;
                status.reason = Some("recovered".to_owned());
                self.save(api, &project, status, &correlation_id);
            }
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

    /// The status of `project`: the one held, else the one on disk, shown
    /// `queued` while an update of it waits its turn.
    pub(crate) fn status_of(&self, project: &Project) -> GraphStatus {
        let held = self.lock().statuses.get(project.project_id()).cloned();
        let stored = held.unwrap_or_else(|| {
            let read = self
                .port
                .read_status(project.root_path())
                .unwrap_or_else(GraphStatus::missing);
            self.lock()
                .statuses
                .entry(project.project_id().clone())
                .or_insert(read)
                .clone()
        });
        self.shown(project.project_id(), stored)
    }

    fn shown(&self, project_id: &ProjectId, mut status: GraphStatus) -> GraphStatus {
        let queue = self.lock();
        let running = queue
            .running
            .as_ref()
            .is_some_and(|(running, _)| running == project_id);
        if let Some((_, reason)) = queue.pending.get(project_id)
            && !running
            && status.state != GraphState::Running
        {
            status.state = GraphState::Queued;
            status.reason = Some(reason.clone());
        }
        status
    }

    /// The status held or stored, without the `queued` of a waiting update.
    fn stored_status(&self, project: &Project) -> GraphStatus {
        if let Some(status) = self.lock().statuses.get(project.project_id()) {
            return status.clone();
        }
        self.port
            .read_status(project.root_path())
            .unwrap_or_else(GraphStatus::missing)
    }

    /// The answer of `project`'s graph to `question`. A project with no
    /// graph yet gets one built in the background (the 2026-12-01 run asked
    /// before any work had ended), and the error says so.
    pub(crate) fn ask(
        &self,
        project: &Project,
        question: &GraphQuestion,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.port
            .ask(project.root_path(), question, correlation_id)
            .map_err(|error| {
                if error.code() != "graph.not_built" {
                    return error;
                }
                self.request(project.project_id(), "first_query");
                CortexError::new(
                    "graph.not_built",
                    ErrorCategory::User,
                    "This project has no code graph yet; Cortex started building it",
                    correlation_id,
                )
                .with_remediation(
                    "Read the files you need meanwhile; check graph_status and ask again once \
                     it is ready (usually a minute).",
                )
            })
    }

    fn save(
        &self,
        api: &CortexApi,
        project: &Project,
        status: GraphStatus,
        correlation_id: &CorrelationId,
    ) {
        self.lock()
            .statuses
            .insert(project.project_id().clone(), status.clone());
        if let Err(error) = self
            .port
            .write_status(project.root_path(), &status, correlation_id)
        {
            api.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    SOURCE,
                    "graph.status_not_saved",
                    correlation_id,
                )
                .field("project_id", project.project_id().as_str())
                .field("code", error.code()),
            );
        }
        api.events.publish(Event {
            event_id: EventId::generate(&self.ids),
            event_type: event_types::GRAPH_STATUS_CHANGED,
            timestamp: api.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload: json!({
                "project_id": project.project_id().as_str(),
                "state": status.state.as_str(),
                "reason": status.reason,
                "nodes": status.nodes,
                "edges": status.edges,
                "error_code": status.error_code,
            }),
        });
    }

    fn run(&self, api: &Weak<CortexApi>) {
        loop {
            let next = {
                let mut queue = self.lock();
                loop {
                    match queue.mode {
                        Mode::Stopped => return,
                        Mode::Paused => {
                            queue = self
                                .changed
                                .wait(queue)
                                .unwrap_or_else(PoisonError::into_inner);
                            continue;
                        }
                        Mode::Running => {}
                    }
                    if !queue.recovered {
                        queue.recovered = true;
                        break None;
                    }
                    let now = Instant::now();
                    let due = queue
                        .pending
                        .iter()
                        .min_by_key(|(_, (due, _))| *due)
                        .map(|(project_id, (due, _))| (project_id.clone(), *due));
                    match due {
                        Some((project_id, due)) if due <= now => {
                            let (_, reason) = queue
                                .pending
                                .remove(&project_id)
                                .expect("the due project is pending");
                            let cancel = Arc::new(AtomicBool::new(false));
                            queue.running = Some((project_id.clone(), Arc::clone(&cancel)));
                            break Some((project_id, reason, cancel));
                        }
                        Some((_, due)) => {
                            queue = self
                                .changed
                                .wait_timeout(queue, due - now)
                                .unwrap_or_else(PoisonError::into_inner)
                                .0;
                        }
                        None => {
                            queue = self
                                .changed
                                .wait(queue)
                                .unwrap_or_else(PoisonError::into_inner);
                        }
                    }
                }
            };
            let Some(api) = api.upgrade() else {
                return;
            };
            match next {
                None => self.recover(&api),
                Some((project_id, reason, cancel)) => {
                    self.update(&api, &project_id, &reason, &cancel);
                    self.lock().running = None;
                    self.changed.notify_all();
                }
            }
        }
    }

    /// At the first start: an update the last run cut short (its status says
    /// `queued` or `running`) is asked for again.
    fn recover(&self, api: &CortexApi) {
        let correlation_id = CorrelationId::generate(&self.ids);
        let Ok(projects) = api.projects.list(&correlation_id) else {
            return;
        };
        for project in projects {
            let status = self.stored_status(&project);
            if matches!(status.state, GraphState::Queued | GraphState::Running) {
                self.request(project.project_id(), "recovered");
            }
        }
    }

    fn update(&self, api: &CortexApi, project_id: &ProjectId, reason: &str, cancel: &AtomicBool) {
        let correlation_id = CorrelationId::generate(&self.ids);
        let Some(project) = project_of(api, project_id, &correlation_id) else {
            return;
        };
        let mut status = self.stored_status(&project);
        status.state = GraphState::Running;
        status.reason = Some(reason.to_owned());
        status.started_at = Some(api.clock.now());
        self.save(api, &project, status.clone(), &correlation_id);
        let started = Instant::now();
        let result = self
            .port
            .update(project.root_path(), cancel, &correlation_id);
        status.duration_ms = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        match result {
            Ok(build) => {
                status.state = GraphState::Ready;
                status.updated_at = Some(api.clock.now());
                // Nothing changed: the counts of the graph left in place stay.
                status.nodes = build.nodes.or(status.nodes);
                status.edges = build.edges.or(status.edges);
                status.corpus_tokens = build.corpus_tokens.or(status.corpus_tokens);
                status.query_tokens = build.query_tokens.or(status.query_tokens);
                status.error_code = None;
                status.error = None;
            }
            Err(error) => {
                status.state = match error.code() {
                    "graph.tool_missing" => GraphState::ToolMissing,
                    // Cut short by the drain: resumed at the next start.
                    "graph.cancelled" => GraphState::Queued,
                    _ => GraphState::Failed,
                };
                if status.state == GraphState::Queued {
                    status.reason = Some("recovered".to_owned());
                } else {
                    status.error_code = Some(error.code().to_owned());
                    status.error = Some(error.message().to_owned());
                }
                api.log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        SOURCE,
                        "graph.update_failed",
                        &correlation_id,
                    )
                    .field("project_id", project_id.as_str())
                    .field("code", error.code()),
                );
            }
        }
        self.save(api, &project, status, &correlation_id);
    }
}

fn project_of(
    api: &CortexApi,
    project_id: &ProjectId,
    correlation_id: &CorrelationId,
) -> Option<Project> {
    api.projects.get(project_id, correlation_id).ok().flatten()
}

/// Asks for an update when work ends: an Objective that reached a final
/// state, or an Agent's Session that closed. Only records the request.
pub(crate) struct GraphTrigger(pub(crate) Weak<CortexApi>);

impl EventSubscriber for GraphTrigger {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        let Some(api) = self.0.upgrade() else {
            return Ok(());
        };
        let text = |field: &str| event.payload.get(field).and_then(|value| value.as_str());
        match event.event_type {
            event_types::TASK_COMPLETED
            | event_types::TASK_FAILED
            | event_types::TASK_CANCELLED => {
                let Some(objective_id) = text("objective_id") else {
                    return Ok(());
                };
                if let Ok(objective) = api.orchestrator.get(
                    &ObjectiveId::from_string(objective_id),
                    &event.correlation_id,
                ) && matches!(
                    objective.status(),
                    ObjectiveStatus::Completed
                        | ObjectiveStatus::Failed
                        | ObjectiveStatus::Cancelled
                ) {
                    api.code_graphs
                        .request(objective.project_id(), "objective_finished");
                }
            }
            event_types::SESSION_CLOSED | event_types::SESSION_LOST => {
                if let Some(agent_id) = text("agent_id")
                    && let Ok(agent) = api
                        .agents
                        .get(&AgentId::from_string(agent_id), &event.correlation_id)
                {
                    api.code_graphs
                        .request(agent.project_id(), "session_closed");
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl CortexApi {
    /// Every project's code graph, as the window shows it.
    pub fn list_code_graphs(&self) -> Result<Vec<CodeGraphView>, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::QueryCodeGraph,
            |correlation_id| {
                Ok(self
                    .projects
                    .list(correlation_id)?
                    .iter()
                    .map(|project| CodeGraphView {
                        project_id: project.project_id().clone(),
                        status: self.code_graphs.status_of(project),
                    })
                    .collect())
            },
        )
    }

    /// A person asks for an update of a project's graph now (after the
    /// debounce); it runs in the background like the automatic ones.
    pub fn refresh_code_graph(&self, project_id: &ProjectId) -> Result<CodeGraphView, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::RefreshCodeGraph,
            |correlation_id| {
                let project = self
                    .projects
                    .get(project_id, correlation_id)?
                    .ok_or_else(|| project_not_found(project_id, correlation_id))?;
                self.code_graphs.request(project_id, "requested");
                Ok(CodeGraphView {
                    project_id: project_id.clone(),
                    status: self.code_graphs.status_of(&project),
                })
            },
        )
    }

    /// The status of a project's graph for `context`: an Agent's own project,
    /// whatever it names.
    pub fn code_graph_status_as(
        &self,
        context: &CallContext,
        project_id: Option<&ProjectId>,
    ) -> Result<CodeGraphView, CortexError> {
        self.run_use_case_as(context, Action::QueryCodeGraph, |correlation_id| {
            let project = self.graph_project(context, project_id, correlation_id)?;
            Ok(CodeGraphView {
                project_id: project.project_id().clone(),
                status: self.code_graphs.status_of(&project),
            })
        })
    }

    /// The answer of a project's graph to `question`, as Graphify writes it:
    /// the part of the graph an agent reads before it changes that part.
    pub fn ask_code_graph_as(
        &self,
        context: &CallContext,
        project_id: Option<&ProjectId>,
        question: GraphQuestion,
    ) -> Result<String, CortexError> {
        self.run_use_case_as(context, Action::QueryCodeGraph, |correlation_id| {
            let asked = match &question {
                GraphQuestion::Query { text, .. } => text,
                GraphQuestion::Explain { name } | GraphQuestion::Affected { name } => name,
            };
            if asked.trim().is_empty() || asked.chars().count() > MAX_QUESTION_CHARS {
                return Err(CortexError::new(
                    "graph.invalid_question",
                    ErrorCategory::User,
                    format!(
                        "A question to the code graph has 1 to {MAX_QUESTION_CHARS} characters"
                    ),
                    correlation_id,
                ));
            }
            let project = self.graph_project(context, project_id, correlation_id)?;
            self.code_graphs.ask(&project, &question, correlation_id)
        })
    }

    /// The project a graph call is about: an Agent's own (another one reads
    /// as not found, SEC-001), else the one named.
    fn graph_project(
        &self,
        context: &CallContext,
        project_id: Option<&ProjectId>,
        correlation_id: &CorrelationId,
    ) -> Result<Project, CortexError> {
        let target = match self.read_scope(context, correlation_id)? {
            Some(own) => {
                if project_id.is_some_and(|named| *named != own) {
                    return Err(project_not_found(
                        project_id.expect("named"),
                        correlation_id,
                    ));
                }
                own
            }
            None => project_id.cloned().ok_or_else(|| {
                CortexError::new(
                    "graph.project_required",
                    ErrorCategory::User,
                    "Name the project whose code graph you ask about",
                    correlation_id,
                )
                .with_remediation("Pass project_id (see list_projects).")
            })?,
        };
        self.projects
            .get(&target, correlation_id)?
            .ok_or_else(|| project_not_found(&target, correlation_id))
    }
}

#[cfg(test)]
mod tests;
