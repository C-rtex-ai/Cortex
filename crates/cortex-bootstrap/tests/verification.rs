//! Verification of a Task's completion by evidence (ADR 0020) through the
//! real Core: the real Process Manager runs real commands (`hostname`,
//! `cmd.exe`, a `.cmd` file) for the turns of a fake runtime.

#![cfg(windows)]

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentState, CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest, Evidence,
    InteractionMode, TaskId, TaskState, TaskView, VerificationStatus,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::{Value, json};

const RUNTIME: &str = "turn-runtime";
const PATIENCE: Duration = Duration::from_secs(30);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    /// A data directory whose project runs `verification`, with MCP off.
    fn new(verification: Value) -> Self {
        let setup = Self {
            root: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(setup.data_dir()).unwrap();
        fs::create_dir_all(setup.project_dir()).unwrap();
        fs::write(
            setup.data_dir().join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        common::seed_project(&setup.data_dir(), &setup.project_dir(), verification);
        setup
    }

    fn data_dir(&self) -> PathBuf {
        self.root.path().join("Cortex Data")
    }

    /// With a blank, as in the WP-06 sandbox path.
    fn project_dir(&self) -> PathBuf {
        self.root.path().join("My Project")
    }

    /// The Core with one started structured Agent whose turns complete.
    fn boot(&self) -> (RunningCore, cortex_application::AgentId) {
        let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
        fake.set_turns(FakeTurns::Complete);
        let core = start_with(
            BootOptions {
                data_dir: Some(self.data_dir()),
            },
            move |_| vec![fake as Arc<dyn AgentRuntime>],
        )
        .unwrap();
        let project = core.api().list_projects().unwrap().remove(0);
        let agent = core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: "Worker".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        core.api().start_agent(agent.agent_id()).unwrap();
        (core, agent.agent_id().clone())
    }

    fn processes_record(&self) -> Value {
        fs::read_to_string(self.data_dir().join("processes.json"))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or(Value::Null)
    }
}

fn task_of(core: &RunningCore, max_retries: Option<u32>) -> TaskId {
    let project = core.api().list_projects().unwrap().remove(0);
    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Verify it".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Fix the slug".to_owned(),
                description: "Make the tests pass.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries,
            }],
        })
        .unwrap();
    created.tasks[0].task.task_id().clone()
}

fn wait_for(core: &RunningCore, id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let view = core.api().get_task(id).unwrap();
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

fn verification_of(view: &TaskView) -> Option<cortex_application::VerificationRecord> {
    view.executions
        .last()
        .and_then(|attempt| attempt.verification())
        .cloned()
}

/// How many processes of this machine have `marker` in their command line,
/// as the OS reports them (not as Cortex believes).
fn processes_with(marker: &str) -> usize {
    let filter =
        format!("CommandLine like '%{marker}%' and not CommandLine like '%Get-CimInstance%'");
    let output = Command::new("powershell")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &format!("@(Get-CimInstance Win32_Process -Filter \"{filter}\").Count"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .unwrap_or(0)
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_passing_command_completes_the_task_with_its_evidence_and_leaves_no_process() {
    let setup = Setup::new(json!({ "command": ["hostname"] }));
    let (core, agent) = setup.boot();
    let id = task_of(&core, None);

    let done = wait_for(&core, &id, |view| {
        view.task.status() == TaskState::Completed
    });

    let result = done.task.result().unwrap();
    assert!(
        matches!(&result.evidence, Some(Evidence::Verification { exit_code: 0, fingerprint, .. }) if fingerprint.starts_with("sha256:")),
        "{:?}",
        result.evidence
    );
    let record = verification_of(&done).unwrap();
    assert_eq!(record.status, VerificationStatus::Passed);
    assert_eq!(record.exit_code, Some(0));
    assert!(record.duration_ms.is_some());
    assert!(
        !record.stdout.unwrap().text.is_empty(),
        "hostname printed the name"
    );
    wait_until("the agent was never released", || {
        core.api().get_agent(&agent).unwrap().state() == AgentState::Ready
    });
    wait_until("the verification's record was never forgotten", || {
        setup.processes_record()["processes"]
            .as_array()
            .is_some_and(Vec::is_empty)
    });
    core.shutdown().unwrap();
}

#[test]
fn a_failing_command_never_completes_the_task_and_a_person_approves_it() {
    let setup = Setup::new(json!({ "command": ["cmd", "/d", "/c", "exit", "3"] }));
    let (core, _agent) = setup.boot();
    let id = task_of(&core, Some(0));

    let blocked = wait_for(&core, &id, |view| view.task.status() == TaskState::Blocked);

    assert_eq!(blocked.task.result(), None);
    let cause = blocked.task.cause().unwrap();
    assert_eq!(cause.code, "verification.failed");
    assert!(
        cause.message.contains("exited with 3 (expected 0)"),
        "{}",
        cause.message
    );
    assert_eq!(verification_of(&blocked).unwrap().exit_code, Some(3));

    let approved = core.api().approve_task(&id, None, Some("flaky")).unwrap();
    assert_eq!(approved.task.status(), TaskState::Completed);
    assert!(matches!(
        approved.task.result().unwrap().evidence,
        Some(Evidence::HumanApproval { .. })
    ));
    core.shutdown().unwrap();
}

#[test]
fn a_batch_file_runs_through_the_layer_with_its_arguments_intact() {
    let root = tempfile::tempdir().unwrap();
    let script = root.path().join("tools dir").join("check.cmd");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(&script, "@echo [%~1] [%~2]\r\n@exit /b 0\r\n").unwrap();
    let setup = Setup::new(json!({ "command": [script.to_str().unwrap(), "a b", "c"] }));
    let (core, _agent) = setup.boot();
    let id = task_of(&core, Some(0));

    let done = wait_for(&core, &id, |view| {
        view.task.status().is_terminal() || view.task.status() == TaskState::Blocked
    });

    let record = verification_of(&done).unwrap();
    assert_eq!(record.status, VerificationStatus::Passed, "{record:?}");
    assert_eq!(record.stdout.unwrap().text.trim(), "[a b] [c]");
    core.shutdown().unwrap();
}

#[test]
fn the_command_inherits_nothing_of_the_cortex_environment() {
    // Cargo gives every test process CARGO_PKG_*: `set` must find none.
    assert!(std::env::var("CARGO_PKG_NAME").is_ok());
    let setup = Setup::new(json!({
        "command": ["cmd", "/d", "/c", "set", "CARGO_PKG"],
        "expected_exit_code": 1,
    }));
    let (core, _agent) = setup.boot();
    let id = task_of(&core, Some(0));

    let done = wait_for(&core, &id, |view| {
        view.task.status() == TaskState::Completed || view.task.status() == TaskState::Blocked
    });

    let record = verification_of(&done).unwrap();
    assert_eq!(record.status, VerificationStatus::Passed, "{record:?}");
    core.shutdown().unwrap();
}

/// A project verified by `["npm", "test"]`, whose test prints and exits with
/// `code`. `npm` resolves to `npm.cmd` (PATHEXT) and runs through the `.cmd`
/// layer; Node must be installed.
fn npm_project(code: i32) -> Setup {
    let setup = Setup::new(json!({ "command": ["npm", "test"] }));
    fs::write(
        setup.project_dir().join("package.json"),
        r#"{"name": "fixture", "version": "1.0.0", "private": true, "scripts": {"test": "node test.js"}}"#,
    )
    .unwrap();
    fs::write(
        setup.project_dir().join("test.js"),
        format!("console.log('tests ran'); process.exit({code});\n"),
    )
    .unwrap();
    setup
}

#[test]
fn npm_test_passing_completes_the_task() {
    let setup = npm_project(0);
    let (core, _agent) = setup.boot();
    let id = task_of(&core, Some(0));

    let done = wait_for(&core, &id, |view| {
        view.task.status() == TaskState::Completed || view.task.status() == TaskState::Blocked
    });

    let record = verification_of(&done).unwrap();
    assert_eq!(record.status, VerificationStatus::Passed, "{record:?}");
    assert_eq!(record.exit_code, Some(0));
    let stdout = record.stdout.unwrap().text;
    assert!(stdout.contains("tests ran"), "npm ran the test: {stdout}");
    assert!(matches!(
        done.task.result().unwrap().evidence,
        Some(Evidence::Verification { exit_code: 0, .. })
    ));
    core.shutdown().unwrap();
}

#[test]
fn npm_test_failing_blocks_the_task() {
    let setup = npm_project(1);
    let (core, _agent) = setup.boot();
    let id = task_of(&core, Some(0));

    let blocked = wait_for(&core, &id, |view| {
        view.task.status() == TaskState::Completed || view.task.status() == TaskState::Blocked
    });

    assert_eq!(blocked.task.status(), TaskState::Blocked);
    assert_eq!(blocked.task.result(), None);
    assert_eq!(blocked.task.cause().unwrap().code, "verification.failed");
    let record = verification_of(&blocked).unwrap();
    assert_eq!(record.status, VerificationStatus::Failed, "{record:?}");
    assert_eq!(record.exit_code, Some(1));
    assert!(
        record.stdout.unwrap().text.contains("tests ran"),
        "the test ran and failed"
    );
    core.shutdown().unwrap();
}

fn hanging(marker: &str) -> Value {
    json!({ "command": ["cmd", "/d", "/c", "ping", "-n", "60", marker] })
}

#[test]
fn cancelling_during_the_verification_leaves_no_process() {
    let marker = "127.0.0.41";
    let setup = Setup::new(hanging(marker));
    let (core, agent) = setup.boot();
    let id = task_of(&core, None);
    wait_for(&core, &id, |view| {
        verification_of(view).is_some_and(|record| record.status == VerificationStatus::Running)
    });
    wait_until("the command never started", || processes_with(marker) >= 2);

    let cancelled = core.api().cancel_task(&id).unwrap();

    assert_eq!(cancelled.task.status(), TaskState::Cancelled);
    wait_until("cmd.exe or its ping outlived the cancellation", || {
        processes_with(marker) == 0
    });
    wait_until("the agent was never released", || {
        core.api().get_agent(&agent).unwrap().state() == AgentState::Ready
    });
    let view = core.api().get_task(&id).unwrap();
    assert_eq!(
        verification_of(&view).unwrap().status,
        VerificationStatus::Cancelled
    );
    core.shutdown().unwrap();
}

#[test]
fn a_shutdown_during_the_verification_cancels_it_and_leaves_no_process() {
    let marker = "127.0.0.42";
    let setup = Setup::new(hanging(marker));
    let (core, _agent) = setup.boot();
    let id = task_of(&core, None);
    wait_until("the command never started", || processes_with(marker) >= 2);

    core.shutdown().unwrap();

    wait_until("the verification outlived the Core", || {
        processes_with(marker) == 0
    });
    let stored: Value = serde_json::from_str(
        &fs::read_to_string(setup.data_dir().join("objectives.json")).unwrap(),
    )
    .unwrap();
    let task = &stored["objectives"][0]["tasks"][0];
    assert_eq!(task["task_id"], id.as_str());
    assert_eq!(task["status"], "READY", "the next run takes it again");
    let execution = &stored["objectives"][0]["executions"][0];
    assert_eq!(execution["task_id"], id.as_str());
    assert_eq!(execution["state"], "CANCELLED");
    assert_eq!(execution["verification"]["status"], "CANCELLED");
}
