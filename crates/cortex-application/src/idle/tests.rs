//! The release of idle Agents through the real Agent Manager, Session
//! registry and process slots, over the fake runtime and the fake clock: a
//! test moves the clock and runs a round itself, after waiting for the
//! monitor's own rounds to settle.

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use cortex_domain::lifecycle::CorePhase;
use cortex_domain::ports::ClockPort;
use cortex_domain::process::OutputStream;
use cortex_domain::testing::{FakeTurns, SequentialIds};
use serde_json::{Value, json};

use super::*;
use crate::fixture::{Fixture, PROCESS_LIMIT, TERMINAL_RUNTIME, TURN_RUNTIME};
use crate::{Agent, CreateObjectiveRequest, CreateTaskRequest, TaskState};

const LIMIT_SECS: u64 = 600;
const LIMIT_MS: i64 = 600_000;
const PATIENCE: Duration = Duration::from_secs(5);

fn fixture(behaviors: Value, limit: usize) -> Fixture {
    Fixture::with_policies(&json!({}), &json!({ "behaviors": behaviors }), limit)
}

fn global_idle() -> Value {
    json!([{ "name": "idle", "scope": "global", "idle": { "release_after_secs": LIMIT_SECS } }])
}

fn start(fixture: &Fixture, runtime_id: &str, turns: FakeTurns) -> Agent {
    fixture.runtimes.fake(runtime_id).set_turns(turns);
    let agent = fixture.agent_on(runtime_id);
    let started = fixture.api.start_agent(agent.agent_id()).unwrap();
    fixture.api.idle_monitor.wait_quiet();
    started
}

fn state(fixture: &Fixture, agent: &Agent) -> AgentState {
    fixture.api.get_agent(agent.agent_id()).unwrap().state()
}

fn types(fixture: &Fixture) -> Vec<&'static str> {
    fixture
        .bus
        .published()
        .iter()
        .map(|event| event.event_type)
        .collect()
}

#[test]
fn a_ready_agent_idle_for_its_limit_is_stopped_at_the_deadline_and_not_before() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    fixture.bus.clear();

    fixture.clock.advance(LIMIT_MS - 1);
    assert_eq!(
        fixture.api.release_idle_agents(),
        Some(Duration::from_millis(1)),
        "the next round is due exactly at the deadline"
    );
    assert_eq!(state(&fixture, &agent), AgentState::Ready);
    assert!(fixture.bus.published().is_empty());

    fixture.clock.advance(1);
    let next = fixture.api.release_idle_agents();

    assert_eq!(next, None, "no READY agent is left to watch");
    let stopped = fixture.api.get_agent(agent.agent_id()).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert_eq!(
        stopped.display_name(),
        agent.display_name(),
        "identity and config are kept"
    );
    let events = fixture.bus.published();
    let stopping = events
        .iter()
        .find(|event| event.event_type == "agent.stopping")
        .unwrap();
    assert!(
        stopping.payload["reason"]
            .as_str()
            .unwrap()
            .starts_with("idle release")
    );
    assert!(types(&fixture).contains(&"agent.stopped"));
    assert!(
        !types(&fixture).contains(&"agent.crashed"),
        "a release is not a crash"
    );
    let released = fixture
        .log
        .records()
        .into_iter()
        .find(|record| record.event == "agent.idle_released")
        .unwrap();
    assert_eq!(released.correlation_id, stopping.correlation_id);
}

#[test]
fn an_agent_with_a_turn_in_flight_is_not_released_and_its_last_activity_counts() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    fixture
        .api
        .send_to_agent(agent.agent_id(), "think hard")
        .unwrap();

    fixture.clock.advance(LIMIT_MS * 2);
    assert_eq!(
        fixture.api.release_idle_agents(),
        Some(Duration::from_secs(LIMIT_SECS)),
        "an Agent in use is looked at again one idle period later"
    );
    assert_eq!(state(&fixture, &agent), AgentState::Ready);

    let session = fixture.runtimes.fake(TURN_RUNTIME).sessions()[0].clone();
    session.complete_turn("done");
    fixture.clock.advance(LIMIT_MS / 2);
    session.emit_output(OutputStream::Stdout, "still printing");
    fixture.clock.advance(LIMIT_MS - 1);
    fixture.api.release_idle_agents();
    assert_eq!(
        state(&fixture, &agent),
        AgentState::Ready,
        "output is activity"
    );

    fixture.clock.advance(1);
    fixture.api.release_idle_agents();
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
}

#[test]
fn a_released_agent_frees_its_slot_and_any_agent_can_start_again() {
    let fixture = fixture(global_idle(), 1);
    let first = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let second = fixture.agent_on(TURN_RUNTIME);
    assert_eq!(
        fixture
            .api
            .start_agent(second.agent_id())
            .unwrap_err()
            .code(),
        "resource.limit_reached"
    );
    assert_eq!(fixture.slots.in_use(), 1);

    fixture.clock.advance(LIMIT_MS);
    fixture.api.release_idle_agents();

    assert_eq!(state(&fixture, &first), AgentState::Stopped);
    assert_eq!(fixture.slots.in_use(), 0, "the slot is back in the pool");
    let started = fixture.api.start_agent(second.agent_id()).unwrap();
    assert_eq!(started.state(), AgentState::Ready);
    fixture.api.stop_agent(second.agent_id()).unwrap();
    let again = fixture.api.start_agent(first.agent_id()).unwrap();
    assert_eq!(
        again.state(),
        AgentState::Ready,
        "the released Agent starts as usual"
    );
    fixture
        .api
        .send_to_agent(first.agent_id(), "hello again")
        .unwrap();
}

#[test]
fn an_agent_busy_with_a_task_is_not_released() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Hold);
    let project_id = agent.project_id().clone();
    let created = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id,
            title: "Long".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Long task".to_owned(),
                description: String::new(),
                task_type: None,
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
        .unwrap();
    let task_id = created.tasks[0].task.task_id().clone();
    let deadline = Instant::now() + PATIENCE;
    // The dispatcher claims the Agent `BUSY` before it records the attempt:
    // waiting for the Agent alone would race the Task's `RUNNING` below.
    while fixture.api.get_task(&task_id).unwrap().task.status() != TaskState::Running {
        assert!(Instant::now() < deadline, "the task was never dispatched");
        thread::sleep(Duration::from_millis(5));
    }

    fixture.clock.advance(LIMIT_MS * 3);
    fixture.api.release_idle_agents();

    assert_eq!(state(&fixture, &agent), AgentState::Busy);
    assert_eq!(
        fixture.api.get_task(&task_id).unwrap().task.status(),
        TaskState::Running
    );
}

#[test]
fn an_agent_scope_can_turn_the_release_off_and_a_stopped_agent_is_left_alone() {
    let behaviors = json!([
        { "name": "idle", "scope": "global", "idle": { "release_after_secs": LIMIT_SECS } }
    ]);
    let fixture = fixture(behaviors, PROCESS_LIMIT);
    let stopped = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    fixture.api.stop_agent(stopped.agent_id()).unwrap();
    fixture.bus.clear();

    fixture.clock.advance(LIMIT_MS * 10);
    assert_eq!(fixture.api.release_idle_agents(), None);

    assert!(
        fixture.bus.published().is_empty(),
        "nothing is done to an Agent that is not READY"
    );
    assert_eq!(state(&fixture, &stopped), AgentState::Stopped);

    // Ids are sequential: a fixture built the same way gives its first
    // project the same id.
    let project_id = fixture_probe_project();
    let keep = Fixture::with_policies(
        &json!({}),
        &json!({ "behaviors": [
            { "name": "idle", "scope": "global", "idle": { "release_after_secs": LIMIT_SECS } },
            { "name": "keep", "scope": { "project": project_id }, "idle": { "release_after_secs": 0 } }
        ] }),
        PROCESS_LIMIT,
    );
    let kept = start(&keep, TURN_RUNTIME, FakeTurns::Complete);
    assert_eq!(
        kept.project_id().as_str(),
        project_id,
        "the project the behavior names"
    );
    keep.clock.advance(LIMIT_MS * 10);
    keep.api.release_idle_agents();
    assert_eq!(state(&keep, &kept), AgentState::Ready);
}

fn fixture_probe_project() -> String {
    let probe = fixture(global_idle(), PROCESS_LIMIT);
    probe
        .agent_on(TURN_RUNTIME)
        .project_id()
        .as_str()
        .to_owned()
}

#[test]
fn typing_into_a_terminal_is_activity() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    fixture
        .runtimes
        .fake(TERMINAL_RUNTIME)
        .set_turns(FakeTurns::Complete);
    let agent = fixture
        .api
        .create_agent(crate::CreateAgentRequest {
            display_name: "Terminal".to_owned(),
            project_id: fixture
                .api
                .create_project("Cortex", &fixture.root)
                .unwrap()
                .project_id()
                .clone(),
            runtime_id: TERMINAL_RUNTIME.to_owned(),
            config: std::collections::BTreeMap::new(),
            interaction: crate::InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(agent.agent_id()).unwrap();
    fixture.api.idle_monitor.wait_quiet();
    let terminal = fixture
        .api
        .agent_terminal(agent.agent_id())
        .unwrap()
        .unwrap();

    fixture.clock.advance(LIMIT_MS - 10);
    fixture
        .api
        .write_terminal(agent.agent_id(), &terminal.session_id, "ls\r")
        .unwrap();
    fixture.clock.advance(20);
    fixture.api.release_idle_agents();

    assert_eq!(state(&fixture, &agent), AgentState::Ready);
}

#[test]
fn the_monitor_releases_on_its_own_and_ends_with_the_core() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);

    fixture.clock.advance(LIMIT_MS);
    fixture.api.wake_idle_monitor();
    let deadline = Instant::now() + PATIENCE;
    while state(&fixture, &agent) != AgentState::Stopped {
        assert!(
            Instant::now() < deadline,
            "the monitor never released the agent"
        );
        thread::sleep(Duration::from_millis(5));
    }

    let other = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    let shutdown = CorrelationId::generate(&SequentialIds::new("shutdown"));
    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    fixture.clock.advance(LIMIT_MS * 2);
    assert_eq!(
        fixture
            .api
            .release_idle_agent(other.agent_id(), LIMIT_SECS)
            .unwrap_err()
            .code(),
        "core.not_ready",
        "no release once the Core drains"
    );
    let begun = Instant::now();
    fixture.api.stop_running_agents(&shutdown);
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "the monitor ends at once"
    );
    fixture.api.wake_idle_monitor();
    // Once STOPPED the Core refuses every use case: read the Agent Manager.
    let after = fixture.agents.get(other.agent_id(), &shutdown).unwrap();
    assert_eq!(
        after.state(),
        AgentState::Stopped,
        "stopped by the shutdown"
    );
}

#[test]
fn concurrent_input_and_releases_leave_the_agent_ready_or_stopped_never_broken() {
    for _ in 0..20 {
        let fixture = fixture(global_idle(), PROCESS_LIMIT);
        let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
        fixture.clock.advance(LIMIT_MS);
        let done = Arc::new(AtomicBool::new(false));
        let sender = {
            let api = Arc::clone(&fixture.api);
            let agent_id = agent.agent_id().clone();
            let done = Arc::clone(&done);
            thread::spawn(move || {
                let mut refused = Vec::new();
                while !done.load(Ordering::SeqCst) {
                    if let Err(error) = api.send_to_agent(&agent_id, "keep going") {
                        refused.push(error.code());
                    }
                }
                refused
            })
        };

        for _ in 0..20 {
            fixture.api.release_idle_agents();
        }
        done.store(true, Ordering::SeqCst);
        let refused = sender.join().unwrap();

        let final_state = state(&fixture, &agent);
        assert!(
            matches!(final_state, AgentState::Ready | AgentState::Stopped),
            "{final_state:?}"
        );
        assert!(
            refused.iter().all(|code| *code == "agent.state_conflict"),
            "an input after the release is refused cleanly: {refused:?}"
        );
        let expected_slots = usize::from(final_state == AgentState::Ready);
        assert_eq!(fixture.slots.in_use(), expected_slots);
        assert!(!types(&fixture).contains(&"agent.crashed"));
        assert!(
            fixture
                .log
                .records()
                .iter()
                .all(|record| record.level != LogLevel::Error),
            "no internal error"
        );
    }
}

#[test]
fn typing_after_a_release_claimed_the_terminal_is_refused_before_it_reaches_the_process() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = fixture
        .api
        .create_agent(crate::CreateAgentRequest {
            display_name: "Terminal".to_owned(),
            project_id: fixture
                .api
                .create_project("Cortex", &fixture.root)
                .unwrap()
                .project_id()
                .clone(),
            runtime_id: TERMINAL_RUNTIME.to_owned(),
            config: std::collections::BTreeMap::new(),
            interaction: crate::InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(agent.agent_id()).unwrap();
    fixture.api.idle_monitor.wait_quiet();
    let terminal = fixture
        .api
        .agent_terminal(agent.agent_id())
        .unwrap()
        .unwrap();
    let session = fixture.runtimes.fake(TERMINAL_RUNTIME).sessions()[0].clone();
    let typed_before = session.terminal_writes().len();
    fixture.clock.advance(LIMIT_MS);
    assert!(fixture.sessions.claim_idle_release(
        agent.agent_id(),
        LIMIT_SECS * 1_000,
        fixture.clock.now()
    ));

    let refused = fixture
        .api
        .write_terminal(agent.agent_id(), &terminal.session_id, "git push\r")
        .unwrap_err();

    assert_eq!(refused.code(), "agent.state_conflict");
    assert_eq!(
        session.terminal_writes().len(),
        typed_before,
        "nothing reached the process"
    );
}

#[test]
fn a_removed_agent_is_nothing_to_release() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    fixture.bus.clear();

    let released = fixture
        .api
        .release_idle_agent(&crate::AgentId::from_string("gone"), LIMIT_SECS);

    assert!(matches!(released, Ok(false)));
    assert!(fixture.bus.published().is_empty());
    assert!(
        fixture
            .log
            .records()
            .iter()
            .all(|record| record.level != LogLevel::Error && record.event != "api.command_failed"),
        "not an error"
    );
}

/// ADR 0035: a pause keeps the session, so the idle release (which would end
/// it) must never take a paused agent, however long the pause lasts; and the
/// time spent paused is not idle time once it is resumed.
#[test]
fn a_paused_agent_is_never_released_and_its_idle_time_starts_again_at_the_resume() {
    let fixture = fixture(global_idle(), PROCESS_LIMIT);
    let agent = start(&fixture, TURN_RUNTIME, FakeTurns::Complete);
    fixture.api.pause_agent(agent.agent_id()).unwrap();
    fixture.bus.clear();

    fixture.clock.advance(10 * LIMIT_MS);
    let next = fixture.api.release_idle_agents();

    assert_eq!(next, None, "a paused agent is not watched");
    assert_eq!(state(&fixture, &agent), AgentState::Paused);
    assert!(fixture.bus.published().is_empty(), "nothing was stopped");

    fixture.api.resume_agent(agent.agent_id()).unwrap();
    fixture.api.idle_monitor.wait_quiet();
    fixture.bus.clear();
    // Ten limits passed while it was held, and none of that counts.
    assert_eq!(
        fixture.api.release_idle_agents(),
        Some(Duration::from_millis(LIMIT_MS as u64)),
        "a full limit remains from the resume"
    );
    assert_eq!(state(&fixture, &agent), AgentState::Ready);
    fixture.clock.advance(LIMIT_MS);
    fixture.api.release_idle_agents();
    assert_eq!(state(&fixture, &agent), AgentState::Stopped);
}
