//! Agents on their runtime through the real composition root: real files,
//! Event Bus and Cortex API. The runtime is the fake one, except in the
//! `#[ignore]`d tests that drive the installed Claude Code:
//! `cargo test -p cortex-bootstrap --test runtime -- --ignored`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    Agent, AgentState, CortexError, CreateAgentRequest, Event, HealthState, InteractionMode,
    OutputStream, Project, Subscription,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_isolated, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeStart};
use serde_json::json;

const RUNTIME: &str = "test-runtime";

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// The options of a Core whose data directory has a configuration that
    /// turns the MCP server off, unless the test wrote its own: its port is a
    /// shared resource, and these tests are not about it.
    fn options(&self) -> BootOptions {
        let data_dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&data_dir).unwrap();
        let config = data_dir.join("config.json");
        if !config.exists() {
            fs::write(
                &config,
                r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
            )
            .unwrap();
        }
        BootOptions {
            data_dir: Some(data_dir),
        }
    }

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn boot_with(&self, fake: &Arc<FakeRuntime>) -> RunningCore {
        let fake = Arc::clone(fake);
        start_with(self.options(), move |_| vec![fake as Arc<dyn AgentRuntime>]).unwrap()
    }
}

fn create_agent(
    core: &RunningCore,
    project: &Project,
    runtime_id: &str,
    config: &[(&str, &str)],
) -> Agent {
    core.api()
        .create_agent(CreateAgentRequest {
            display_name: "Coder".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: runtime_id.to_owned(),
            config: config
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect::<BTreeMap<_, _>>(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap()
}

#[test]
fn closing_cortex_stops_its_running_agents_and_the_next_start_sees_them_stopped() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot_with(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = create_agent(&core, &project, RUNTIME, &[]);
    core.api().start_agent(agent.agent_id()).unwrap();

    core.shutdown().unwrap();

    assert_eq!(fake.running(), 0, "no runtime outlives the Core");
    let restarted = setup.boot_with(&fake);
    let after = restarted.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(after.state(), AgentState::Stopped);
    restarted.shutdown().unwrap();
}

#[test]
fn the_cause_of_a_failed_start_survives_a_restart() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    fake.set_start(FakeStart::ExitDuringStartup);
    let core = setup.boot_with(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = create_agent(&core, &project, RUNTIME, &[]);

    let error = core.api().start_agent(agent.agent_id()).unwrap_err();
    core.shutdown().unwrap();

    let restarted = setup.boot_with(&fake);
    let failed = restarted.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(failed.state(), AgentState::Failed);
    let failure = failed.last_failure().unwrap();
    assert_eq!(failure.code(), error.code());
    assert_eq!(failure.message(), error.message());
    restarted.shutdown().unwrap();
}

#[test]
fn starting_an_agent_whose_project_folder_is_gone_is_refused_and_changes_nothing() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot_with(&fake);
    let project_dir = setup.project_dir();
    let project = core.api().create_project("Demo", &project_dir).unwrap();
    let agent = create_agent(&core, &project, RUNTIME, &[]);
    fs::remove_dir(&project_dir).unwrap();

    let error = core.api().start_agent(agent.agent_id()).unwrap_err();

    assert_eq!(error.code(), "project.invalid_root");
    assert_eq!(core.api().get_agent(agent.agent_id()).unwrap(), agent);
    assert!(fake.sessions().is_empty());
    core.shutdown().unwrap();
}

/// The process ends between the session opening and the Agent becoming
/// `READY` (here, from a subscriber of `session.opened`, delivered in that
/// very window): the crash is not lost and the Agent never claims `READY`.
#[test]
fn a_runtime_that_ends_right_after_its_session_opens_crashes_the_agent() {
    let setup = Setup::new();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot_with(&fake);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = create_agent(&core, &project, RUNTIME, &[]);
    let crasher = Arc::clone(&fake);
    let subscription =
        core.api()
            .subscribe_events(Arc::new(move |event: &Event| -> Result<(), CortexError> {
                if event.event_type == "session.opened" {
                    crasher.sessions().last().unwrap().exit_by_itself(1);
                }
                Ok(())
            }));

    let error = core.api().start_agent(agent.agent_id()).unwrap_err();
    drop(subscription);

    assert_eq!(error.code(), "runtime.exited_unexpectedly");
    let crashed = core.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(crashed.state(), AgentState::Crashed);
    assert_eq!(
        crashed.last_failure().unwrap().code(),
        "runtime.exited_unexpectedly"
    );
    assert_eq!(fake.running(), 0);
    assert_eq!(
        core.api().start_agent(agent.agent_id()).unwrap().state(),
        AgentState::Ready,
        "no session was left behind"
    );
    core.shutdown().unwrap();
}

/// The production wiring reads the runtime's path from config.json; a path
/// that does not exist fails the start, not the Core, and says how to fix it.
#[test]
fn a_configured_claude_code_that_does_not_exist_fails_the_start_with_a_remediation() {
    let setup = Setup::new();
    let data_dir = setup.options().data_dir.unwrap();
    fs::create_dir_all(&data_dir).unwrap();
    let missing = setup.root.path().join("No Such Dir").join("claude.exe");
    fs::write(
        data_dir.join("config.json"),
        json!({
            "schema_version": 1,
            "runtimes": {"claude-code": {"executable": missing}},
            "mcp": {"enabled": false}
        })
        .to_string(),
    )
    .unwrap();
    let core = start_isolated(setup.options()).unwrap();
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = create_agent(&core, &project, "claude-code", &[]);

    let error = core.api().start_agent(agent.agent_id()).unwrap_err();

    assert_eq!(error.code(), "runtime.not_installed");
    assert!(error.message().contains("No Such Dir"));
    assert!(
        error
            .remediation()
            .unwrap()
            .contains("runtimes.claude-code.executable")
    );
    let failed = core.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(failed.state(), AgentState::Failed);
    assert_eq!(
        failed.last_failure().unwrap().code(),
        "runtime.not_installed"
    );
    core.shutdown().unwrap();
}

/// Production registers every adapter whether or not its CLI is installed:
/// the Core starts (I-L5), lists all three, and a missing CLI is a health
/// `unavailable` with a remediation, found in the background (TODO 7.5, 7.6).
#[test]
fn every_production_adapter_is_registered_and_a_missing_cli_is_unavailable_not_fatal() {
    let setup = Setup::new();
    let data_dir = setup.options().data_dir.unwrap();
    let missing = setup.root.path().join("No Such Dir");
    let runtimes: serde_json::Map<String, serde_json::Value> = [
        ("antigravity", "agy.exe"),
        ("claude-code", "claude.exe"),
        ("codex", "codex.exe"),
        ("cursor", "node.exe"),
        ("kilo", "kilo.exe"),
        ("opencode", "opencode.exe"),
    ]
    .into_iter()
    .map(|(id, exe)| (id.to_owned(), json!({"executable": missing.join(exe)})))
    .collect();
    fs::write(
        data_dir.join("config.json"),
        json!({"schema_version": 1, "runtimes": runtimes, "mcp": {"enabled": false}}).to_string(),
    )
    .unwrap();

    let core = start_isolated(setup.options()).unwrap();

    let listed: Vec<String> = core
        .api()
        .list_runtimes()
        .unwrap()
        .into_iter()
        .map(|view| view.runtime_id)
        .collect();
    assert_eq!(
        listed,
        [
            "antigravity",
            "claude-code",
            "codex",
            "cursor",
            "kilo",
            "opencode"
        ]
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    let views = loop {
        let views = core.api().list_runtimes().unwrap();
        if views
            .iter()
            .all(|view| view.health.state != HealthState::Unknown)
        {
            break views;
        }
        assert!(Instant::now() < deadline, "the boot checked every runtime");
        thread::sleep(Duration::from_millis(50));
    };
    for view in &views {
        assert_eq!(view.health.state, HealthState::Unavailable, "{view:?}");
        assert_eq!(view.health.code.as_deref(), Some("runtime.not_installed"));
        let remediation = view.health.remediation.as_deref().unwrap();
        assert!(
            remediation.contains(&format!("runtimes.{}.executable", view.runtime_id)),
            "{remediation}"
        );
    }
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    for runtime_id in ["antigravity", "codex", "cursor", "kilo", "opencode"] {
        let agent = create_agent(&core, &project, runtime_id, &[]);
        let error = core.api().start_agent(agent.agent_id()).unwrap_err();
        assert_eq!(error.code(), "runtime.not_installed", "{runtime_id}");
    }
    assert!(core.api().list_processes().unwrap().is_empty());
    core.shutdown().unwrap();
}

// ---- The installed Claude Code (opt-in) ----

const CLI_TIMEOUT: Duration = Duration::from_secs(120);

fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&events);
    let subscription =
        core.api()
            .subscribe_events(Arc::new(move |event: &Event| -> Result<(), CortexError> {
                sink.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(event.clone());
                Ok(())
            }));
    (events, subscription)
}

/// The types of the recorded events, without the background health checks of
/// the boot (`runtime.health_changed`, ADR 0009), which land at any moment.
fn types(events: &Mutex<Vec<Event>>) -> Vec<&'static str> {
    events
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .map(|event| event.event_type)
        .filter(|event_type| *event_type != "runtime.health_changed")
        .collect()
}

fn started_pid(events: &Mutex<Vec<Event>>) -> u32 {
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    let started = events
        .iter()
        .rev()
        .find(|event| event.event_type == "process.started")
        .expect("process.started was published");
    u32::try_from(started.payload["pid"].as_u64().unwrap()).unwrap()
}

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + CLI_TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(100));
    }
}

/// Whether a process with this PID runs, asked of the OS without Cortex.
fn pid_is_running(pid: u32) -> bool {
    let output = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'running' }}"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains("running")
}

fn boot_production(setup: &Setup) -> (RunningCore, Project) {
    let core = start_isolated(setup.options()).unwrap();
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    (core, project)
}

/// Create → start (handshake, no model call) → one cheap turn → stop.
/// Asserts the lifecycle and that some output arrived, never its content.
#[test]
#[ignore = "drives the installed and logged-in Claude Code CLI; run with --ignored"]
fn real_claude_code_starts_answers_one_input_and_stops_without_leftovers() {
    let setup = Setup::new();
    let (core, project) = boot_production(&setup);
    let (events, _subscription) = record_events(&core);
    let agent = create_agent(&core, &project, "claude-code", &[("model", "haiku")]);
    let id = agent.agent_id();

    let ready = core.api().start_agent(id).unwrap();
    assert_eq!(ready.state(), AgentState::Ready);
    let pid = started_pid(&events);
    assert!(pid_is_running(pid));

    core.api()
        .send_to_agent(id, "Reply with exactly the word OK and nothing else.")
        .unwrap();
    wait_until("output from Claude Code", || {
        core.api()
            .agent_output(id, None)
            .unwrap()
            .lines
            .iter()
            .any(|line| line.stream == OutputStream::Stdout && !line.text.trim().is_empty())
    });

    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(!pid_is_running(pid), "claude.exe outlived its session");
    let types = types(&events);
    assert!(types.contains(&"session.opened") && types.contains(&"session.closed"));
    assert!(
        types.contains(&"process.exited"),
        "closing stdin ends Claude Code gracefully: {types:?}"
    );
    core.shutdown().unwrap();
}

/// Killing the CLI from outside Cortex is a crash: Process `CRASHED`, Session
/// `LOST`, Agent `CRASHED` with its cause, in that order.
#[test]
#[ignore = "drives the installed and logged-in Claude Code CLI; run with --ignored"]
fn real_claude_code_killed_from_outside_crashes_the_agent_with_its_cause() {
    let setup = Setup::new();
    let (core, project) = boot_production(&setup);
    let (events, _subscription) = record_events(&core);
    let agent = create_agent(&core, &project, "claude-code", &[("model", "haiku")]);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();
    let pid = started_pid(&events);

    let killed = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/F"])
        .output()
        .unwrap();
    assert!(killed.status.success());
    wait_until("the crash to reach the agent", || {
        core.api().get_agent(id).unwrap().state() == AgentState::Crashed
    });

    let crashed = core.api().get_agent(id).unwrap();
    assert_eq!(
        crashed.last_failure().unwrap().code(),
        "runtime.exited_unexpectedly"
    );
    let types = types(&events);
    let position = |event_type| types.iter().position(|seen| *seen == event_type).unwrap();
    assert!(position("process.crashed") < position("session.lost"));
    assert!(position("session.lost") < position("agent.crashed"));
    // A crashed Agent starts again with a new session.
    assert_eq!(
        core.api().start_agent(id).unwrap().state(),
        AgentState::Ready
    );
    core.shutdown().unwrap();
    assert!(
        !pid_is_running(started_pid(&events)),
        "shutdown left claude.exe running"
    );
}

/// The terminal mode on the installed Claude Code (ADR 0006): its own
/// interface comes up in a pseudoconsole, takes a resize and is stopped, with
/// no process left. Nothing is ever typed to it, so no model is called: the
/// workspace-trust dialog of the temporary project stays unanswered.
#[test]
#[ignore = "starts the installed Claude Code CLI interactively (nothing is typed); run with --ignored"]
fn real_claude_code_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    let setup = Setup::new();
    let (core, project) = boot_production(&setup);
    let (events, _subscription) = record_events(&core);
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Terminal".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: "claude-code".to_owned(),
            config: BTreeMap::from([("model".to_owned(), "haiku".to_owned())]),
            interaction: InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();

    let ready = core.api().start_agent(id).unwrap();

    assert_eq!(ready.state(), AgentState::Ready);
    let pid = started_pid(&events);
    assert!(pid_is_running(pid));
    let session = core.api().agent_terminal(id).unwrap().unwrap().session_id;
    wait_until("the interface to be drawn", || {
        let slice = core.api().read_terminal(id, &session, None).unwrap();
        String::from_utf8_lossy(&slice.data).contains("Claude")
    });
    // The test's folder is new to Claude Code, so it first asks whether to
    // trust it, and while it asks it ignores the console's close: the stop
    // then has to end it by force (QA B-03). Answered as the start-up probe
    // does, so the stop below meets the CLI's own interface.
    let screen = |after: Option<u64>| {
        let slice = core.api().read_terminal(id, &session, after).unwrap();
        let text = cortex_domain::redaction::strip_terminal(&String::from_utf8_lossy(&slice.data));
        (text.to_lowercase().split_whitespace().collect::<String>(), slice.next)
    };
    thread::sleep(Duration::from_secs(2));
    let (shown, next) = screen(None);
    if shown.contains("trustthisfolder") || shown.contains("trustthefilesinthisfolder") {
        core.api().write_terminal(id, &session, "\u{1b}[B").unwrap();
        thread::sleep(Duration::from_millis(400));
        core.api().write_terminal(id, &session, "\r").unwrap();
        wait_until("the interface after the trust question", || {
            screen(Some(next)).0.contains("shortcuts")
        });
    }
    core.api().resize_terminal(id, &session, 100, 30).unwrap();
    assert_eq!(
        core.api()
            .send_to_agent(id, "never sent")
            .unwrap_err()
            .code(),
        "runtime.unsupported_in_terminal_mode"
    );

    let stopped = core.api().stop_agent(id).unwrap();

    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(!pid_is_running(pid), "claude.exe outlived its session");
    assert!(core.api().list_processes().unwrap().is_empty());
    let types = types(&events);
    assert!(
        types.contains(&"process.exited"),
        "closing the console ends Claude Code gracefully: {types:?}"
    );
    core.shutdown().unwrap();
}

/// The terminal mode on an installed CLI, as for Claude Code above: its own
/// interface comes up in a pseudoconsole, takes a resize, refuses structured
/// input and is stopped, with no process left. Nothing is typed, so no model
/// is called. `drawn` says whether the bytes read so far are the interface.
fn real_terminal_comes_up_resizes_and_stops(runtime_id: &str, drawn: impl Fn(&[u8]) -> bool) {
    let setup = Setup::new();
    let (core, project) = boot_production(&setup);
    let (events, _subscription) = record_events(&core);
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Terminal".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: runtime_id.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();
    let id = agent.agent_id();

    let ready = core.api().start_agent(id).unwrap();

    assert_eq!(ready.state(), AgentState::Ready);
    let pid = started_pid(&events);
    assert!(pid_is_running(pid));
    let session = core.api().agent_terminal(id).unwrap().unwrap().session_id;
    wait_until("the interface to be drawn", || {
        drawn(&core.api().read_terminal(id, &session, None).unwrap().data)
    });
    core.api().resize_terminal(id, &session, 100, 30).unwrap();
    assert_eq!(
        core.api()
            .send_to_agent(id, "never sent")
            .unwrap_err()
            .code(),
        "runtime.unsupported_in_terminal_mode"
    );

    let stopped = core.api().stop_agent(id).unwrap();

    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(!pid_is_running(pid), "the CLI outlived its session");
    assert!(core.api().list_processes().unwrap().is_empty());
    core.shutdown().unwrap();
}

/// Codex's TUI (ADR 0006): started with `--no-daemon`, so it is the only
/// process and not a client of a shared background server that would outlive
/// it. After this test no `codex.exe` of Cortex's should be left (check
/// `Get-Process codex` if other Codex windows are closed).
#[test]
#[ignore = "starts the installed Codex CLI interactively (nothing is typed); run with --ignored"]
fn real_codex_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    real_terminal_comes_up_resizes_and_stops("codex", |bytes| {
        String::from_utf8_lossy(bytes).contains("Codex")
    });
}

/// Kilo's TUI (ADR 0052): it draws its logo in block characters and no word
/// of plain text that survives the console's cursor moves.
#[test]
#[ignore = "starts the installed Kilo CLI interactively (nothing is typed); run with --ignored"]
fn real_kilo_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    real_terminal_comes_up_resizes_and_stops("kilo", |bytes| {
        String::from_utf8_lossy(bytes).contains('█')
    });
}

/// Cursor Agent's TUI (ADR 0052), started with `--trust`, so no trust
/// question waits in a new Project folder.
#[test]
#[ignore = "starts the installed Cursor Agent CLI interactively (nothing is typed); run with --ignored"]
fn real_cursor_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    real_terminal_comes_up_resizes_and_stops("cursor", |bytes| {
        String::from_utf8_lossy(bytes).contains("Cursor Agent")
    });
}

/// Antigravity's TUI (ADR 0052): in a new Project folder it asks whether to
/// trust it, which stays unanswered.
#[test]
#[ignore = "starts the installed Antigravity CLI interactively (nothing is typed); run with --ignored"]
fn real_antigravity_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    real_terminal_comes_up_resizes_and_stops("antigravity", |bytes| {
        String::from_utf8_lossy(bytes).contains("Antigravity")
    });
}

/// OpenCode's TUI (ADR 0006): OpenCode 2 is started with `--standalone`, so
/// its server is inside the tree Cortex ends, not the shared background
/// service. It paints the whole screen, so a kilobyte of drawing is the sign.
#[test]
#[ignore = "starts the installed OpenCode CLI interactively (nothing is typed); run with --ignored"]
fn real_opencode_terminal_draws_its_interface_resizes_and_stops_without_leftovers() {
    real_terminal_comes_up_resizes_and_stops("opencode", |bytes| bytes.len() >= 1024);
}

/// The final text of the first `session.turn_completed` seen, if any.
fn completed_turn_result(events: &Mutex<Vec<Event>>) -> Option<String> {
    let events = events.lock().unwrap_or_else(PoisonError::into_inner);
    let completed = events
        .iter()
        .find(|event| event.event_type == "session.turn_completed")?;
    Some(completed.payload["result"].as_str()?.to_owned())
}

/// A turn ends with its `result`: `session.turn_completed` carries Claude
/// Code's final text, after the turn's output, and the session is still there
/// to be stopped cleanly.
#[test]
#[ignore = "drives the installed and logged-in Claude Code CLI; run with --ignored"]
fn real_claude_code_completes_a_turn_and_reports_its_result() {
    let setup = Setup::new();
    let (core, project) = boot_production(&setup);
    let (events, _subscription) = record_events(&core);
    let agent = create_agent(&core, &project, "claude-code", &[("model", "haiku")]);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();
    let pid = started_pid(&events);

    core.api()
        .send_to_agent(id, "Reply with exactly: OK")
        .unwrap();
    wait_until("the turn to complete", || {
        completed_turn_result(&events).is_some()
    });

    let result = completed_turn_result(&events).unwrap();
    assert!(
        result.contains("OK"),
        "the final text of the turn: {result:?}"
    );
    let output = core.api().agent_output(id, None).unwrap();
    assert!(
        output.lines.iter().any(|line| line.text.contains("OK")),
        "the turn's output reached the Core before its end"
    );
    assert!(
        !types(&events).contains(&"session.turn_failed"),
        "the turn did not fail"
    );
    assert_eq!(
        core.api().get_agent(id).unwrap().state(),
        AgentState::Ready,
        "the session goes on after the turn"
    );
    // What the turn used reached the Usage Monitor (ADR 0047).
    let agents = core
        .usage()
        .snapshot()
        .runtimes
        .into_iter()
        .find(|runtime| runtime.runtime_id == "claude-code")
        .and_then(|runtime| runtime.agents)
        .expect("the turn's usage is in Claude Code's entry");
    println!("Claude Code agents: {agents:?}");
    assert_eq!(agents.turns, 1);
    assert!(
        agents.input_tokens > 0 && agents.output_tokens > 0,
        "{agents:?}"
    );
    assert!(agents.cost_usd.is_some_and(|cost| cost > 0.0), "{agents:?}");

    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(!pid_is_running(pid), "claude.exe outlived its session");
    assert!(core.api().list_processes().unwrap().is_empty());
    core.shutdown().unwrap();
}
