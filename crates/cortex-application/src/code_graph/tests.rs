//! The code graph queue (WIT-58) over the fake Graphify of the fixture.

use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::code_graph::{GraphQuestion, GraphState, GraphStatus};
use cortex_domain::event::event_types;
use cortex_domain::testing::FakeTurns;
use cortex_domain::time::Timestamp;

use crate::fixture::{Fixture, RUNTIME, TURN_RUNTIME};
use crate::{CreateObjectiveRequest, CreateTaskRequest};

const PATIENCE: Duration = Duration::from_secs(5);

fn wait(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "never: {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

fn status(fixture: &Fixture) -> GraphStatus {
    fixture
        .api
        .list_code_graphs()
        .unwrap()
        .into_iter()
        .next()
        .expect("the fixture has a project")
        .status
}

fn task() -> CreateTaskRequest {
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
        model: None,
    }
}

#[test]
fn an_objective_that_ends_updates_its_project_graph_in_the_background() {
    let fixture = Fixture::new();
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Complete);
    let agent = fixture.agent_on(TURN_RUNTIME);
    fixture.api.start_agent(agent.agent_id()).unwrap();
    let root = fixture.project().root_path().to_path_buf();

    fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: fixture.project().project_id().clone(),
            title: "Ship it".to_owned(),
            tasks: vec![task()],
        })
        .unwrap();

    wait("the graph is ready", || {
        status(&fixture).state == GraphState::Ready
    });
    let ready = status(&fixture);
    assert_eq!(ready.reason.as_deref(), Some("objective_finished"));
    assert_eq!((ready.nodes, ready.edges), (Some(3), Some(2)));
    assert!(ready.answers());
    assert_eq!(fixture.code_graph.updates(), std::slice::from_ref(&root));
    // Kept beside the graph, so a restart finds it.
    assert_eq!(
        fixture.code_graph.status(&root).unwrap().state,
        GraphState::Ready
    );
    let states: Vec<String> = fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == event_types::GRAPH_STATUS_CHANGED)
        .map(|event| event.payload["state"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(states, ["running", "ready"]);
}

#[test]
fn a_closed_session_asks_for_an_update_and_a_burst_of_requests_makes_one() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(RUNTIME);
    fixture.api.start_agent(agent.agent_id()).unwrap();
    fixture.api.stop_agent(agent.agent_id()).unwrap();
    for _ in 0..3 {
        fixture
            .api
            .refresh_code_graph(fixture.project().project_id())
            .unwrap();
    }

    wait("the graph is ready", || {
        status(&fixture).state == GraphState::Ready
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(fixture.code_graph.updates().len(), 1);
    assert_eq!(status(&fixture).reason.as_deref(), Some("session_closed"));
}

#[test]
fn a_request_during_an_update_runs_once_after_it_never_beside_it() {
    let fixture = Fixture::new();
    let project_id = fixture.project().project_id().clone();
    fixture.code_graph.hold_updates(true);
    fixture.api.refresh_code_graph(&project_id).unwrap();
    wait("the update runs", || {
        fixture.code_graph.updates().len() == 1
    });
    assert_eq!(status(&fixture).state, GraphState::Running);

    fixture.api.refresh_code_graph(&project_id).unwrap();
    fixture.api.refresh_code_graph(&project_id).unwrap();
    thread::sleep(Duration::from_millis(100));
    assert_eq!(fixture.code_graph.updates().len(), 1, "never two at once");

    fixture.code_graph.hold_updates(false);
    wait("the second update ran", || {
        fixture.code_graph.updates().len() == 2 && status(&fixture).state == GraphState::Ready
    });
    thread::sleep(Duration::from_millis(100));
    assert_eq!(fixture.code_graph.updates().len(), 2);
}

#[test]
fn a_failed_update_keeps_the_previous_graph_answering_and_says_why() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let mut built = GraphStatus::missing();
    built.state = GraphState::Ready;
    built.updated_at = Some(Timestamp::from_unix_millis(1_000));
    built.nodes = Some(40);
    fixture.code_graph.set_status(project.root_path(), built);
    fixture.code_graph.fail_updates(Some("graph.update_failed"));

    fixture
        .api
        .refresh_code_graph(project.project_id())
        .unwrap();

    wait("the update failed", || {
        status(&fixture).state == GraphState::Failed
    });
    let failed = status(&fixture);
    assert_eq!(failed.error_code.as_deref(), Some("graph.update_failed"));
    assert_eq!(failed.updated_at, Some(Timestamp::from_unix_millis(1_000)));
    assert_eq!(failed.nodes, Some(40));
    assert!(failed.answers());
}

#[test]
fn without_graphify_the_status_says_the_tool_is_missing() {
    let fixture = Fixture::new();
    fixture.code_graph.fail_updates(Some("graph.tool_missing"));
    fixture
        .api
        .refresh_code_graph(fixture.project().project_id())
        .unwrap();
    wait("the tool is missing", || {
        status(&fixture).state == GraphState::ToolMissing
    });
}

#[test]
fn an_update_cut_short_by_the_drain_is_kept_queued_and_resumed_at_the_next_start() {
    let fixture = Fixture::new();
    let project = fixture.project();
    fixture.code_graph.hold_updates(true);
    fixture
        .api
        .refresh_code_graph(project.project_id())
        .unwrap();
    wait("the update runs", || {
        fixture.code_graph.updates().len() == 1
    });

    // The drain ends the Graphify process; nothing waits for it to finish.
    fixture.api.code_graphs.pause();
    wait("the update is queued again", || {
        fixture
            .code_graph
            .status(project.root_path())
            .is_some_and(|status| status.state == GraphState::Queued)
    });
    assert_eq!(
        fixture
            .code_graph
            .status(project.root_path())
            .unwrap()
            .reason
            .as_deref(),
        Some("recovered")
    );

    // The next start reads it and updates again.
    fixture.code_graph.hold_updates(false);
    fixture.api.code_graphs.resume();
    fixture.api.code_graphs.recover(&fixture.api);
    wait("the update resumed", || {
        status(&fixture).state == GraphState::Ready
    });
    assert_eq!(fixture.code_graph.updates().len(), 2);
}

/// The 2026-12-01 run: the orchestrator asked before any work had ended. The
/// first question starts the build instead of only failing.
#[test]
fn a_question_to_a_project_without_a_graph_starts_building_it() {
    let fixture = Fixture::new();
    let project = fixture.project();
    fixture.code_graph.set_not_built(true);

    let error = fixture
        .api
        .ask_code_graph_as(
            &crate::CallContext::DESKTOP,
            Some(project.project_id()),
            GraphQuestion::Query {
                text: "login".to_owned(),
                budget: 100,
            },
        )
        .unwrap_err();

    assert_eq!(error.code(), "graph.not_built");
    assert!(error.message().contains("started building"));
    wait("the graph is built", || {
        status(&fixture).state == GraphState::Ready
    });
    assert_eq!(status(&fixture).reason.as_deref(), Some("first_query"));
}

#[test]
fn an_agent_asks_the_graph_of_its_own_project_only() {
    let fixture = Fixture::orchestrating(true);
    let worker = fixture.agent_on(RUNTIME);
    let context = fixture.caller_of(&worker);
    let own = fixture.project();
    let other = fixture.api.create_project("Other", &fixture.root).unwrap();

    let answer = fixture
        .api
        .ask_code_graph_as(
            &context,
            None,
            GraphQuestion::Affected {
                name: "parse_goal".to_owned(),
            },
        )
        .unwrap();
    assert!(answer.starts_with("NODE"));
    assert_eq!(fixture.code_graph.asks()[0].0, own.root_path());
    let refused = fixture
        .api
        .ask_code_graph_as(
            &context,
            Some(other.project_id()),
            GraphQuestion::Explain {
                name: "x".to_owned(),
            },
        )
        .unwrap_err();
    assert_eq!(refused.code(), "project.not_found");
    let empty = fixture
        .api
        .ask_code_graph_as(
            &context,
            None,
            GraphQuestion::Query {
                text: "  ".to_owned(),
                budget: 100,
            },
        )
        .unwrap_err();
    assert_eq!(empty.code(), "graph.invalid_question");
    // The status of its graph, whatever project it names.
    let view = fixture.api.code_graph_status_as(&context, None).unwrap();
    assert_eq!(&view.project_id, own.project_id());
}
