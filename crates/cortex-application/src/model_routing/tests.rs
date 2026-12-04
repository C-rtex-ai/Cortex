//! Model routing through the real dispatcher (S13.1, ADR 0030), over a fake
//! runtime that switches models like Claude Code and a fake router.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::event::event_types;
use cortex_domain::model_routing::ModelSource;
use cortex_domain::routing::{ExclusionCode, SelectionCode};
use cortex_domain::settings::CoreSettings;
use cortex_domain::task::TaskState;
use cortex_domain::testing::{
    FakeRoute, FakeRouter, FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns,
    InMemorySettings,
};

use crate::fixture::{Fixture, ORCHESTRATOR_RUNTIME, RUNTIME, Routing, TURN_RUNTIME};
use crate::{
    Agent, CallContext, CreateObjectiveRequest, CreateTaskRequest, ReadMessagesRequest, TaskId,
    TaskView,
};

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

/// A fixture whose project has a coordinator (an Orchestrator-role Agent) to
/// hear of every failed turn (WIT-58).
fn coordinated() -> (Fixture, Agent) {
    let settings = Arc::new(InMemorySettings::with(CoreSettings {
        automatic_decisions: false,
        default_model: "sonnet".to_owned(),
    }));
    let fixture = Fixture::with_routing(
        FakeRuntimeRegistry::with([RUNTIME])
            .with_runtime(FakeRuntime::switching(SWITCHING))
            .with_runtime(FakeRuntime::with_turns(TURN_RUNTIME))
            .with_runtime(FakeRuntime::orchestrating(ORCHESTRATOR_RUNTIME)),
        Routing {
            settings,
            router: None,
        },
    );
    let coordinator = fixture.orchestrator();
    (fixture, coordinator)
}

fn error_reports(fixture: &Fixture) -> Vec<serde_json::Value> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == event_types::AGENT_ERROR_REPORTED)
        .map(|event| event.payload)
        .collect()
}

fn notices_for(fixture: &Fixture, reader: &Agent) -> Vec<String> {
    fixture
        .api
        .read_messages_as(
            &CallContext::DESKTOP,
            ReadMessagesRequest {
                project_id: None,
                objective_id: None,
                after: None,
            },
        )
        .unwrap()
        .messages
        .into_iter()
        .filter(|message| message.reader() == reader.agent_id())
        .map(|message| message.body().to_owned())
        .collect()
}

#[test]
fn a_limit_switches_the_model_then_the_runtime_and_the_coordinator_hears_of_each() {
    let (fixture, coordinator) = coordinated();
    let limited = ready_agent(
        &fixture,
        SWITCHING,
        FakeTurns::Fail(
            "API Error: 429 {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}"
                .to_owned(),
        ),
    );
    let other = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    let task_id = create(&fixture, task(None));
    let view = completed(&fixture, &task_id);

    // sonnet, then the runtime's other models in the same Session, never
    // one that failed; with none left, an Agent of another runtime.
    assert_eq!(view.executions.len(), 4, "{view:?}");
    let models: Vec<_> = view.executions[..3]
        .iter()
        .map(|execution| {
            let decision = execution.model().unwrap();
            (decision.model.as_str(), decision.source)
        })
        .collect();
    assert_eq!(
        models,
        [
            ("sonnet", ModelSource::Default),
            ("opus", ModelSource::Failover),
            ("haiku", ModelSource::Failover),
        ]
    );
    for execution in &view.executions[..3] {
        assert_eq!(execution.agent_id(), limited.agent_id());
        assert_eq!(execution.cause().unwrap().code, "runtime.rate_limited");
    }
    assert_eq!(
        view.executions[1].routing().unwrap().route.selected_by,
        Some(SelectionCode::FallbackModel)
    );
    assert_eq!(
        session(&fixture, SWITCHING).turn_models(),
        [
            Some("sonnet".to_owned()),
            Some("opus".to_owned()),
            Some("haiku".to_owned())
        ]
    );
    assert_eq!(view.executions[3].agent_id(), other.agent_id());
    // The work done so far is not discarded: the next Agent is told.
    let inputs = session(&fixture, TURN_RUNTIME).inputs();
    assert!(
        inputs
            .iter()
            .any(|input| input.contains("The previous attempt (3")),
        "{inputs:?}"
    );

    // Every failure reached the UI and the coordinator at once.
    let reports = error_reports(&fixture);
    let recoveries: Vec<_> = reports
        .iter()
        .map(|report| report["recovery"].as_str().unwrap())
        .collect();
    assert_eq!(
        recoveries,
        ["switch_model", "switch_model", "other_runtime"]
    );
    assert_eq!(reports[0]["error_kind"], "rate_limited");
    assert_eq!(reports[0]["http_status"], 429);
    assert_eq!(reports[0]["provider_code"], "rate_limit_error");
    assert_eq!(reports[0]["model"], "sonnet");
    assert_eq!(reports[0]["next_model"], "opus");
    assert_eq!(reports[0]["task_id"], task_id.as_str());
    assert_eq!(reports[0]["agent_id"], limited.agent_id().as_str());
    assert!(reports[0]["occurred_at"].is_string());
    let notices = notices_for(&fixture, &coordinator);
    assert_eq!(notices.len(), 3, "{notices:?}");
    assert!(notices[0].contains("rate_limited (HTTP 429), model sonnet"));
}

/// The 2026-12-01 run: the account's 5-hour limit holds for every model of
/// the runtime. No other model is tried; with no agent of another runtime
/// the task waits READY (never failed, never retried on the same runtime),
/// and the first agent of another runtime takes it.
#[test]
fn an_account_limit_waits_for_another_runtime_and_runs_there_once_it_exists() {
    let (fixture, coordinator) = coordinated();
    ready_agent(
        &fixture,
        SWITCHING,
        FakeTurns::Fail("You've hit your 5-hour limit · resets 9pm (America/Sao_Paulo)".to_owned()),
    );

    let task_id = create(&fixture, task(None));
    let waiting = wait_for(&fixture, &task_id, |view| {
        view.executions.len() == 1
            && !view.executions[0].is_running()
            && view.task.status() == TaskState::Ready
    });

    assert_eq!(
        waiting.executions[0].cause().unwrap().code,
        "runtime.usage_limit"
    );
    let avoided = &waiting.task.fallback().unwrap().avoid_runtimes;
    assert_eq!(avoided.len(), 1);
    assert_eq!(avoided[0].as_str(), SWITCHING);
    let reports = error_reports(&fixture);
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0]["error_kind"], "usage_limit");
    assert_eq!(reports[0]["recovery"], "await_runtime");
    assert!(
        reports[0]["note"]
            .as_str()
            .unwrap()
            .contains("no agent of another runtime")
    );
    let notices = notices_for(&fixture, &coordinator);
    assert!(notices[0].contains("The task waits"), "{notices:?}");
    // Still one attempt: the limited runtime is not tried again.
    thread::sleep(Duration::from_millis(100));
    assert_eq!(fixture.api.get_task(&task_id).unwrap().executions.len(), 1);

    let other = ready_agent(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let done = completed(&fixture, &task_id);
    assert_eq!(done.executions.len(), 2);
    assert_eq!(done.executions[1].agent_id(), other.agent_id());
}

/// A model the account cannot use ("requires usage credits") is never tried
/// again in the task: the next model of the same runtime runs instead.
#[test]
fn a_model_the_account_cannot_use_is_left_for_the_next_model() {
    let (fixture, _coordinator) = coordinated();
    ready_agent(
        &fixture,
        SWITCHING,
        FakeTurns::Fail(
            "Fable 5.2 requires usage credits. Switch to another model, or manage usage \
             credits, to continue."
                .to_owned(),
        ),
    );

    let task_id = create(&fixture, task(None));
    let view = wait_for(&fixture, &task_id, |view| {
        view.executions.len() >= 2 && !view.executions[1].is_running()
    });

    let models: Vec<&str> = view
        .executions
        .iter()
        .take(2)
        .map(|execution| execution.model().unwrap().model.as_str())
        .collect();
    assert_eq!(models, ["sonnet", "opus"]);
    assert_eq!(
        view.executions[0].cause().unwrap().code,
        "runtime.model_unavailable"
    );
}
