//! The desktop's "guided first task" through the real Core (bootstrap,
//! application, domain) with fake runtimes: the same calls the desktop makes
//! (`create_objective`, `approve_task`, `list_objectives`) on a project made
//! by `create_project`, so with no verification configured (it is read from
//! `config.json` at boot).
//!
//! Not repeated here, already proven end to end by
//! `orchestration.rs::a_restart_requeues_a_running_task_without_duplicating_its_attempt`
//! (a restart while RUNNING) and
//! `tasks_mcp.rs::cancelling_a_running_task_releases_its_busy_agent` (a cancel
//! while RUNNING).

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    Agent, AgentId, AgentState, CortexError, CreateAgentRequest, CreateObjectiveRequest,
    CreateTaskRequest, DecisionKind, Evidence, InteractionMode, ModelSource, ObjectiveStatus,
    Project, ProjectId, RoutingMode, TaskId, TaskState, TaskView,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;

const PLAIN: &str = "turn-runtime";
const SWITCHING: &str = "switching-runtime";
const PATIENCE: Duration = Duration::from_secs(20);

struct Fixture {
    // Dropped before `root`: the Core holds files in it.
    core: RunningCore,
    plain: Arc<FakeRuntime>,
    switching: Arc<FakeRuntime>,
    root: tempfile::TempDir,
}

impl Fixture {
    /// A Core with MCP off and two fake runtimes: one that only runs turns and
    /// one that also switches between `sonnet`, `opus` and `haiku`.
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("Cortex Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        let plain = Arc::new(FakeRuntime::with_turns(PLAIN));
        let switching = Arc::new(FakeRuntime::switching(SWITCHING));
        let (first, second) = (Arc::clone(&plain), Arc::clone(&switching));
        let core = start_with(
            BootOptions {
                data_dir: Some(data_dir),
            },
            move |_| {
                vec![
                    first as Arc<dyn AgentRuntime>,
                    second as Arc<dyn AgentRuntime>,
                ]
            },
        )
        .unwrap();
        Self {
            core,
            plain,
            switching,
            root,
        }
    }

    fn project(&self, name: &str) -> Project {
        let dir = self.root.path().join(name);
        fs::create_dir_all(&dir).unwrap();
        self.core.api().create_project(name, &dir).unwrap()
    }

    /// Created, never started: agents are not started by anything else.
    fn agent(&self, project: &Project, name: &str, runtime: &str) -> Agent {
        self.core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: runtime.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap()
    }

    fn ready_agent(&self, project: &Project, name: &str, runtime: &str) -> Agent {
        let agent = self.agent(project, name, runtime);
        self.core.api().start_agent(agent.agent_id()).unwrap();
        self.wait_agent(agent.agent_id(), AgentState::Ready);
        agent
    }

    fn create(
        &self,
        project_id: &ProjectId,
        tasks: Vec<CreateTaskRequest>,
    ) -> Result<cortex_application::ObjectiveView, CortexError> {
        self.core.api().create_objective(CreateObjectiveRequest {
            project_id: project_id.clone(),
            title: "First task".to_owned(),
            tasks,
        })
    }

    fn wait_for(&self, id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let view = self.core.api().get_task(id).unwrap();
            if done(&view) {
                return view;
            }
            assert!(
                Instant::now() < deadline,
                "the task never got there: {view:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_status(&self, id: &TaskId, status: TaskState) -> TaskView {
        self.wait_for(id, |view| view.task.status() == status)
    }

    fn wait_agent(&self, id: &AgentId, state: AgentState) {
        let deadline = Instant::now() + PATIENCE;
        while self.core.api().get_agent(id).unwrap().state() != state {
            assert!(
                Instant::now() < deadline,
                "the agent never became {state:?}"
            );
            thread::sleep(Duration::from_millis(20));
        }
    }

    fn nothing_stored(&self) {
        assert!(self.core.api().list_objectives().unwrap().is_empty());
    }

    fn finish(self) {
        self.core.shutdown().unwrap();
    }
}

fn task(key: &str, agent: Option<&Agent>, model: Option<&str>) -> CreateTaskRequest {
    CreateTaskRequest {
        model: model.map(str::to_owned),
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: Vec::new(),
        assigned_agent_id: agent.map(|agent| agent.agent_id().clone()),
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs: None,
        max_retries: None,
    }
}

/// A project with no verification: the finished turn is not completion, a
/// person decides, and deciding twice changes nothing.
#[test]
fn an_automatic_first_task_waits_blocked_for_a_person_whose_approval_counts_once() {
    let fixture = Fixture::new();
    let project = fixture.project("Demo");
    let worker = fixture.ready_agent(&project, "Worker", PLAIN);
    let created = fixture
        .create(project.project_id(), vec![task("first", None, None)])
        .unwrap();
    let id = created.tasks[0].task.task_id().clone();

    let blocked = fixture.wait_status(&id, TaskState::Blocked);

    assert_eq!(
        blocked.task.cause().unwrap().code,
        "verification.not_configured"
    );
    assert_eq!(blocked.task.result(), None, "never reported as done");
    assert_eq!(blocked.executions.len(), 1);
    let attempt = &blocked.executions[0];
    assert_eq!(attempt.agent_id(), worker.agent_id());
    let route = &attempt.routing().expect("the decision is recorded").route;
    assert_eq!(route.mode, RoutingMode::Auto);
    assert_eq!(
        route.selected.as_ref().unwrap().agent_id,
        *worker.agent_id(),
        "the one ready agent was selected"
    );
    assert_eq!(attempt.model(), None, "this runtime does not switch models");
    fixture.wait_agent(worker.agent_id(), AgentState::Ready);
    let seen = attempt.execution_id().clone();

    let approved = fixture
        .core
        .api()
        .approve_task(&id, Some(&seen), None)
        .unwrap();

    assert_eq!(approved.task.status(), TaskState::Completed);
    assert!(
        matches!(
            approved.task.result().unwrap().evidence,
            Some(Evidence::HumanApproval { .. })
        ),
        "{:?}",
        approved.task.result()
    );
    assert_eq!(approved.task.decisions().len(), 1);
    let decision = &approved.task.decisions()[0];
    assert_eq!(decision.decision, DecisionKind::Approve);
    assert_eq!(decision.execution_id.as_ref(), Some(&seen));
    assert_eq!(decision.blocked_cause, "verification.not_configured");

    let again = fixture
        .core
        .api()
        .approve_task(&id, Some(&seen), None)
        .unwrap();

    assert_eq!(again, approved, "the same decision is not made twice");
    let listed = fixture.core.api().list_objectives().unwrap();
    assert_eq!(listed[0].status, ObjectiveStatus::Completed);
    assert_eq!(listed[0].tasks[0].task.decisions().len(), 1);
    assert_eq!(listed[0].tasks[0].executions.len(), 1, "one attempt");
    fixture.finish();
}

/// The Task names an agent and a model: manual routing, and the model it
/// asked for reaches the runtime, recorded as the Task's own choice.
#[test]
fn a_task_pinned_to_an_agent_and_a_model_runs_on_both_and_records_who_chose() {
    let fixture = Fixture::new();
    let project = fixture.project("Demo");
    let pinned = fixture.ready_agent(&project, "Pinned", SWITCHING);
    let created = fixture
        .create(
            project.project_id(),
            vec![task("first", Some(&pinned), Some("opus"))],
        )
        .unwrap();
    let id = created.tasks[0].task.task_id().clone();
    assert_eq!(created.tasks[0].task.model(), Some("opus"));

    let blocked = fixture.wait_status(&id, TaskState::Blocked);

    let [attempt] = &blocked.executions[..] else {
        panic!("one attempt: {blocked:?}");
    };
    assert_eq!(attempt.agent_id(), pinned.agent_id());
    let route = &attempt.routing().expect("the decision is recorded").route;
    assert_eq!(route.mode, RoutingMode::Manual);
    assert_eq!(
        route.selected.as_ref().unwrap().agent_id,
        *pinned.agent_id()
    );
    let model = attempt.model().expect("a switching runtime records one");
    assert_eq!(model.model, "opus");
    assert_eq!(model.source, ModelSource::Task);
    assert_eq!(model.fallback, None);
    assert_eq!(
        model.resolved.as_deref(),
        Some("fake-opus"),
        "the runtime said what it switched to"
    );
    fixture.finish();
}

#[test]
fn a_model_no_runtime_offers_is_refused_at_create_and_nothing_is_stored() {
    let fixture = Fixture::new();
    let project = fixture.project("Demo");
    let pinned = fixture.ready_agent(&project, "Pinned", SWITCHING);

    let error = fixture
        .create(
            project.project_id(),
            vec![task("first", Some(&pinned), Some("gpt-9"))],
        )
        .unwrap_err();

    assert_eq!(error.code(), "validation.invalid_objective");
    assert!(error.message().contains("gpt-9"), "{}", error.message());
    fixture.nothing_stored();
    assert!(
        fixture.switching.sessions()[0].inputs().is_empty(),
        "nothing was sent to the agent"
    );
    fixture.finish();
}

#[test]
fn an_invalid_configuration_is_refused_before_dispatch_and_creates_nothing() {
    let fixture = Fixture::new();
    let demo = fixture.project("Demo");
    let other = fixture.project("Other");
    fixture.ready_agent(&demo, "Worker", PLAIN);
    let foreign = fixture.ready_agent(&other, "Foreign", PLAIN);
    let mut ghost = task("first", None, None);
    ghost.assigned_agent_id = Some(AgentId::from_string("no-such-agent"));
    let cases = [
        (
            ProjectId::from_string("no-such-project"),
            task("first", None, None),
            "project.not_found",
        ),
        (demo.project_id().clone(), ghost, "agent.not_found"),
        (
            demo.project_id().clone(),
            task("first", Some(&foreign), None),
            "task.agent_not_eligible",
        ),
    ];

    for (project_id, request, code) in cases {
        let error = fixture.create(&project_id, vec![request]).unwrap_err();

        assert_eq!(error.code(), code, "{}", error.message());
        fixture.nothing_stored();
    }
    for session in fixture.plain.sessions() {
        assert!(session.inputs().is_empty(), "nothing was sent to an agent");
    }
    fixture.finish();
}

/// Agents are never started on their own: the pinned Task waits for its
/// agent, however free another one is, and runs on it once it starts.
#[test]
fn a_task_pinned_to_a_stopped_agent_waits_while_another_agent_stays_free() {
    let fixture = Fixture::new();
    let project = fixture.project("Demo");
    let pinned = fixture.agent(&project, "Pinned", PLAIN);
    let spare = fixture.ready_agent(&project, "Spare", PLAIN);
    let created = fixture
        .create(
            project.project_id(),
            vec![
                task("pinned", Some(&pinned), None),
                task("free", None, None),
            ],
        )
        .unwrap();
    let (waiting_id, free_id) = (
        created.tasks[0].task.task_id().clone(),
        created.tasks[1].task.task_id().clone(),
    );

    // The spare took the other Task: the dispatcher has seen both by now.
    let free = fixture.wait_status(&free_id, TaskState::Blocked);
    assert_eq!(free.executions[0].agent_id(), spare.agent_id());

    let waiting = fixture.core.api().get_task(&waiting_id).unwrap();
    assert!(
        matches!(waiting.task.status(), TaskState::Created | TaskState::Ready),
        "{:?}",
        waiting.task.status()
    );
    assert_eq!(
        waiting.waiting.as_ref().unwrap().code,
        "waiting.agent_unavailable"
    );
    assert!(waiting.executions.is_empty(), "no attempt");
    assert_eq!(
        fixture
            .core
            .api()
            .get_agent(pinned.agent_id())
            .unwrap()
            .state(),
        AgentState::Created,
        "nothing started it"
    );

    fixture.core.api().start_agent(pinned.agent_id()).unwrap();
    let ran = fixture.wait_status(&waiting_id, TaskState::Blocked);

    assert_eq!(ran.executions.len(), 1);
    assert_eq!(ran.executions[0].agent_id(), pinned.agent_id());
    assert_eq!(
        ran.executions[0].routing().unwrap().route.mode,
        RoutingMode::Manual
    );
    fixture.finish();
}
