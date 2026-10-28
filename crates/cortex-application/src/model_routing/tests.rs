//! Model routing through the real dispatcher (S13.1, ADR 0030), over a fake
//! runtime that switches models like Claude Code and a fake router.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::model_routing::ModelSource;
use cortex_domain::routing::ExclusionCode;
use cortex_domain::settings::CoreSettings;
use cortex_domain::task::TaskState;
use cortex_domain::testing::{
    FakeRoute, FakeRouter, FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns,
    InMemorySettings,
};

use crate::fixture::{Fixture, RUNTIME, Routing, TURN_RUNTIME};
use crate::{Agent, CreateObjectiveRequest, CreateTaskRequest, TaskId, TaskView};

const SWITCHING: &str = "switching-runtime";
const PATIENCE: Duration = Duration::from_secs(5);

fn fixture(automatic: bool, default_model: &str, router: Option<Arc<FakeRouter>>) -> Fixture {
    let settings = Arc::new(InMemorySettings::with(CoreSettings {
        automatic_decisions: automatic,
        default_model: default_model.to_owned(),
    }));
    Fixture::with_routing(
        FakeRuntimeRegistry::with([RUNTIME])
            .with_runtime(FakeRuntime::switching(SWITCHING))
            .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME)),
        Routing { settings, router },
    )
}

fn ready_agent(fixture: &Fixture, runtime_id: &str, turns: FakeTurns) -> Agent {
    fixture.runtimes.fake(runtime_id).set_turns(turns);
    let agent = fixture.agent_on(runtime_id);
    fixture.api.start_agent(agent.agent_id()).unwrap()
}

fn session(fixture: &Fixture, runtime_id: &str) -> Arc<FakeRuntimeSession> {
    fixture.runtimes.fake(runtime_id).sessions()[0].clone()
}

fn task(model: Option<&str>) -> CreateTaskRequest {
    CreateTaskRequest {
        key: "a".to_owned(),
        title: "Task a".to_owned(),
        description: "Do a.".to_owned(),
        task_type: None,
        priority: None,
        depends_on: Vec::new(),
        assigned_agent_id: None,
        requirements: Vec::new(),
        outputs: Vec::new(),
        paths: Vec::new(),
        timeout_secs: None,
        max_retries: None,
        model: model.map(str::to_owned),
    }
}

fn create(fixture: &Fixture, task: CreateTaskRequest) -> TaskId {
    let view = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: fixture.project().project_id().clone(),
            title: "Ship it".to_owned(),
            tasks: vec![task],
        })
        .unwrap();
    view.tasks[0].task.task_id().clone()
}

fn wait_for(fixture: &Fixture, task_id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let view = fixture.api.get_task(task_id).unwrap();
        if done(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "the task never got there: {view:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn completed(fixture: &Fixture, task_id: &TaskId) -> TaskView {
    wait_for(fixture, task_id, |view| {
        view.task.status() == TaskState::Completed
    })
}

/// Runs one Task on a switching Agent and returns it completed.
fn run(fixture: &Fixture, model: Option<&str>) -> TaskView {
    ready_agent(fixture, SWITCHING, FakeTurns::Complete);
    let task_id = create(fixture, task(model));
    completed(fixture, &task_id)
}

#[test]
fn each_router_answer_reaches_the_turn_and_is_recorded_with_its_latency() {
    for (answer, model) in [("Opus", "opus"), ("Sonnet", "sonnet"), ("Haiku", "haiku")] {
        let router = Arc::new(FakeRouter::answering(answer));
        let fixture = fixture(true, "sonnet", Some(router.clone()));

        let view = run(&fixture, None);

        let decision = view.executions[0]
            .model()
            .expect("the decision is recorded");
        assert_eq!(decision.model, model);
        assert_eq!(decision.source, ModelSource::Router);
        assert_eq!(decision.router_answer.as_deref(), Some(answer));
        assert!(decision.router_latency_ms.is_some());
        assert_eq!(decision.fallback, None);
        assert_eq!(
            decision.resolved.as_deref(),
            Some(format!("fake-{model}").as_str())
        );
        // The model was set before the turn, and the turn ran on it.
        let session = session(&fixture, SWITCHING);
        assert_eq!(session.models(), [model]);
        assert_eq!(session.turn_models(), [Some(model.to_owned())]);
        // One call, with only the department question.
        let requests = router.requests();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].as_object().unwrap().len(), 1);
        let instructions = requests[0]["department"]["instructions"].as_str().unwrap();
        assert!(
            instructions.starts_with("Task a\n\nDo a."),
            "{instructions}"
        );
    }
}

#[test]
fn a_malformed_answer_a_failure_and_a_timeout_fall_back_to_the_default_model() {
    for (route, code) in [
        (
            FakeRoute::Answer("Opus, probably".to_owned(), Duration::ZERO),
            "router.invalid_answer",
        ),
        (
            FakeRoute::Answer("GPT-5".to_owned(), Duration::ZERO),
            "router.invalid_answer",
        ),
        (FakeRoute::Fail("router.unavailable"), "router.unavailable"),
        (
            FakeRoute::Answer("Opus".to_owned(), Duration::from_secs(3)),
            "router.timeout",
        ),
    ] {
        let router = Arc::new(FakeRouter::answering("unused"));
        router.set_route(route);
        let fixture = fixture(true, "haiku", Some(router));

        let view = run(&fixture, None);

        let decision = view.executions[0].model().unwrap();
        assert_eq!(decision.model, "haiku", "{code}");
        assert_eq!(decision.source, ModelSource::Fallback);
        assert_eq!(decision.fallback.as_deref(), Some(code));
        assert!(decision.router_latency_ms.is_some());
        assert_eq!(session(&fixture, SWITCHING).models(), ["haiku"]);
    }
}

#[test]
fn without_a_router_the_default_model_runs_with_not_configured() {
    let fixture = fixture(true, "sonnet", None);

    let view = run(&fixture, None);

    let decision = view.executions[0].model().unwrap();
    assert_eq!(decision.model, "sonnet");
    assert_eq!(decision.fallback.as_deref(), Some("router.not_configured"));
    assert_eq!(decision.router_latency_ms, None);
}

#[test]
fn the_task_model_wins_and_the_router_is_never_asked() {
    for automatic in [true, false] {
        let router = Arc::new(FakeRouter::answering("Opus"));
        let fixture = fixture(automatic, "sonnet", Some(router.clone()));

        let view = run(&fixture, Some("haiku"));

        let decision = view.executions[0].model().unwrap();
        assert_eq!(
            (decision.model.as_str(), decision.source),
            ("haiku", ModelSource::Task)
        );
        assert!(router.requests().is_empty());
        assert_eq!(
            session(&fixture, SWITCHING).turn_models(),
            [Some("haiku".to_owned())]
        );
    }
}

#[test]
fn with_automatic_decisions_off_the_default_model_runs_without_asking() {
    let router = Arc::new(FakeRouter::answering("Opus"));
    let fixture = fixture(false, "haiku", Some(router.clone()));

    let view = run(&fixture, None);

    let decision = view.executions[0].model().unwrap();
    assert_eq!(
        (decision.model.as_str(), decision.source),
        ("haiku", ModelSource::Default)
    );
    assert!(router.requests().is_empty());
}

#[test]
fn a_retry_reuses_the_first_decision_without_a_second_router_call() {
    let router = Arc::new(FakeRouter::answering("Opus"));
    let fixture = fixture(true, "sonnet", Some(router.clone()));
    ready_agent(&fixture, SWITCHING, FakeTurns::Fail("boom".to_owned()));
    let task_id = create(&fixture, task(None));

    let failed = wait_for(&fixture, &task_id, |view| {
        view.executions
            .first()
            .is_some_and(|execution| !execution.is_running())
    });
    session(&fixture, SWITCHING).set_turns(FakeTurns::Complete);
    fixture.clock.advance(120_000);
    fixture.api.dispatcher.wake();
    let view = completed(&fixture, &task_id);

    assert_eq!(view.executions.len(), 2);
    let first = failed.executions[0].model().unwrap();
    let second = view.executions[1].model().unwrap();
    assert_eq!(first.source, ModelSource::Router);
    assert_eq!(second.model, "opus");
    assert_eq!(second.source, ModelSource::Router);
    assert_eq!(
        second.reused_from.as_ref(),
        Some(failed.executions[0].execution_id())
    );
    assert_eq!(router.requests().len(), 1, "one router call per Task");
    assert_eq!(session(&fixture, SWITCHING).models(), ["opus", "opus"]);
}

#[test]
fn a_task_that_names_a_model_waits_for_an_agent_whose_runtime_switches_models() {
    let fixture = fixture(
        true,
        "sonnet",
        Some(Arc::new(FakeRouter::answering("Opus"))),
    );
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let task_id = create(&fixture, task(Some("opus")));

    let view = wait_for(&fixture, &task_id, |view| {
        view.waiting
            .as_ref()
            .is_some_and(|waiting| !waiting.excluded.is_empty())
    });
    let exclusion = &view.waiting.unwrap().excluded[0];
    assert_eq!(exclusion.code, ExclusionCode::CapabilityMissing);
    assert_eq!(exclusion.missing, ["model_switching"]);
    assert!(session(&fixture, TURN_RUNTIME).inputs().is_empty());
}

#[test]
fn a_model_no_runtime_switches_to_is_refused_at_creation() {
    let fixture = fixture(true, "sonnet", None);

    let error = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: fixture.project().project_id().clone(),
            title: "Ship it".to_owned(),
            tasks: vec![task(Some("gpt-5"))],
        })
        .unwrap_err();

    assert_eq!(error.code(), "validation.invalid_objective");
}

#[test]
fn a_model_the_runtime_refuses_fails_the_attempt_before_its_turn() {
    let fixture = fixture(false, "sonnet", None);
    ready_agent(&fixture, SWITCHING, FakeTurns::Complete);
    session(&fixture, SWITCHING).fail_model_switch(true);

    let task_id = create(&fixture, task(None));

    let view = wait_for(&fixture, &task_id, |view| {
        view.executions
            .first()
            .is_some_and(|execution| !execution.is_running())
    });
    let attempt = &view.executions[0];
    assert!(attempt.is_failure());
    assert_eq!(attempt.cause().unwrap().code, "runtime.set_model_failed");
    assert_eq!(attempt.model().unwrap().resolved, None);
    assert!(session(&fixture, SWITCHING).inputs().is_empty());
}

#[test]
fn a_runtime_that_does_not_switch_models_keeps_its_own() {
    let router = Arc::new(FakeRouter::answering("Opus"));
    let fixture = fixture(true, "sonnet", Some(router.clone()));
    ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let task_id = create(&fixture, task(None));
    let view = completed(&fixture, &task_id);

    assert_eq!(view.executions[0].model(), None);
    assert!(router.requests().is_empty());
}
