use std::collections::BTreeMap;
use std::sync::Barrier;
use std::thread;

use cortex_domain::event::event_types;
use cortex_domain::ids::ProcessId;
use cortex_domain::process::{OutputStream, ProcessOwner, ProcessState};
use cortex_domain::testing::{FakeRuntime, FakeRuntimeSession, FakeStart, FakeTurns};
use cortex_domain::time::Timestamp;

use super::*;
use crate::CreateAgentRequest;
use crate::fixture::{Fixture, PER_TURN_RUNTIME, RUNTIME, TURN_RUNTIME};
use crate::threads::refused_thread;

/// The events published before a test starts its own: the `agent.created` of
/// its Agent.
const SETUP_EVENTS: usize = 1;

fn fixture_with_agent() -> (Fixture, Agent) {
    let (fixture, mut agents) = fixture_with_agents(Fixture::new(), 1);
    (fixture, agents.remove(0))
}

/// `count` Agents of one Project on `fixture`.
fn fixture_with_agents(fixture: Fixture, count: usize) -> (Fixture, Vec<Agent>) {
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    let agents = (0..count)
        .map(|index| {
            fixture
                .api
                .create_agent(CreateAgentRequest {
                    display_name: format!("Coder {index}"),
                    project_id: project.project_id().clone(),
                    runtime_id: RUNTIME.to_owned(),
                    config: BTreeMap::new(),
                    interaction: InteractionMode::Structured,
                    role: Default::default(),
                })
                .unwrap()
        })
        .collect();
    (fixture, agents)
}

/// `count` more Agents of the fixture's Project.
fn fixture_with_agents_in(fixture: &Fixture, count: usize) -> Vec<Agent> {
    let project = fixture.api.list_projects().unwrap().remove(0);
    (0..count)
        .map(|index| {
            fixture
                .api
                .create_agent(CreateAgentRequest {
                    display_name: format!("Extra {index}"),
                    project_id: project.project_id().clone(),
                    runtime_id: RUNTIME.to_owned(),
                    config: BTreeMap::new(),
                    interaction: InteractionMode::Structured,
                    role: Default::default(),
                })
                .unwrap()
        })
        .collect()
}

/// An Agent the earlier run left `STOPPING`, without a session: the state
/// that a start, a stop and a restart each treat on their own terms.
fn stopping_agent(fixture: &Fixture, agent: &Agent) {
    for next in [AgentState::Starting, AgentState::Stopping] {
        fixture
            .agents
            .transition(agent.agent_id(), next, "seed", &correlation())
            .unwrap();
    }
}

fn correlation() -> CorrelationId {
    CorrelationId::generate(&cortex_domain::testing::SequentialIds::new("test"))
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
        types_after(&fixture, SETUP_EVENTS),
        [
            "agent.state_changed",
            "agent.starting",
            "session.opened",
            "agent.state_changed",
            "agent.ready",
        ]
    );
    let events = fixture.bus.published();
    let opened = &events[SETUP_EVENTS + 2];
    assert_eq!(opened.payload["agent_id"], id.as_str());
    assert_eq!(opened.payload["runtime_id"], RUNTIME);
    assert_eq!(
        opened.correlation_id, events[SETUP_EVENTS].correlation_id,
        "the start's events share its correlation id"
    );

    let stopped = fixture.api.stop_agent(id).unwrap();

    assert_eq!(stopped.state(), AgentState::Stopped);
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(runtime(&fixture).sessions()[0].stops(), 1);
    assert_eq!(
        types_after(&fixture, SETUP_EVENTS + 5),
        [
            "agent.state_changed",
            "agent.stopping",
            "session.closed",
            "agent.state_changed",
            "agent.stopped",
        ]
    );
    assert_eq!(fixture.slots.in_use(), 0, "the slot went with the session");
}

#[test]
fn a_duplicate_start_returns_the_current_agent_and_changes_nothing() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    let ready = fixture.api.start_agent(id).unwrap();
    let published = fixture.bus.published().len();

    let again = fixture.api.start_agent(id).unwrap();

    assert_eq!(again, ready);
    assert_eq!(runtime(&fixture).sessions().len(), 1, "no second session");
    assert_eq!(runtime(&fixture).running(), 1);
    assert_eq!(fixture.slots.in_use(), 1);
    assert_eq!(fixture.bus.published().len(), published, "nothing happened");
}

#[test]
fn start_restart_and_stop_of_an_agent_that_is_stopping_each_follow_their_own_rule() {
    let (fixture, agent) = fixture_with_agent();
    stopping_agent(&fixture, &agent);
    let published = fixture.bus.published().len();

    let start = fixture.api.start_agent(agent.agent_id()).unwrap_err();
    let restart = fixture.api.restart_agent(agent.agent_id()).unwrap_err();
    let stop = fixture.api.stop_agent(agent.agent_id()).unwrap();

    for error in [start, restart] {
        assert_eq!(error.code(), "agent.state_conflict");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.message().contains("STOPPING"));
        assert!(error.remediation().is_some());
    }
    assert_eq!(
        stop.state(),
        AgentState::Stopping,
        "the stop that owns it decides how it ends, not this one"
    );
    assert_eq!(state(&fixture, &agent), AgentState::Stopping);
    assert_eq!(fixture.bus.published().len(), published);
    assert!(runtime(&fixture).sessions().is_empty());
}

#[test]
fn stopping_twice_is_harmless_and_so_is_stopping_an_agent_at_rest() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    let others = fixture_with_agents_in(&fixture, 3);
    let [failed, crashed, stopped] = [&others[0], &others[1], &others[2]];
    runtime(&fixture).set_start(FakeStart::FailToLaunch);
    fixture.api.start_agent(failed.agent_id()).unwrap_err();
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(crashed.agent_id()).unwrap();
    runtime(&fixture).sessions()[0].exit_by_itself(1);
    fixture.api.start_agent(stopped.agent_id()).unwrap();
    fixture.api.stop_agent(stopped.agent_id()).unwrap();
    fixture.api.start_agent(id).unwrap();
    fixture.api.stop_agent(id).unwrap();
    let published = fixture.bus.published().len();

    for (at_rest, expected) in [
        (&agent, AgentState::Stopped),
        (failed, AgentState::Failed),
        (crashed, AgentState::Crashed),
        (stopped, AgentState::Stopped),
    ] {
        let again = fixture.api.stop_agent(at_rest.agent_id()).unwrap();
        assert_eq!(again.state(), expected);
    }
    let created = fixture_with_agents_in(&fixture, 1).remove(0);
    let untouched = fixture.api.stop_agent(created.agent_id()).unwrap();

    assert_eq!(untouched, created);
    assert_eq!(
        fixture.bus.published().len(),
        published + 1,
        "only agent.created"
    );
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
    // QA-005: the start is cut short with the short grace, not a full stop.
    let session = &runtime(&fixture).sessions()[0];
    assert!(session.aborts() >= 1);
    assert_eq!(
        session.stops(),
        session.aborts(),
        "every end of a cut start is an abort"
    );
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(id).unwrap();
}

#[test]
fn an_exit_right_after_the_handshake_fails_the_start_instead_of_leaving_a_ready_agent_without_runtime()
 {
    let (fixture, agent) = fixture_with_agent();
    runtime(&fixture).set_start(FakeStart::ExitAfterReady);

    let error = fixture.api.start_agent(agent.agent_id()).unwrap_err();

    assert_eq!(error.code(), "runtime.exited_unexpectedly");
    let failed = fixture.api.get_agent(agent.agent_id()).unwrap();
    assert_eq!(failed.state(), AgentState::Failed);
    assert_eq!(
        failed.last_failure().unwrap().code(),
        "runtime.exited_unexpectedly"
    );
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0);
    assert!(!types_after(&fixture, 0).contains(&"session.opened"));
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(agent.agent_id()).unwrap();
}

/// A restart cuts a hanging start short and starts again at once. The failure
/// of the start it cut short is fenced by that start's session, so it never
/// reaches the new one: READY, one process, one slot. Repeated because the
/// two threads race.
#[test]
fn a_restart_during_a_start_is_never_overwritten_by_the_start_it_cut_short() {
    for _ in 0..300 {
        let (fixture, agent) = fixture_with_agent();
        let id = agent.agent_id();
        runtime(&fixture).set_start(FakeStart::Hang);

        thread::scope(|scope| {
            let start = scope.spawn(|| fixture.api.start_agent(id));
            while runtime(&fixture).sessions().is_empty() {
                thread::yield_now();
            }
            runtime(&fixture).set_start(FakeStart::Ready);

            let restarted = fixture.api.restart_agent(id).unwrap();

            assert_eq!(restarted.state(), AgentState::Ready);
            let cut_short = start.join().unwrap().unwrap_err();
            assert_eq!(cut_short.code(), "agent.state_conflict");
        });
        assert_eq!(state(&fixture, &agent), AgentState::Ready);
        assert_eq!(runtime(&fixture).running(), 1);
        assert_eq!(fixture.slots.in_use(), 1);
    }
}

#[test]
fn concurrent_starts_of_one_agent_open_one_session_and_succeed_even_at_the_limit() {
    const THREADS: usize = 16;
    let (fixture, mut agents) = fixture_with_agents(Fixture::with_limit(1), 1);
    let agent = agents.remove(0);
    let barrier = Barrier::new(THREADS);

    let results: Vec<_> = thread::scope(|scope| {
        let starts: Vec<_> = (0..THREADS)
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

    for result in results {
        let started = result.expect("a duplicate start is not an error, nor a limit refusal");
        assert!(matches!(
            started.state(),
            AgentState::Starting | AgentState::Ready
        ));
    }
    assert_eq!(runtime(&fixture).sessions().len(), 1);
    assert_eq!(runtime(&fixture).running(), 1);
    assert_eq!(fixture.slots.in_use(), 1);
    assert_eq!(state(&fixture, &agent), AgentState::Ready);
}

#[test]
fn concurrent_stops_end_the_agent_once_and_none_is_an_error() {
    const THREADS: usize = 8;
    let (fixture, agent) = fixture_with_agent();
    runtime(&fixture).set_stop_delay(Duration::from_millis(100));
    fixture.api.start_agent(agent.agent_id()).unwrap();
    let published = fixture.bus.published().len();
    let barrier = Barrier::new(THREADS);

    let results: Vec<_> = thread::scope(|scope| {
        let stops: Vec<_> = (0..THREADS)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    fixture.api.stop_agent(agent.agent_id())
                })
            })
            .collect();
        stops.into_iter().map(|stop| stop.join().unwrap()).collect()
    });

    for result in results {
        let stopped = result.expect("a stop never fails because another one is running");
        assert!(matches!(
            stopped.state(),
            AgentState::Stopping | AgentState::Stopped
        ));
    }
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(runtime(&fixture).sessions()[0].stops(), 1);
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0);
    let stopped_events = types_after(&fixture, published)
        .into_iter()
        .filter(|event_type| *event_type == "agent.stopped")
        .count();
    assert_eq!(stopped_events, 1, "one stop decided the end");
}

#[test]
fn a_restart_keeps_the_identity_and_config_and_opens_a_new_session_and_process() {
    let fixture = Fixture::new();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::from([("model".to_owned(), "haiku".to_owned())]),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(agent.agent_id()).unwrap();
    let published = fixture.bus.published().len();

    let restarted = fixture.api.restart_agent(agent.agent_id()).unwrap();

    assert_eq!(restarted.state(), AgentState::Ready);
    assert_eq!(restarted.agent_id(), agent.agent_id());
    assert_eq!(restarted.config(), agent.config());
    let sessions = runtime(&fixture).sessions();
    assert_eq!(sessions.len(), 2);
    assert!(!sessions[0].is_running());
    assert!(sessions[1].is_running());
    assert_ne!(sessions[0].process_id(), sessions[1].process_id());
    let events = fixture.bus.published();
    let opened: Vec<_> = events
        .iter()
        .filter(|event| event.event_type == "session.opened")
        .map(|event| event.payload["session_id"].clone())
        .collect();
    assert_eq!(opened.len(), 2);
    assert_ne!(opened[0], opened[1], "a new Session");
    let restart_events = &events[published..];
    let correlations: std::collections::HashSet<_> = restart_events
        .iter()
        .map(|event| event.correlation_id.as_str())
        .collect();
    assert_eq!(correlations.len(), 1, "one use case, one correlation id");
    let reasons: Vec<_> = restart_events
        .iter()
        .filter(|event| event.event_type == "agent.state_changed")
        .map(|event| event.payload["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons,
        [
            "restart requested",
            "stopped",
            "restart requested",
            "runtime ready"
        ]
    );
    assert_eq!(fixture.slots.in_use(), 1);
}

#[test]
fn a_restart_starts_an_agent_that_is_at_rest() {
    let (fixture, agents) = fixture_with_agents(Fixture::new(), 4);
    let [created, failed, crashed, stopped] = [&agents[0], &agents[1], &agents[2], &agents[3]];
    runtime(&fixture).set_start(FakeStart::FailToLaunch);
    fixture.api.start_agent(failed.agent_id()).unwrap_err();
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(crashed.agent_id()).unwrap();
    runtime(&fixture).sessions()[0].exit_by_itself(1);
    fixture.api.start_agent(stopped.agent_id()).unwrap();
    fixture.api.stop_agent(stopped.agent_id()).unwrap();

    for at_rest in [created, failed, crashed, stopped] {
        let restarted = fixture.api.restart_agent(at_rest.agent_id()).unwrap();

        assert_eq!(
            restarted.state(),
            AgentState::Ready,
            "{}",
            at_rest.agent_id()
        );
        assert_eq!(restarted.last_failure(), None);
    }
    assert_eq!(runtime(&fixture).running(), 4);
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
fn the_work_phase_follows_what_the_runtime_reports_and_ends_with_the_session() {
    use cortex_domain::work::{
        AgentWork, PlanStepStatus, RuntimeActivity, StepProgress, ToolDetail, ToolKind, WorkPhase,
        WorkTurn,
    };

    let fixture = Fixture::new();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Hold);
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: TURN_RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    assert_eq!(
        fixture.api.agent_work(id),
        AgentWork::default(),
        "no phase before the first turn"
    );
    let published = fixture.bus.published().len();

    fixture.api.send_to_agent(id, "fix the tests").unwrap();
    let work = fixture.api.agent_work(id);
    assert_eq!(work.snapshot.turn, WorkTurn::Running);
    assert_eq!(work.snapshot.phase, Some(WorkPhase::Unclassified));
    let session = fixture.runtimes.fake(TURN_RUNTIME).sessions()[0].clone();
    session.emit_activity(RuntimeActivity::ToolStarted {
        call_id: "t1".to_owned(),
        tool: ToolKind::Execute {
            command: Some("cargo test".to_owned()),
        },
        detail: ToolDetail::default(),
    });
    assert_eq!(
        fixture.api.agent_work(id).snapshot.phase,
        Some(WorkPhase::RunningTests)
    );
    session.emit_activity(RuntimeActivity::ToolFinished {
        call_id: "t1".to_owned(),
        succeeded: false,
        output: None,
    });
    session.emit_activity(RuntimeActivity::ToolStarted {
        call_id: "e1".to_owned(),
        tool: ToolKind::Edit,
        detail: ToolDetail::default(),
    });
    session.emit_activity(RuntimeActivity::PlanUpdated {
        steps: vec![PlanStepStatus::Completed, PlanStepStatus::InProgress],
    });
    let work = fixture.api.agent_work(id);
    assert_eq!(work.snapshot.phase, Some(WorkPhase::Fixing));
    assert_eq!(
        work.snapshot.progress,
        Some(StepProgress {
            completed: 1,
            total: 2
        })
    );
    session.complete_turn("done");
    assert_eq!(
        fixture.api.agent_work(id).snapshot.phase,
        Some(WorkPhase::Finished)
    );
    fixture.api.stop_agent(id).unwrap();
    let work = fixture.api.agent_work(id);
    assert_eq!(work.snapshot.phase, None, "a stopped agent shows no phase");
    assert_eq!(work.snapshot.progress, None);

    let changes: Vec<(&str, serde_json::Value)> = fixture.bus.published()[published..]
        .iter()
        .filter(|event| {
            event.event_type == event_types::AGENT_PHASE_CHANGED
                || event.event_type == event_types::AGENT_PROGRESS_CHANGED
        })
        .map(|event| (event.event_type, event.payload["to"].clone()))
        .collect();
    assert_eq!(
        changes,
        [
            (
                event_types::AGENT_PHASE_CHANGED,
                serde_json::json!("unclassified")
            ),
            (
                event_types::AGENT_PHASE_CHANGED,
                serde_json::json!("running_tests")
            ),
            (
                event_types::AGENT_PHASE_CHANGED,
                serde_json::json!("fixing")
            ),
            (
                event_types::AGENT_PROGRESS_CHANGED,
                serde_json::json!({ "completed": 1, "total": 2 })
            ),
            (
                event_types::AGENT_PHASE_CHANGED,
                serde_json::json!("finished")
            ),
            (event_types::AGENT_PHASE_CHANGED, serde_json::Value::Null),
            (event_types::AGENT_PROGRESS_CHANGED, serde_json::Value::Null),
        ]
    );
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
    // Each input is a `message` line of the feed, ahead of what it caused.
    let streams: Vec<_> = all.lines.iter().map(|line| line.stream).collect();
    assert_eq!(
        streams,
        [
            OutputStream::Event,
            OutputStream::Stdout,
            OutputStream::Stderr,
            OutputStream::Event,
            OutputStream::Stdout
        ]
    );
    assert_eq!(texts(&all)[1..3], ["echo: hello", "a warning"]);
    assert_eq!(texts(&all)[4], "echo: again");
    let after_first = fixture
        .api
        .agent_output(id, Some(all.lines[1].seq))
        .unwrap();
    assert_eq!(texts(&after_first)[0], "a warning");
    assert_eq!(texts(&after_first)[2], "echo: again");
    // Output outlives the session, until the Agent is removed.
    fixture.api.stop_agent(id).unwrap();
    assert_eq!(fixture.api.agent_output(id, None).unwrap().lines.len(), 5);
    // QA-002: every line was kept for the next run too.
    assert_eq!(fixture.transcripts.kept(id).unwrap().len(), 5);
    fixture.api.remove_agent(id).unwrap();
    assert_eq!(
        fixture.api.agent_output(id, None).unwrap_err().code(),
        "agent.not_found"
    );
    assert_eq!(fixture.transcripts.kept(id), None, "removed with the Agent");
}

/// QA-002: what is kept for the next run never holds a secret Cortex knows,
/// the session's own credential included.
#[test]
fn the_kept_transcript_is_redacted() {
    let (fixture, mut agents) = fixture_with_agents(Fixture::with_mcp(), 1);
    let agent = agents.remove(0);
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    let credential = runtime(&fixture).environments()[0]
        .iter()
        .find(|(name, _)| name == "CORTEX_MCP_TOKEN")
        .map(|(_, value)| value.clone())
        .unwrap();

    runtime(&fixture).sessions()[0]
        .emit_output(OutputStream::Stdout, &format!("token={credential} done"));

    let kept = fixture.transcripts.kept(id).unwrap();
    assert_eq!(kept.len(), 1);
    assert!(!kept[0].1.contains(&credential), "{}", kept[0].1);
    assert!(kept[0].1.ends_with("done"), "{}", kept[0].1);
}

/// The lines as the `kind` of each feed entry or the text of the rest, in
/// the order the buffer holds them.
fn outline(slice: &OutputSlice) -> Vec<String> {
    slice
        .lines
        .iter()
        .map(|line| match line.stream {
            OutputStream::Event => entry(&line.text)["kind"].as_str().unwrap().to_owned(),
            _ => line.text.clone(),
        })
        .collect()
}

fn entry(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap()
}

/// WIT-30: what a runtime reports becomes lines of the feed among its text,
/// in the order it came, kept for the next run and redacted first.
#[test]
fn what_the_runtime_reports_is_kept_as_feed_lines_among_the_text_and_redacted() {
    use cortex_domain::work::{PlanStepStatus, RuntimeActivity, ToolDetail, ToolKind};

    let fixture = Fixture::new();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Hold);
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: TURN_RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    fixture.api.send_to_agent(id, "fix the tests").unwrap();
    let session = fixture.runtimes.fake(TURN_RUNTIME).sessions()[0].clone();
    let secret = "sk-abcdefghijklmnopqrstuvwxyz0123456789";

    session.emit_output(OutputStream::Stdout, "looking");
    session.emit_activity(RuntimeActivity::ToolStarted {
        call_id: "r1".to_owned(),
        tool: ToolKind::Read,
        detail: ToolDetail {
            name: Some("Read".to_owned()),
            target: Some("src/lib.rs".to_owned()),
        },
    });
    session.emit_activity(RuntimeActivity::ToolFinished {
        call_id: "r1".to_owned(),
        succeeded: true,
        output: Some("fn main() {}".to_owned()),
    });
    session.emit_output(OutputStream::Stdout, "running it");
    session.emit_activity(RuntimeActivity::ToolStarted {
        call_id: "x1".to_owned(),
        tool: ToolKind::Execute {
            command: Some(format!("curl -H 'Authorization: {secret}' https://x")),
        },
        detail: ToolDetail::default(),
    });
    session.emit_activity(RuntimeActivity::PlanUpdated {
        steps: vec![PlanStepStatus::Completed, PlanStepStatus::Pending],
    });
    session.complete_turn("done");

    let all = fixture.api.agent_output(id, None).unwrap();
    assert_eq!(
        outline(&all),
        [
            "message",
            // The fake session echoes what it was sent.
            "echo: fix the tests",
            "looking",
            "tool",
            "tool_end",
            "running it",
            "tool",
            "plan",
            "turn"
        ]
    );
    let message = entry(&all.lines[0].text);
    assert_eq!(message["from"], serde_json::json!({"type": "user"}));
    assert_eq!(message["text"], "fix the tests");
    assert!(message["at"].as_str().unwrap().ends_with('Z'));
    assert!(all.lines.iter().all(|line| line.at.is_some()));
    let read = entry(&all.lines[3].text);
    assert_eq!(read["tool"], "read");
    assert_eq!(read["name"], "Read");
    assert_eq!(read["target"], "src/lib.rs");
    let finished = entry(&all.lines[4].text);
    assert_eq!(
        (finished["call_id"].as_str(), finished["ok"].as_bool()),
        (Some("r1"), Some(true))
    );
    assert_eq!(finished["output"], "fn main() {}");
    let command = entry(&all.lines[6].text);
    assert_eq!(command["tool"], "execute");
    assert!(!all.lines[6].text.contains(secret), "{}", all.lines[6].text);
    assert!(command["target"].as_str().unwrap().contains("[REDACTED]"));
    let turn = entry(&all.lines[8].text);
    assert_eq!(
        (turn["outcome"].as_str(), turn["message"].as_str()),
        (Some("completed"), Some("done"))
    );
    // QA-002: the entries were kept for the next run, in their order and
    // redacted like the buffer's.
    let kept = fixture.transcripts.kept(id).unwrap();
    assert_eq!(kept.len(), all.lines.len());
    assert_eq!(kept[6].0, OutputStream::Event);
    assert_eq!(kept[6].1, all.lines[6].text);
}

/// A failed turn says why, and an interrupt is a cause of its own.
#[test]
fn a_failed_turn_is_a_feed_entry_with_its_cause() {
    let fixture = Fixture::new();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Hold);
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: TURN_RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    fixture.api.send_to_agent(id, "work").unwrap();

    fixture.api.interrupt_agent(id).unwrap();

    let lines = fixture.api.agent_output(id, None).unwrap().lines;
    let turn = entry(&lines.last().unwrap().text);
    assert_eq!(turn["kind"], "turn");
    assert_eq!(turn["outcome"], "failed");
    assert_eq!(turn["cause"], "interrupted");
    assert!(turn["message"].is_string());
}

/// An input that no turn took (the Agent was not ready) is no message.
#[test]
fn an_input_that_was_refused_is_not_in_the_feed() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    fixture.api.send_to_agent(id, "too early").unwrap_err();
    fixture.api.start_agent(id).unwrap();
    fixture.api.send_to_agent(id, "   ").unwrap_err();

    assert!(fixture.api.agent_output(id, None).unwrap().lines.is_empty());
}

/// A late event of an old session reaches neither the buffer nor the
/// transcript, feed entries included.
#[test]
fn a_feed_entry_of_an_earlier_session_is_dropped() {
    use cortex_domain::work::RuntimeActivity;

    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    fixture.api.stop_agent(id).unwrap();
    fixture.api.start_agent(id).unwrap();
    let old = runtime(&fixture).sessions()[0].clone();

    old.emit_activity(RuntimeActivity::PermissionDenied { call_id: None });

    assert!(fixture.api.agent_output(id, None).unwrap().lines.is_empty());
    assert_eq!(fixture.transcripts.kept(id), None);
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
            interaction: InteractionMode::Structured,
            role: Default::default(),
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
    assert_eq!(fixture.slots.in_use(), 0, "every slot was released");
    let late = fixture.api.start_agent(first.agent_id()).unwrap_err();
    assert_eq!(late.code(), "core.not_ready");
    assert_eq!(
        state(&fixture, &first),
        AgentState::Stopped,
        "a refused start changes nothing"
    );
    assert_eq!(
        runtime(&fixture).sessions().len(),
        2,
        "no session opened after"
    );
}

/// N agents take about one grace period, not N: the blocking stops run in
/// parallel.
#[test]
fn the_shutdown_stops_run_in_parallel() {
    const STOP: Duration = Duration::from_millis(300);
    let (fixture, agents) = fixture_with_agents(Fixture::new(), 3);
    runtime(&fixture).set_stop_delay(STOP);
    for agent in &agents {
        fixture.api.start_agent(agent.agent_id()).unwrap();
    }

    let started = Instant::now();
    fixture.api.stop_running_agents(&correlation());
    let elapsed = started.elapsed();

    assert!(elapsed >= STOP, "every stop ran: {elapsed:?}");
    assert!(
        elapsed < STOP * 5 / 2,
        "{elapsed:?} is not clearly below the sum of the three stops"
    );
    for agent in &agents {
        assert_eq!(state(&fixture, agent), AgentState::Stopped);
    }
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0);
}

/// A thread the OS refuses must not leave a runtime process running: its stop
/// runs on the shutdown's own thread instead, and the shutdown says so.
#[test]
fn the_shutdown_stops_agents_on_its_own_thread_when_the_os_refuses_new_ones() {
    let (fixture, agents) = fixture_with_agents(Fixture::new(), 2);
    for agent in &agents {
        fixture.api.start_agent(agent.agent_id()).unwrap();
    }
    *fixture.api.stop_spawn.lock().unwrap() = refused_thread;

    fixture.api.stop_running_agents(&correlation());

    for agent in &agents {
        assert_eq!(state(&fixture, agent), AgentState::Stopped);
    }
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0);
    let refusals = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "runtime.stop_thread_not_started")
        .count();
    assert_eq!(refusals, 2);
}

#[test]
fn a_start_in_flight_during_the_shutdown_ends_stopped_without_a_process() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    runtime(&fixture).set_start(FakeStart::Hang);

    thread::scope(|scope| {
        let start = scope.spawn(|| fixture.api.start_agent(id));
        while runtime(&fixture).sessions().is_empty() {
            thread::yield_now();
        }

        fixture.api.stop_running_agents(&correlation());

        let error = start.join().unwrap().unwrap_err();
        assert_eq!(error.code(), "agent.state_conflict");
    });
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
    assert_eq!(runtime(&fixture).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0);
}

#[test]
fn concurrent_starts_over_the_limit_admit_exactly_the_limit_and_refuse_the_rest_untouched() {
    const LIMIT: usize = 2;
    const AGENTS: usize = 8;
    let (fixture, agents) = fixture_with_agents(Fixture::with_limit(LIMIT), AGENTS);
    let barrier = Barrier::new(AGENTS);

    let results: Vec<_> = thread::scope(|scope| {
        let starts: Vec<_> = agents
            .iter()
            .map(|agent| {
                let (api, barrier) = (&fixture.api, &barrier);
                scope.spawn(move || {
                    barrier.wait();
                    api.start_agent(agent.agent_id())
                })
            })
            .collect();
        starts
            .into_iter()
            .map(|start| start.join().unwrap())
            .collect()
    });

    let (started, refused): (Vec<_>, Vec<_>) = agents
        .iter()
        .zip(results)
        .partition(|(_, result)| result.is_ok());
    assert_eq!(started.len(), LIMIT);
    assert_eq!(refused.len(), AGENTS - LIMIT);
    for (agent, result) in &refused {
        let error = result.as_ref().unwrap_err();
        assert_eq!(error.code(), "resource.limit_reached");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(
            error
                .remediation()
                .unwrap()
                .contains("resources.max_active_processes")
        );
        assert_eq!(
            &fixture.api.get_agent(agent.agent_id()).unwrap(),
            *agent,
            "a refused start leaves the agent as it was"
        );
    }
    for (agent, _) in &started {
        assert_eq!(state(&fixture, agent), AgentState::Ready);
    }
    assert_eq!(runtime(&fixture).sessions().len(), LIMIT);
    assert!(runtime(&fixture).peak_running() <= LIMIT);
    assert_eq!(fixture.slots.in_use(), LIMIT);
    let starting = types_after(&fixture, 0)
        .into_iter()
        .filter(|event_type| *event_type == "agent.starting")
        .count();
    assert_eq!(starting, LIMIT, "a refused agent publishes nothing");
}

/// The slot belongs to the Session: it is freed by a stop, by a crash, by
/// every failure of a start and by a restart, which then takes it again.
#[test]
fn every_way_a_session_ends_frees_its_slot_for_the_next_start() {
    let (fixture, agents) = fixture_with_agents(Fixture::with_limit(1), 2);
    let [first, second] = [&agents[0], &agents[1]];
    let refused =
        |fixture: &Fixture, agent: &Agent| fixture.api.start_agent(agent.agent_id()).unwrap_err();
    fixture.api.start_agent(first.agent_id()).unwrap();
    assert_eq!(refused(&fixture, second).code(), "resource.limit_reached");

    fixture.api.stop_agent(first.agent_id()).unwrap();
    assert_eq!(fixture.slots.in_use(), 0, "a stop frees the slot");
    fixture.api.start_agent(second.agent_id()).unwrap();
    assert_eq!(refused(&fixture, first).code(), "resource.limit_reached");

    runtime(&fixture).sessions()[1].exit_by_itself(1);
    assert_eq!(state(&fixture, second), AgentState::Crashed);
    assert_eq!(fixture.slots.in_use(), 0, "a crash frees the slot");

    for (start, code) in [
        (FakeStart::FailToLaunch, "runtime.not_installed"),
        (FakeStart::ExitDuringStartup, "runtime.start_failed"),
    ] {
        runtime(&fixture).set_start(start);
        assert_eq!(refused(&fixture, first).code(), code);
        assert_eq!(fixture.slots.in_use(), 0, "{start:?} frees the slot");
    }
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(first.agent_id()).unwrap();
    assert_eq!(fixture.slots.in_use(), 1);

    let restarted = fixture.api.restart_agent(first.agent_id()).unwrap();
    assert_eq!(restarted.state(), AgentState::Ready);
    assert_eq!(fixture.slots.in_use(), 1, "a restart works at the limit");
    assert_eq!(runtime(&fixture).running(), 1);
}

#[test]
fn the_processes_view_lists_what_the_process_manager_reports_even_while_draining() {
    let (fixture, agent) = fixture_with_agent();
    let snapshot = ProcessSnapshot {
        process_id: ProcessId::from_string("process-1"),
        pid: 4242,
        parent_pid: 100,
        command: "claude.exe -p".to_owned(),
        owner: ProcessOwner {
            session_id: SessionId::from_string("session-1"),
            agent_id: agent.agent_id().clone(),
        },
        state: ProcessState::Running,
        started_at: Timestamp::from_unix_millis(1_000),
        memory_bytes: None,
    };
    fixture.processes.set_processes(vec![snapshot.clone()]);

    assert_eq!(
        fixture.api.list_processes().unwrap(),
        std::slice::from_ref(&snapshot)
    );

    let draining = CorrelationId::generate(&cortex_domain::testing::SequentialIds::new("down"));
    fixture
        .api
        .advance_lifecycle(cortex_domain::lifecycle::CorePhase::Draining, &draining)
        .unwrap();
    assert_eq!(fixture.api.list_processes().unwrap(), [snapshot]);
}

/// The turn ends the Core published, in order, as (type, payload).
fn turn_events(fixture: &Fixture) -> Vec<(&'static str, serde_json::Value)> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| {
            matches!(
                event.event_type,
                event_types::SESSION_TURN_COMPLETED | event_types::SESSION_TURN_FAILED
            )
        })
        .map(|event| (event.event_type, event.payload))
        .collect()
}

/// The fake session of the latest start on `runtime_id`.
fn latest_session(fixture: &Fixture, runtime_id: &str) -> Arc<FakeRuntimeSession> {
    fixture
        .runtimes
        .fake(runtime_id)
        .sessions()
        .pop()
        .expect("a session was started")
}

#[test]
fn the_turn_ends_a_runtime_reports_are_published_and_the_agent_stays_ready() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();

    fixture.api.send_to_agent(id, "hello").unwrap();
    latest_session(&fixture, TURN_RUNTIME).set_turns(FakeTurns::Fail("boom".to_owned()));
    fixture.api.send_to_agent(id, "again").unwrap();

    let turns = turn_events(&fixture);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].0, event_types::SESSION_TURN_COMPLETED);
    assert_eq!(turns[0].1["result"], "echo: hello");
    assert_eq!(turns[0].1["agent_id"], id.as_str());
    assert_eq!(turns[0].1["runtime_id"], TURN_RUNTIME);
    assert_eq!(turns[1].0, event_types::SESSION_TURN_FAILED);
    assert_eq!(turns[1].1["cause"], "runtime_error");
    assert_eq!(turns[1].1["message"], "boom");
    assert_eq!(
        fixture.api.get_agent(id).unwrap().state(),
        AgentState::Ready
    );
}

#[test]
fn what_a_turn_used_is_added_to_the_usage_of_its_runtime() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);
    fixture.api.start_agent(agent.agent_id()).unwrap();
    let used = cortex_domain::runtime::TurnUsage {
        input_tokens: 120,
        output_tokens: 7,
        cost_usd: Some(0.002),
    };

    latest_session(&fixture, TURN_RUNTIME).emit_usage(used.clone());
    latest_session(&fixture, TURN_RUNTIME).emit_usage(used);

    let sum = fixture
        .usage
        .agents_usage(TURN_RUNTIME)
        .expect("the turns were counted");
    assert_eq!(
        (sum.turns, sum.input_tokens, sum.output_tokens, sum.cost_usd),
        (2, 240, 14, Some(0.004))
    );
    assert_eq!(fixture.usage.agents_usage(RUNTIME), None);
}

#[test]
fn interrupting_ends_the_running_turn_and_keeps_the_session() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    let session = latest_session(&fixture, TURN_RUNTIME);
    session.set_turns(FakeTurns::Hold);
    fixture.api.send_to_agent(id, "long work").unwrap();

    let busy = fixture.api.send_to_agent(id, "more").unwrap_err();
    let interrupted = fixture.api.interrupt_agent(id).unwrap();
    session.set_turns(FakeTurns::Complete);
    fixture.api.send_to_agent(id, "next").unwrap();

    assert_eq!(busy.code(), "runtime.turn_in_progress");
    assert_eq!(interrupted.state(), AgentState::Ready);
    let turns = turn_events(&fixture);
    assert_eq!(turns[0].0, event_types::SESSION_TURN_FAILED);
    assert_eq!(turns[0].1["cause"], "interrupted");
    assert_eq!(turns[1].0, event_types::SESSION_TURN_COMPLETED);
    assert_eq!(session.stops(), 0, "the session was not stopped");
    assert_eq!(
        fixture.api.interrupt_agent(id).unwrap().state(),
        AgentState::Ready,
        "interrupting with no turn running does nothing"
    );
}

#[test]
fn interrupting_a_runtime_without_the_capability_is_refused_explicitly() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();

    let refused = fixture.api.interrupt_agent(id).unwrap_err();

    assert_eq!(refused.code(), "runtime.capability_missing");
    assert_eq!(refused.category(), ErrorCategory::User);
    assert!(refused.message().contains(RUNTIME));
    assert!(refused.remediation().is_some());
    assert_eq!(
        fixture.api.get_agent(id).unwrap().state(),
        AgentState::Ready
    );
    assert_eq!(runtime(&fixture).sessions()[0].stops(), 0);
}

#[test]
fn interrupting_an_agent_that_is_not_ready_is_a_state_conflict() {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);

    let refused = fixture.api.interrupt_agent(agent.agent_id()).unwrap_err();

    assert_eq!(refused.code(), "agent.state_conflict");
    assert!(fixture.runtimes.fake(TURN_RUNTIME).sessions().is_empty());
}

#[test]
fn a_per_turn_session_keeps_its_slot_and_has_no_process_between_turns() {
    let fixture = Fixture::with_limit(1);
    let per_turn = fixture.agent_on(PER_TURN_RUNTIME);
    let other = fixture.agent_on(RUNTIME);
    let fake = fixture.runtimes.fake(PER_TURN_RUNTIME);

    fixture.api.start_agent(per_turn.agent_id()).unwrap();
    assert_eq!(fake.running(), 0, "ready without a process");
    for input in ["one", "two"] {
        fixture
            .api
            .send_to_agent(per_turn.agent_id(), input)
            .unwrap();
        assert_eq!(fake.running(), 0, "no process between turns");
    }
    let refused = fixture.api.start_agent(other.agent_id()).unwrap_err();
    fixture.api.stop_agent(per_turn.agent_id()).unwrap();
    fixture.api.start_agent(other.agent_id()).unwrap();

    assert_eq!(
        turn_events(&fixture)
            .iter()
            .filter(|(event_type, _)| *event_type == event_types::SESSION_TURN_COMPLETED)
            .count(),
        2
    );
    assert_eq!(
        refused.code(),
        "resource.limit_reached",
        "the per-turn session holds its slot between turns"
    );
}

// --- Pause and resume (ADR 0035) -------------------------------------------

fn paused_agent() -> (Fixture, Agent) {
    let (fixture, agent) = started_on_turn_runtime();
    let paused = fixture.api.pause_agent(agent.agent_id()).unwrap();
    assert_eq!(paused.state(), AgentState::Paused);
    (fixture, agent)
}

/// A started agent of a runtime that reports the end of each turn, as the real
/// ones do, so its session is idle again once a reply ended.
fn started_on_turn_runtime() -> (Fixture, Agent) {
    let fixture = Fixture::new();
    let agent = fixture.agent_on(TURN_RUNTIME);
    fixture.api.start_agent(agent.agent_id()).unwrap();
    (fixture, agent)
}

fn wait_idle(fixture: &Fixture, agent: &Agent) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !fixture.sessions.is_idle(agent.agent_id()) {
        assert!(Instant::now() < deadline, "the reply never ended");
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_paused_agent_keeps_its_session_and_process_takes_no_input_and_takes_it_again_once_resumed() {
    let (fixture, agent) = started_on_turn_runtime();
    let id = agent.agent_id();
    let turn_runtime = runtime_of(&fixture, TURN_RUNTIME);
    fixture.api.send_to_agent(id, "before").unwrap();
    wait_idle(&fixture, &agent);
    let published = fixture.bus.published().len();

    let paused = fixture.api.pause_agent(id).unwrap();

    assert_eq!(paused.state(), AgentState::Paused);
    assert_eq!(
        types_after(&fixture, published),
        ["agent.state_changed", "agent.paused"]
    );
    // Nothing was stopped or replaced: the same session and process live on.
    assert_eq!(turn_runtime.sessions().len(), 1);
    assert_eq!(turn_runtime.running(), 1);
    assert_eq!(turn_runtime.sessions()[0].stops(), 0);
    assert_eq!(fixture.slots.in_use(), 1, "the process slot is kept");

    let refused = fixture.api.send_to_agent(id, "while paused").unwrap_err();
    assert_eq!(refused.code(), "agent.state_conflict");
    assert!(
        refused.message().contains("PAUSED"),
        "{}",
        refused.message()
    );
    assert!(
        refused.remediation().unwrap().contains("resume"),
        "{:?}",
        refused.remediation()
    );
    assert_eq!(turn_runtime.sessions()[0].inputs(), ["before"]);
    assert_eq!(
        fixture.api.start_agent(id).unwrap_err().code(),
        "agent.state_conflict",
        "a paused agent is resumed, not started"
    );

    // Idempotent both ways: a second click changes and publishes nothing.
    let published = fixture.bus.published().len();
    assert_eq!(
        fixture.api.pause_agent(id).unwrap().state(),
        AgentState::Paused
    );
    assert!(types_after(&fixture, published).is_empty());

    let resumed = fixture.api.resume_agent(id).unwrap();
    assert_eq!(resumed.state(), AgentState::Ready);
    assert_eq!(
        types_after(&fixture, published),
        ["agent.state_changed", "agent.ready"]
    );
    let published = fixture.bus.published().len();
    assert_eq!(
        fixture.api.resume_agent(id).unwrap().state(),
        AgentState::Ready
    );
    assert!(types_after(&fixture, published).is_empty());

    fixture.api.send_to_agent(id, "after").unwrap();
    assert_eq!(turn_runtime.sessions()[0].inputs(), ["before", "after"]);
    assert_eq!(turn_runtime.sessions().len(), 1, "never a second session");
}

#[test]
fn pause_and_resume_are_refused_in_every_state_that_is_not_theirs() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    // CREATED: nothing runs, so there is nothing to pause or resume.
    assert_eq!(
        fixture.api.pause_agent(id).unwrap_err().code(),
        "agent.state_conflict"
    );
    assert_eq!(
        fixture.api.resume_agent(id).unwrap_err().code(),
        "agent.state_conflict"
    );

    fixture.api.start_agent(id).unwrap();
    fixture.api.stop_agent(id).unwrap();
    // STOPPED.
    assert_eq!(
        fixture.api.pause_agent(id).unwrap_err().code(),
        "agent.state_conflict"
    );
    assert_eq!(
        fixture.api.resume_agent(id).unwrap_err().code(),
        "agent.state_conflict"
    );
    assert_eq!(
        fixture.api.get_agent(id).unwrap().state(),
        AgentState::Stopped,
        "nothing changed"
    );
    let unknown = fixture
        .api
        .pause_agent(&cortex_domain::ids::AgentId::from_string("nobody"))
        .unwrap_err();
    assert_eq!(unknown.code(), "agent.not_found");
}

#[test]
fn an_agent_that_is_replying_is_not_paused_and_can_be_once_the_reply_ends() {
    let fixture = Fixture::new();
    fixture
        .runtimes
        .fake(TURN_RUNTIME)
        .set_turns(FakeTurns::Hold);
    let agent = fixture.agent_on(TURN_RUNTIME);
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    fixture.api.send_to_agent(id, "think about it").unwrap();

    let refused = fixture.api.pause_agent(id).unwrap_err();

    assert_eq!(refused.code(), "agent.state_conflict");
    assert!(
        refused.message().contains("replying"),
        "{}",
        refused.message()
    );
    assert_eq!(
        fixture.api.get_agent(id).unwrap().state(),
        AgentState::Ready
    );
    assert!(
        runtime_of(&fixture, TURN_RUNTIME).sessions()[0].turn_running(),
        "the turn was not cut"
    );

    runtime_of(&fixture, TURN_RUNTIME).sessions()[0].complete_turn("done");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match fixture.api.pause_agent(id) {
            Ok(paused) => {
                assert_eq!(paused.state(), AgentState::Paused);
                break;
            }
            Err(error) => {
                assert!(Instant::now() < deadline, "never paused: {error:?}");
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
}

fn runtime_of(fixture: &Fixture, runtime_id: &str) -> Arc<FakeRuntime> {
    fixture.runtimes.fake(runtime_id)
}

#[test]
fn a_terminal_agent_cannot_be_paused_because_the_user_types_into_it() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let agent = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Terminal".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: crate::fixture::TERMINAL_RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(agent.agent_id()).unwrap();

    let refused = fixture.api.pause_agent(agent.agent_id()).unwrap_err();

    assert_eq!(refused.code(), "agent.pause_unsupported");
    assert!(refused.remediation().is_some());
    assert_eq!(
        fixture.api.get_agent(agent.agent_id()).unwrap().state(),
        AgentState::Ready
    );
}

#[test]
fn a_paused_agent_is_stopped_restarted_or_crashed_like_a_live_one() {
    // Stop: the hold goes with the session.
    let (fixture, agent) = paused_agent();
    let stopped = fixture.api.stop_agent(agent.agent_id()).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert_eq!(runtime_of(&fixture, TURN_RUNTIME).running(), 0);
    assert_eq!(fixture.slots.in_use(), 0, "the slot is released");

    // Restart: a new session and process, not held.
    let (fixture, agent) = paused_agent();
    let id = agent.agent_id();
    let restarted = fixture.api.restart_agent(id).unwrap();
    assert_eq!(restarted.state(), AgentState::Ready);
    assert_eq!(runtime_of(&fixture, TURN_RUNTIME).sessions().len(), 2);
    fixture.api.send_to_agent(id, "fresh").unwrap();
    assert_eq!(
        runtime_of(&fixture, TURN_RUNTIME).sessions()[1].inputs(),
        ["fresh"]
    );

    // Its process dies while paused: CRASHED, with the cause.
    let (fixture, agent) = paused_agent();
    let published = fixture.bus.published().len();
    runtime_of(&fixture, TURN_RUNTIME).sessions()[0].exit_by_itself(3);
    let crashed = fixture.api.get_agent(agent.agent_id()).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    assert_eq!(
        crashed.last_failure().unwrap().code(),
        "runtime.exited_unexpectedly"
    );
    assert_eq!(
        types_after(&fixture, published),
        ["session.lost", "agent.state_changed", "agent.crashed"]
    );
    // And a start afterwards is an ordinary one.
    assert_eq!(
        fixture.api.start_agent(agent.agent_id()).unwrap().state(),
        AgentState::Ready
    );
}

#[test]
fn a_paused_agent_cannot_be_edited_or_removed_until_it_is_stopped() {
    let (fixture, agent) = paused_agent();
    let id = agent.agent_id();

    let edit = fixture
        .api
        .update_agent_config(
            id,
            crate::UpdateAgentRequest {
                display_name: Some("Renamed".to_owned()),
                config: None,
                interaction: None,
                role: None,
            },
        )
        .unwrap_err();
    let remove = fixture.api.remove_agent(id).unwrap_err();

    assert_eq!(edit.code(), "agent.state_conflict");
    assert_eq!(remove.code(), "agent.state_conflict");
    assert_eq!(
        fixture.api.get_agent(id).unwrap().state(),
        AgentState::Paused
    );
    fixture.api.stop_agent(id).unwrap();
    fixture.api.remove_agent(id).unwrap();
}

#[test]
fn the_shutdown_ends_a_paused_agent_with_the_others() {
    let (fixture, agent) = paused_agent();
    let correlation_id = correlation();

    fixture.api.stop_running_agents(&correlation_id);

    assert_eq!(
        runtime_of(&fixture, TURN_RUNTIME).running(),
        0,
        "no process outlives the Core"
    );
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
}

/// An instruction dictated in the direct chat keeps its clip in the feed
/// (WIT-48); the runtime gets the text only, and a forged clip is refused.
#[test]
fn a_dictated_input_keeps_its_voice_clip_in_the_feed_only() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    let clip = cortex_domain::voice::VoiceClip {
        id: "0123456789abcdef0123456789abcdef".to_owned(),
        duration_ms: 3_000,
    };

    fixture
        .api
        .send_to_agent_with_references(id, "run the tests", Vec::new(), Some(clip.clone()))
        .unwrap();

    let lines = fixture.api.agent_output(id, None).unwrap().lines;
    let message = entry(&lines[0].text);
    assert_eq!(message["kind"], "message");
    assert_eq!(message["text"], "run the tests");
    assert_eq!(message["voice"]["id"], clip.id);
    assert_eq!(message["voice"]["duration_ms"], 3_000);
    let forged = cortex_domain::voice::VoiceClip {
        id: "nope".to_owned(),
        duration_ms: 3_000,
    };
    let refused = fixture
        .api
        .send_to_agent_with_references(id, "again", Vec::new(), Some(forged))
        .unwrap_err();
    assert_eq!(refused.code(), "voice.invalid_clip");
}

#[test]
fn an_adapter_that_panics_while_starting_fails_the_start_and_frees_its_session() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    runtime(&fixture).set_start(FakeStart::PanicDuringStartup);

    let error = fixture.api.start_agent(id).unwrap_err();

    assert_eq!(error.code(), "runtime.adapter_panicked");
    let failed = fixture.api.get_agent(id).unwrap();
    assert_eq!(failed.state(), AgentState::Failed);
    assert_eq!(
        failed.last_failure().unwrap().code(),
        "runtime.adapter_panicked"
    );
    assert_eq!(runtime(&fixture).sessions()[0].aborts(), 1);
    assert_eq!(runtime(&fixture).running(), 0, "no process is left behind");
    assert_eq!(fixture.slots.in_use(), 0, "the slot went with the session");
    runtime(&fixture).set_start(FakeStart::Ready);
    assert_eq!(
        fixture.api.start_agent(id).unwrap().state(),
        AgentState::Ready
    );
}

#[test]
fn an_adapter_that_panics_while_stopping_leaves_the_agent_crashed_and_its_session_freed() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.start_agent(id).unwrap();
    runtime(&fixture).sessions()[0].panic_on_stop(true);

    let error = fixture.api.stop_agent(id).unwrap_err();

    assert_eq!(error.code(), "runtime.adapter_panicked");
    assert_eq!(state(&fixture, &agent), AgentState::Crashed);
    assert_eq!(fixture.slots.in_use(), 0);
    assert_eq!(
        fixture.api.stop_agent(id).unwrap().state(),
        AgentState::Crashed,
        "stopping again is harmless"
    );
    assert_eq!(
        fixture.api.start_agent(id).unwrap().state(),
        AgentState::Ready
    );
}

/// Starts `agent` on a handshake that never comes, on a thread of `scope`, and
/// returns once the Core waits for it.
fn start_that_hangs<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    fixture: &'env Fixture,
    agent: &'env Agent,
) -> (
    thread::ScopedJoinHandle<'scope, Result<Agent, CortexError>>,
    Arc<FakeRuntimeSession>,
) {
    runtime(fixture).set_start(FakeStart::Hang);
    let start = scope.spawn(move || fixture.api.start_agent(agent.agent_id()));
    loop {
        if let Some(session) = runtime(fixture).sessions().first()
            && session.is_awaiting_ready()
        {
            return (start, Arc::clone(session));
        }
        thread::yield_now();
    }
}

#[test]
fn a_stop_whose_session_does_not_end_in_time_fails_instead_of_waiting_for_ever() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();
    fixture.api.set_stop_wait(Duration::from_millis(200));

    thread::scope(|scope| {
        let (start, session) = start_that_hangs(scope, &fixture, &agent);
        session.fail_stops(true);

        let error = fixture.api.stop_agent(id).unwrap_err();

        assert_eq!(error.code(), "runtime.stop_timed_out");
        let crashed = fixture.api.get_agent(id).unwrap();
        assert_eq!(crashed.state(), AgentState::Crashed);
        assert_eq!(
            crashed.last_failure().unwrap().code(),
            "runtime.stop_timed_out"
        );
        assert_eq!(fixture.slots.in_use(), 1, "its start still owns it");
        assert_eq!(
            fixture.api.start_agent(id).unwrap_err().code(),
            "agent.state_conflict",
            "no second session while the first is open"
        );
        // The start gives up, and the session goes with it.
        session.exit_by_itself(1);
        start.join().unwrap().unwrap_err();
    });
    assert_eq!(fixture.slots.in_use(), 0);
    assert_eq!(state(&fixture, &agent), AgentState::Crashed);
    runtime(&fixture).set_start(FakeStart::Ready);
    fixture.api.start_agent(id).unwrap();
}

#[test]
fn a_stop_during_a_start_whose_process_cannot_be_ended_never_reports_stopped() {
    let (fixture, agent) = fixture_with_agent();
    let id = agent.agent_id();

    thread::scope(|scope| {
        let (start, session) = start_that_hangs(scope, &fixture, &agent);
        session.fail_stops(true);
        let stop = scope.spawn(|| fixture.api.stop_agent(id));
        while session.aborts() == 0 {
            thread::yield_now();
        }

        // The handshake gives up while the process cannot be ended.
        session.exit_by_itself(1);

        assert_eq!(stop.join().unwrap().unwrap().state(), AgentState::Crashed);
        start.join().unwrap().unwrap_err();
    });
    let crashed = fixture.api.get_agent(id).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    assert_eq!(
        crashed.last_failure().unwrap().code(),
        "process.kill_failed"
    );
    assert_eq!(fixture.slots.in_use(), 0);
}
