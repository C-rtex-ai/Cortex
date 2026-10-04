use std::collections::BTreeMap;
use std::sync::Barrier;
use std::thread;

use cortex_domain::process::OutputStream;
use cortex_domain::testing::{FakeRuntime, FakeStart};

use super::*;
use crate::CreateAgentRequest;
use crate::fixture::{Fixture, RUNTIME};

fn fixture_with_agent() -> (Fixture, Agent) {
    let fixture = Fixture::new();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
        })
        .unwrap();
    (fixture, agent)
}

fn runtime(fixture: &Fixture) -> Arc<FakeRuntime> {
    fixture.runtimes.fake(RUNTIME)
}

fn state(fixture: &Fixture, agent: &Agent) -> AgentState {
    fixture.api.get_agent(agent.agent_id()).unwrap().state()
}

/// The event types published after the first `skip`.
fn types_after(fixture: &Fixture, skip: usize) -> Vec<&'static str> {
    fixture
        .bus
        .published()
        .iter()
        .skip(skip)
        .map(|event| event.event_type)
        .collect()
}

fn texts(slice: &OutputSlice) -> Vec<&str> {
    slice.lines.iter().map(|line| line.text.as_str()).collect()
}

#[test]
fn start_then_stop_moves_agent_and_session_through_their_states_in_order() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    let ready = fixture.api.start_agent(id).unwrap();

    assert_eq!(ready.state(), AgentState::Ready);
    assert_eq!(runtime(&fixture).running(), 1);
    assert_eq!(
        types_after(&fixture, 1),
        [
            "agent.state_changed",
            "agent.starting",
            "session.opened",
            "agent.state_changed",
            "agent.ready",
        ]
    );
    let events = fixture.bus.published();
    let opened = &events[3];
    assert_eq!(opened.payload["agent_id"], id.as_str());
    assert_eq!(opened.payload["runtime_id"], RUNTIME);
    assert_eq!(
        opened.correlation_id, events[1].correlation_id,
        "the start's events share its correlation id"
    );

    let stopped = fixture.api.stop_agent(id).unwrap();

    assert_eq!(stopped.state(), AgentState::Stopped);
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(runtime(&fixture).sessions()[0].stops(), 1);
    assert_eq!(
        types_after(&fixture, 6),
        [
            "agent.state_changed",
            "agent.stopping",
            "session.closed",
            "agent.state_changed",
            "agent.stopped",
        ]
    );
}

#[test]
fn start_and_stop_in_a_state_where_they_do_not_apply_are_state_conflicts() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    let stop_created = fixture.api.stop_agent(id).unwrap_err();
    fixture.api.start_agent(id).unwrap();
    let start_ready = fixture.api.start_agent(id).unwrap_err();
    fixture.api.stop_agent(id).unwrap();
    let stop_stopped = fixture.api.stop_agent(id).unwrap_err();

    for error in [stop_created, start_ready, stop_stopped] {
        assert_eq!(error.code(), "agent.state_conflict");
        assert_eq!(error.category(), ErrorCategory::User);
    }
    assert_eq!(runtime(&fixture).sessions().len(), 1, "no second session");
    assert_eq!(runtime(&fixture).running(), 0);
}

#[test]
fn a_failure_at_any_start_step_leaves_no_process_and_the_agent_failed_with_its_cause() {
    for (start, code) in [
        (FakeStart::FailToLaunch, "runtime.not_installed"),
        (FakeStart::ExitDuringStartup, "runtime.start_failed"),
    ] {
        let (fixture, agent) = fixture_with_agent();
        runtime(&fixture).set_start(start);

        let error = fixture.api.start_agent(agent.agent_id()).unwrap_err();

        assert_eq!(error.code(), code, "{start:?}");
        let failed = fixture.api.get_agent(agent.agent_id()).unwrap();
        assert_eq!(failed.state(), AgentState::Failed);
        assert_eq!(failed.last_failure().unwrap().code(), code);
        assert_eq!(runtime(&fixture).running(), 0, "{start:?}");
        assert!(
            !types_after(&fixture, 0).contains(&"session.opened"),
            "a session that never opened is not announced"
        );

        // Nothing is left behind: the next start opens a fresh session.
        runtime(&fixture).set_start(FakeStart::Ready);
        assert_eq!(
            fixture
                .api
                .start_agent(agent.agent_id())
                .unwrap()
                .last_failure(),
            None
        );
    }
}

#[test]
fn a_stop_during_the_startup_ends_it_and_the_start_reports_the_conflict() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    runtime(&fixture).set_start(FakeStart::Hang);

    thread::scope(|scope| {
        let start = scope.spawn(|| fixture.api.start_agent(id));
        while runtime(&fixture).sessions().is_empty() {
            thread::yield_now();
        }

        let stopped = fixture.api.stop_agent(id).unwrap();

        assert_eq!(stopped.state(), AgentState::Stopped);
        let error = start.join().unwrap().unwrap_err();
        assert_eq!(error.code(), "agent.state_conflict");
    });
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(id).unwrap();
}

#[test]
fn concurrent_starts_open_exactly_one_session() {
    let (fixture, agent) = fixture_with_agent();
    let barrier = Barrier::new(2);

    let results: Vec<_> = thread::scope(|scope| {
        let starts: Vec<_> = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    fixture.api.start_agent(agent.agent_id())
                })
            })
            .collect();
        starts
            .into_iter()
            .map(|start| start.join().unwrap())
            .collect()
    });

    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    let refused = results.into_iter().find_map(Result::err).unwrap();
    assert_eq!(refused.code(), "agent.state_conflict");
    assert_eq!(runtime(&fixture).sessions().len(), 1);
    assert_eq!(state(&fixture, &agent), AgentState::Ready);
}

#[test]
fn an_unrequested_exit_loses_the_session_and_crashes_the_agent_even_with_code_0() {
    for code in [1, 0] {
        let (fixture, agent) = fixture_with_agent();
        fixture.api.start_agent(agent.agent_id()).unwrap();
        let published = fixture.bus.published().len();

        runtime(&fixture).sessions()[0].exit_by_itself(code);

        let crashed = fixture.api.get_agent(agent.agent_id()).unwrap();
        assert_eq!(crashed.state(), AgentState::Crashed, "exit code {code}");
        let failure = crashed.last_failure().unwrap();
        assert_eq!(failure.code(), "runtime.exited_unexpectedly");
        assert!(failure.message().contains(&format!("exit code {code}")));
        assert_eq!(
            types_after(&fixture, published),
            ["session.lost", "agent.state_changed", "agent.crashed"]
        );
        // The session is gone: a new start opens another one.
        fixture.api.start_agent(agent.agent_id()).unwrap();
        assert_eq!(runtime(&fixture).sessions().len(), 2);
    }
}

#[test]
fn events_of_an_earlier_session_never_reach_the_current_one() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    fixture.api.stop_agent(id).unwrap();
    fixture.api.start_agent(id).unwrap();
    let old = runtime(&fixture).sessions()[0].clone();

    old.emit_output(OutputStream::Stdout, "from the old session");
    old.exit_by_itself(1);

    assert_eq!(state(&fixture, &agent), AgentState::Ready);
    assert!(texts(&fixture.api.agent_output(id, None).unwrap()).is_empty());
}

#[test]
fn input_reaches_a_ready_agent_and_its_output_is_read_by_cursor() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    let not_ready = fixture.api.send_to_agent(id, "hello").unwrap_err();
    assert_eq!(not_ready.code(), "agent.state_conflict");
    fixture.api.start_agent(id).unwrap();
    for empty in ["", "   "] {
        let error = fixture.api.send_to_agent(id, empty).unwrap_err();
        assert_eq!(error.code(), "validation.invalid_input");
    }

    fixture.api.send_to_agent(id, "hello").unwrap();
    runtime(&fixture).sessions()[0].emit_output(OutputStream::Stderr, "a warning");
    fixture.api.send_to_agent(id, "again").unwrap();

    assert_eq!(runtime(&fixture).sessions()[0].inputs(), ["hello", "again"]);
    let all = fixture.api.agent_output(id, None).unwrap();
    assert_eq!(texts(&all), ["echo: hello", "a warning", "echo: again"]);
    assert_eq!(all.lines[1].stream, OutputStream::Stderr);
    let after_first = fixture
        .api
        .agent_output(id, Some(all.lines[0].seq))
        .unwrap();
    assert_eq!(texts(&after_first), ["a warning", "echo: again"]);
    // Output outlives the session, until the Agent is removed.
    fixture.api.stop_agent(id).unwrap();
    assert_eq!(fixture.api.agent_output(id, None).unwrap().lines.len(), 3);
    fixture.api.remove_agent(id).unwrap();
    assert_eq!(
        fixture.api.agent_output(id, None).unwrap_err().code(),
        "agent.not_found"
    );
}

#[test]
fn the_shutdown_stops_every_running_agent_and_opens_no_session_after() {
    let (fixture, first) = fixture_with_agent();
    let project_id = first.project_id().clone();
    let second = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Reviewer".to_owned(),
            project_id,
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
        })
        .unwrap();
    fixture.api.start_agent(first.agent_id()).unwrap();
    fixture.api.start_agent(second.agent_id()).unwrap();
    let correlation_id =
        CorrelationId::generate(&cortex_domain::testing::SequentialIds::new("down"));

    fixture.api.stop_running_agents(&correlation_id);

    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(state(&fixture, &first), AgentState::Stopped);
    assert_eq!(state(&fixture, &second), AgentState::Stopped);
    let late = fixture.api.start_agent(first.agent_id()).unwrap_err();
    assert_eq!(late.code(), "core.not_ready");
    assert_eq!(
        state(&fixture, &first),
        AgentState::Stopped,
        "a refused start changes nothing"
    );
}
