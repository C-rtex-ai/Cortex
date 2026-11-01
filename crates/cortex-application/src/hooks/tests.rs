//! The Hooks Engine over the real Core components (Event Bus delivery, Agent
//! Manager, Session registry, Orchestrator, dispatcher) and the fake runtime.
//! The worker runs on its own thread, so the tests wait for the `hook.*`
//! events, then give it a moment to show that nothing more comes.

use std::collections::BTreeMap;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::agent::InteractionMode;
use cortex_domain::lifecycle::{AgentState, CorePhase};
use cortex_domain::task::TaskState;
use cortex_domain::testing::{FakeTurns, SequentialIds};

use super::*;
use crate::fixture::{Fixture, PROCESS_LIMIT, RUNTIME, TURN_RUNTIME};
use crate::{CreateAgentRequest, ObjectiveView};

const PATIENCE: Duration = Duration::from_secs(5);
/// How long a test waits to see that no further hook event comes.
const SETTLE: Duration = Duration::from_millis(200);

fn fixture(hooks: Value) -> Fixture {
    Fixture::with_policies(&json!({ "hooks": hooks }), &json!({}), PROCESS_LIMIT)
}

fn notify(name: &str, trigger: &str, order: i32) -> Value {
    json!({
        "name": name, "scope": "global", "trigger": trigger, "order": order,
        "action": { "type": "notify", "message": format!("{name} ran") }
    })
}

fn send(name: &str, trigger: &str, order: i32, agent_id: &str) -> Value {
    json!({
        "name": name, "scope": "global", "trigger": trigger, "order": order,
        "action": { "type": "send_message", "agent_id": agent_id, "text": "hello" }
    })
}

fn hook_events(fixture: &Fixture) -> Vec<Event> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type.starts_with("hook."))
        .collect()
}

/// Waits for exactly `count` `hook.*` events.
fn wait_hook_events(fixture: &Fixture, count: usize) -> Vec<Event> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let events = hook_events(fixture);
        if events.len() >= count {
            thread::sleep(SETTLE);
            let events = hook_events(fixture);
            assert_eq!(events.len(), count, "{:#?}", summary(&events));
            return events;
        }
        assert!(
            Instant::now() < deadline,
            "only {} hook events: {:#?}",
            events.len(),
            summary(&events)
        );
        thread::sleep(Duration::from_millis(5));
    }
}

/// `(event type, hook, code)` of each `hook.*` event.
fn summary(events: &[Event]) -> Vec<(String, String, String)> {
    events
        .iter()
        .map(|event| {
            let text = |field: &str| event.payload[field].as_str().unwrap_or("").to_owned();
            (event.event_type.to_owned(), text("hook"), text("code"))
        })
        .collect()
}

fn executed(hook: &str) -> (String, String, String) {
    ("hook.executed".to_owned(), hook.to_owned(), String::new())
}

fn failed(hook: &str, code: &str) -> (String, String, String) {
    ("hook.failed".to_owned(), hook.to_owned(), code.to_owned())
}

/// The id of the first Agent created on a fresh fixture: ids are sequential,
/// so a fixture built the same way gives it to its first Agent too.
fn first_agent_id(runtime_id: &str) -> String {
    Fixture::new()
        .agent_on(runtime_id)
        .agent_id()
        .as_str()
        .to_owned()
}

fn ready_agent(fixture: &Fixture, runtime_id: &str) -> crate::Agent {
    fixture
        .runtimes
        .fake(runtime_id)
        .set_turns(FakeTurns::Complete);
    let agent = fixture.agent_on(runtime_id);
    fixture.api.start_agent(agent.agent_id()).unwrap()
}

fn objective(fixture: &Fixture, task_type: &str) -> ObjectiveView {
    let project_id = fixture.api.list_projects().unwrap()[0].project_id().clone();
    fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id,
            title: "Ship it".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: format!("A {task_type} task"),
                description: String::new(),
                task_type: Some(task_type.to_owned()),
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: None,
            }],
        })
        .unwrap()
}

fn wait_tasks_completed(fixture: &Fixture, count: usize) -> Vec<Task> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let tasks: Vec<Task> = fixture
            .api
            .list_objectives()
            .unwrap()
            .into_iter()
            .flat_map(|view| view.tasks.into_iter().map(|task| task.task))
            .collect();
        let completed = tasks
            .iter()
            .filter(|task| task.status() == TaskState::Completed)
            .count();
        if completed >= count {
            return tasks;
        }
        assert!(
            Instant::now() < deadline,
            "{completed} of {count} tasks completed"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn hooks_of_one_trigger_run_in_their_order_with_a_stable_tie_break() {
    let fixture = fixture(json!([
        notify("zeta", "agent.created", 1),
        notify("alpha", "agent.created", 1),
        notify("late", "agent.created", 9),
        notify("first", "agent.created", -2),
        notify("on-ready", "agent.ready", 0)
    ]));

    fixture.agent_on(RUNTIME);

    let events = wait_hook_events(&fixture, 4);
    assert_eq!(
        summary(&events),
        [
            executed("first"),
            executed("alpha"),
            executed("zeta"),
            executed("late")
        ]
    );
    let created = fixture
        .bus
        .published()
        .into_iter()
        .find(|event| event.event_type == "agent.created")
        .unwrap();
    for event in &events {
        assert_eq!(event.source, "HooksEngine");
        assert_eq!(event.correlation_id, created.correlation_id);
        assert_eq!(event.payload["trigger"], "agent.created");
        assert_eq!(event.payload["trigger_event_id"], created.event_id.as_str());
        assert_eq!(event.payload["action"], "notify");
        assert_eq!(event.payload["outcome"], "executed");
        assert!(event.payload["duration_ms"].is_u64());
        let hook = event.payload["hook"].as_str().unwrap();
        assert_eq!(event.payload["message"], format!("{hook} ran"));
        assert_eq!(
            event.payload["origin"],
            json!({ "hooks": [hook], "depth": 1 })
        );
    }
    let notified: Vec<_> = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "hook.notification")
        .collect();
    assert_eq!(notified.len(), 4);
}

#[test]
fn a_filter_a_scope_or_a_disabled_flag_keeps_a_hook_from_running() {
    let fixture = fixture(json!([
        { "name": "turn-only", "scope": "global", "trigger": "agent.created",
          "filter": { "runtime_id": TURN_RUNTIME },
          "action": { "type": "notify", "message": "a turn agent" } },
        { "name": "off", "scope": "global", "enabled": false, "trigger": "agent.created",
          "action": { "type": "notify", "message": "never" } },
        { "name": "elsewhere", "scope": { "project": "another-project" }, "trigger": "agent.created",
          "action": { "type": "notify", "message": "never" } },
        notify("everyone", "agent.created", 0)
    ]));

    fixture.agent_on(RUNTIME);
    assert_eq!(
        summary(&wait_hook_events(&fixture, 1)),
        [executed("everyone")]
    );

    fixture.bus.clear();
    fixture.agent_on(TURN_RUNTIME);
    assert_eq!(
        summary(&wait_hook_events(&fixture, 2)),
        [executed("everyone"), executed("turn-only")]
    );
}

#[test]
fn a_filter_selects_on_the_typed_facts_of_a_task() {
    let fixture = fixture(json!([
        { "name": "tests-done", "scope": "global", "trigger": "task.completed",
          "filter": { "task_type": "test", "runtime_id": TURN_RUNTIME },
          "action": { "type": "notify", "message": "a test task completed" } }
    ]));
    ready_agent(&fixture, TURN_RUNTIME);

    objective(&fixture, "implementation");
    let test = objective(&fixture, "test");
    wait_tasks_completed(&fixture, 2);

    let events = wait_hook_events(&fixture, 1);
    assert_eq!(summary(&events), [executed("tests-done")]);
    let completed = fixture
        .bus
        .published()
        .into_iter()
        .find(|event| {
            event.event_type == "task.completed"
                && event.payload["task_id"] == test.tasks[0].task.task_id().as_str()
        })
        .unwrap();
    assert_eq!(
        events[0].payload["trigger_event_id"],
        completed.event_id.as_str()
    );
}

#[test]
fn a_failing_or_panicking_action_never_stops_the_next_hooks_nor_the_publisher() {
    let target = first_agent_id(TURN_RUNTIME);
    let fixture = fixture(json!([
        send("a-missing", "agent.ready", 1, "nobody"),
        send("b-panics", "agent.ready", 2, &target),
        notify("c-after", "agent.ready", 3)
    ]));
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_sends(Duration::ZERO, true);
    let agent = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(agent.agent_id().as_str(), target);

    let started = fixture.api.start_agent(agent.agent_id()).unwrap();

    assert_eq!(
        started.state(),
        AgentState::Ready,
        "the publisher is untouched"
    );
    let events = wait_hook_events(&fixture, 3);
    assert_eq!(
        summary(&events),
        [
            failed("a-missing", "hook.action_failed"),
            failed("b-panics", "hook.panicked"),
            executed("c-after"),
        ]
    );
    assert!(
        events[0].payload["message"]
            .as_str()
            .unwrap()
            .starts_with("agent.not_found")
    );
    assert_eq!(events[0].payload["outcome_unknown"], false);
    let hook_failures: Vec<_> = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "hook.failed")
        .collect();
    assert_eq!(hook_failures.len(), 2);
}

#[test]
fn an_action_past_its_timeout_is_recorded_with_an_unknown_outcome_and_the_next_hook_runs() {
    let target = first_agent_id(TURN_RUNTIME);
    let fixture = fixture(json!([
        { "name": "slow", "scope": "global", "trigger": "agent.ready", "timeout_ms": 100,
          "action": { "type": "send_message", "agent_id": target, "text": "hello" } },
        notify("next", "agent.ready", 1)
    ]));
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_sends(Duration::from_millis(700), false);
    let agent = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(agent.agent_id().as_str(), target);

    let begun = Instant::now();
    fixture.api.start_agent(agent.agent_id()).unwrap();
    assert!(
        begun.elapsed() < Duration::from_millis(500),
        "the start never waits for a hook"
    );

    let events = wait_hook_events(&fixture, 2);
    assert_eq!(
        summary(&events),
        [failed("slow", "hook.timeout"), executed("next")]
    );
    assert_eq!(events[0].payload["outcome_unknown"], true);
    let deadline = Instant::now() + PATIENCE;
    while !fixture
        .log
        .records()
        .iter()
        .any(|record| record.event == "hook.late_outcome")
    {
        assert!(
            Instant::now() < deadline,
            "the late outcome was never logged"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let session = fixture.runtimes.fake(TURN_RUNTIME).sessions()[0].clone();
    assert_eq!(
        session.inputs(),
        ["hello"],
        "an action that timed out is not undone: its outcome was only unknown"
    );
}

#[test]
fn a_hook_whose_task_completes_is_not_triggered_again_by_it() {
    let fixture = fixture(json!([
        { "name": "again", "scope": "global", "trigger": "task.completed",
          "action": { "type": "create_task", "title": "Follow up", "task_type": "review" } }
    ]));
    ready_agent(&fixture, TURN_RUNTIME);

    objective(&fixture, "implementation");
    let tasks = wait_tasks_completed(&fixture, 2);

    let events = wait_hook_events(&fixture, 2);
    assert_eq!(
        summary(&events),
        [executed("again"), failed("again", "hook.recursion_blocked")]
    );
    assert_eq!(
        events[0].payload["origin"],
        json!({ "hooks": ["again"], "depth": 1 })
    );
    assert_eq!(
        events[1].payload["origin"],
        json!({ "hooks": ["again"], "depth": 1 }),
        "a refused hook names the chain that caused the event"
    );
    assert_eq!(fixture.api.list_objectives().unwrap().len(), 2, "no loop");
    let follow_up = tasks
        .iter()
        .find(|task| task.title() == "Follow up")
        .unwrap();
    assert_eq!(follow_up.origin().unwrap().hooks(), ["again"]);
    assert_eq!(events[0].payload["task_id"], follow_up.task_id().as_str());
    let marked = fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| {
            event.event_type.starts_with("task.")
                && event.payload["task_id"] == follow_up.task_id().as_str()
        })
        .all(|event| event.payload["hook_origin"]["hooks"] == json!(["again"]));
    assert!(marked, "every event of the hook's task carries its origin");
}

#[test]
fn a_hook_on_agent_ready_is_not_triggered_again_by_the_release_after_its_own_task() {
    let fixture = fixture(json!([
        { "name": "keep-busy", "scope": "global", "trigger": "agent.ready",
          "action": { "type": "create_task", "title": "Work" } }
    ]));

    ready_agent(&fixture, TURN_RUNTIME);
    wait_tasks_completed(&fixture, 1);

    assert_eq!(
        summary(&wait_hook_events(&fixture, 2)),
        [
            executed("keep-busy"),
            failed("keep-busy", "hook.recursion_blocked")
        ]
    );
    assert_eq!(fixture.api.list_objectives().unwrap().len(), 1);
}

#[test]
fn a_chain_of_distinct_hooks_stops_at_the_maximum_depth() {
    let link = |name: &str, on: &str, creates: &str| {
        json!({
            "name": name, "scope": "global", "trigger": "task.completed",
            "filter": { "task_type": on },
            "action": { "type": "create_task", "title": format!("{creates} by {name}"),
                        "task_type": creates }
        })
    };
    let fixture = fixture(json!([
        link("a", "implementation", "test"),
        link("b", "test", "review"),
        link("c", "review", "analysis"),
        link("d", "analysis", "integration")
    ]));
    ready_agent(&fixture, TURN_RUNTIME);

    objective(&fixture, "implementation");
    let tasks = wait_tasks_completed(&fixture, 4);

    assert_eq!(
        summary(&wait_hook_events(&fixture, 4)),
        [
            executed("a"),
            executed("b"),
            executed("c"),
            failed("d", "hook.depth_exceeded"),
        ]
    );
    assert_eq!(fixture.api.list_objectives().unwrap().len(), 4);
    let deepest = tasks
        .iter()
        .find(|task| task.title() == "analysis by c")
        .unwrap();
    assert_eq!(deepest.origin().unwrap().hooks(), ["a", "b", "c"]);
}

#[test]
fn a_full_queue_and_too_many_abandoned_actions_drop_work_without_blocking_anyone() {
    let target = first_agent_id(TURN_RUNTIME);
    let fixture = fixture(json!([
        { "name": "slow", "scope": "global", "trigger": "agent.created", "timeout_ms": 100,
          "action": { "type": "send_message", "agent_id": target, "text": "hello" } }
    ]));
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_sends(Duration::from_secs(2), false);
    let agent = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(agent.agent_id().as_str(), target);
    fixture.api.start_agent(agent.agent_id()).unwrap();
    let project_id = fixture.api.list_projects().unwrap()[0].project_id().clone();

    let begun = Instant::now();
    for index in 0..(MAX_QUEUED + 8) {
        fixture
            .api
            .create_agent(CreateAgentRequest {
                display_name: format!("Agent {index}"),
                project_id: project_id.clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
    }
    assert!(
        begun.elapsed() < Duration::from_secs(1),
        "the publisher never waits"
    );

    // The first event (agent.created of the target) and the 72 others: the
    // queue holds 64, the rest are dropped at once.
    let events = wait_hook_events(&fixture, MAX_QUEUED + 9);
    let codes: Vec<String> = summary(&events)
        .into_iter()
        .map(|(_, _, code)| code)
        .collect();
    let count = |code: &str| codes.iter().filter(|found| *found == code).count();
    assert!(count("hook.queue_full") >= 1, "{codes:?}");
    assert_eq!(count("hook.timeout"), MAX_ABANDONED, "{codes:?}");
    assert!(count("hook.saturated") >= 1, "{codes:?}");
    let dropped = events
        .iter()
        .find(|event| event.payload["code"] == "hook.queue_full")
        .unwrap();
    assert_eq!(dropped.payload["hook"], Value::Null);
}

#[test]
fn a_hook_caller_may_read_but_never_control_a_process_nor_create_an_agent() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(RUNTIME);
    let context = CallContext::hook(HookOrigin::new(vec!["on-done".to_owned()]));

    assert_eq!(fixture.api.list_agents_as(&context).unwrap().len(), 1);
    for refused in [
        fixture.api.start_agent_as(&context, agent.agent_id()),
        fixture.api.stop_agent_as(&context, agent.agent_id()),
        fixture.api.interrupt_agent_as(&context, agent.agent_id()),
    ] {
        assert_eq!(refused.unwrap_err().code(), "permission.denied");
    }
    let created = fixture.api.create_agent_as(
        &context,
        CreateAgentRequest {
            display_name: "Spawned".to_owned(),
            project_id: agent.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        },
    );
    assert_eq!(created.unwrap_err().code(), "permission.denied");
    assert_eq!(
        fixture.api.get_agent(agent.agent_id()).unwrap().state(),
        AgentState::Created
    );
    let denial = fixture.log.failures().pop().unwrap();
    let field = |name: &str| {
        denial
            .fields
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| format!("{value:?}"))
            .unwrap_or_default()
    };
    assert!(field("origin").contains("hook"));
    assert!(field("caller").contains("hook:on-done"));
}

#[test]
fn events_published_while_the_core_is_not_ready_trigger_no_hook() {
    let fixture = fixture(json!([notify("created", "agent.created", 0)]));
    let shutdown = CorrelationId::generate(&SequentialIds::new("shutdown"));
    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    fixture.bus.clear();

    fixture
        .agents
        .create(
            cortex_domain::agent::AgentDraft {
                display_name: cortex_domain::name::DisplayName::parse("Late", "name", &shutdown)
                    .unwrap(),
                project_id: ProjectId::from_string("project"),
                runtime_id: RuntimeId::try_from(RUNTIME.to_owned()).unwrap(),
                config: cortex_domain::agent::AgentConfig::default(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            },
            &shutdown,
        )
        .unwrap();
    thread::sleep(SETTLE);

    assert!(hook_events(&fixture).is_empty());
    let begun = Instant::now();
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(2),
        "the worker ends at once"
    );
}

#[test]
fn the_facts_of_a_task_event_come_from_the_attempt_it_names() {
    use cortex_domain::ids::SessionId;
    use cortex_domain::task::{AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass};

    let fixture = Fixture::new();
    // No round of the dispatcher may reconcile the hand-made attempts.
    fixture.api.dispatcher.pause();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    let created = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Retry".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Flaky".to_owned(),
                description: String::new(),
                task_type: Some("test".to_owned()),
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: Some(2),
            }],
        })
        .unwrap();
    let task_id = created.tasks[0].task.task_id().clone();
    let correlation_id = CorrelationId::generate(&SequentialIds::new("test"));
    let start = |execution: &str, agent: &str, runtime: &str| AttemptStart {
        execution_id: ExecutionId::from_string(execution),
        agent_id: AgentId::from_string(agent),
        runtime_id: RuntimeId::try_from(runtime.to_owned()).unwrap(),
        session_id: SessionId::from_string("session"),
        process_refs: Vec::new(),
        routing: None,
    };
    let orchestrator = &fixture.api.orchestrator;
    orchestrator
        .start_attempt(&task_id, start("e1", "a1", TURN_RUNTIME), &correlation_id)
        .unwrap()
        .unwrap();
    orchestrator
        .finish_attempt(
            &ExecutionId::from_string("e1"),
            AttemptEnd {
                outcome: AttemptOutcome::Crashed,
                cause: Some(Cause::new("agent.crashed", "it died")),
                failure_class: Some(FailureClass::Retryable),
                result: None,
            },
            &correlation_id,
        )
        .unwrap();
    fixture.clock.advance(120_000);
    orchestrator
        .start_attempt(&task_id, start("e2", "a2", RUNTIME), &correlation_id)
        .unwrap()
        .unwrap();
    let first_start = fixture
        .bus
        .published()
        .into_iter()
        .find(|event| event.event_type == "task.started" && event.payload["execution_id"] == "e1")
        .unwrap();

    let facts = fixture.api.trigger_facts(&first_start);

    assert_eq!(facts.agent_id, Some(AgentId::from_string("a1")));
    assert_eq!(facts.runtime_id.unwrap().as_str(), TURN_RUNTIME);
    assert_eq!(facts.task_type, Some(cortex_domain::task::TaskType::Test));
    assert_eq!(facts.project_id.as_ref(), Some(project.project_id()));
}

#[test]
fn the_hooks_screen_lists_the_definitions_the_invalid_entries_and_the_latest_runs_newest_first() {
    let fixture = fixture(json!([
        notify("second", "agent.created", 2),
        notify("first", "agent.created", 1),
        { "name": "shell", "scope": "global", "trigger": "agent.created",
          "action": { "type": "run_command", "command": "x" } },
        send("to-nobody", "agent.created", 3, "nobody")
    ]));
    fixture.agent_on(RUNTIME);
    wait_hook_events(&fixture, 3);

    let view = fixture.api.list_hooks().unwrap();

    let names: Vec<_> = view.hooks.iter().map(HookDefinition::name).collect();
    assert_eq!(names, ["first", "second", "to-nobody"]);
    assert_eq!(view.invalid.len(), 1);
    assert_eq!(view.invalid[0].name.as_deref(), Some("shell"));
    let runs: Vec<_> = view
        .runs
        .iter()
        .map(|run| (run.hook.clone().unwrap(), run.outcome))
        .collect();
    assert_eq!(
        runs,
        [
            ("to-nobody".to_owned(), crate::HookOutcome::Failed),
            ("second".to_owned(), crate::HookOutcome::Executed),
            ("first".to_owned(), crate::HookOutcome::Executed),
        ],
        "newest first"
    );
    assert_eq!(view.runs[0].code.as_deref(), Some("hook.action_failed"));
    assert_eq!(view.runs[2].message.as_deref(), Some("first ran"));
    assert_eq!(view.runs[2].origin, ["first"]);
    assert_eq!(view.runs[2].trigger, "agent.created");
}

#[test]
fn the_hooks_screen_keeps_only_the_latest_runs() {
    let fixture = fixture(json!([notify("every", "agent.created", 0)]));
    for _ in 0..(MAX_RUNS_KEPT + 5) {
        fixture.agent_on(RUNTIME);
    }
    wait_hook_events(&fixture, MAX_RUNS_KEPT + 5);

    assert_eq!(fixture.api.list_hooks().unwrap().runs.len(), MAX_RUNS_KEPT);
}
