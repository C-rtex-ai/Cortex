//! Hooks and behaviors through the real composition root (TODO S11): the
//! files read at boot, the in-memory Event Bus, the Hooks Engine thread, the
//! Orchestrator's retry policy and dispatcher, the file log, and the
//! shutdown, with the fake runtime that reports the end of each turn.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest, Event, InteractionMode,
    TaskState,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::{Value, json};

const RUNTIME: &str = "turn-runtime";
const PATIENCE: Duration = Duration::from_secs(20);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new(hooks: &str, behaviors: &str) -> Self {
        let setup = Self {
            root: tempfile::tempdir().unwrap(),
        };
        let dir = setup.data_dir();
        fs::write(
            dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        fs::write(dir.join("hooks.json"), hooks).unwrap();
        fs::write(dir.join("behaviors.json"), behaviors).unwrap();
        setup
    }

    fn data_dir(&self) -> PathBuf {
        let dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn boot(&self, fake: &Arc<FakeRuntime>) -> RunningCore {
        let fake = Arc::clone(fake);
        start_with(
            BootOptions {
                data_dir: Some(self.data_dir()),
            },
            move |_| vec![fake as Arc<dyn AgentRuntime>],
        )
        .unwrap()
    }

    fn logged(&self, event: &str) -> Vec<Value> {
        fs::read_to_string(self.data_dir().join("logs").join("cortex.log"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter(|record| record["event"] == event)
            .collect()
    }
}

type Seen = Arc<Mutex<Vec<Event>>>;

/// Keeps every `hook.*` event the bus delivers.
fn watch_hooks(core: &RunningCore) -> (Seen, cortex_application::Subscription) {
    let seen = Seen::default();
    let sink = Arc::clone(&seen);
    let subscription = core.api().subscribe_events(Arc::new(move |event: &Event| {
        if event.event_type.starts_with("hook.") {
            sink.lock().unwrap().push(event.clone());
        }
        Ok(())
    }));
    (seen, subscription)
}

fn wait_hook_events(seen: &Seen, count: usize) -> Vec<Event> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let events = seen.lock().unwrap().clone();
        if events.len() >= count {
            thread::sleep(Duration::from_millis(300));
            let events = seen.lock().unwrap().clone();
            assert_eq!(events.len(), count, "{events:#?}");
            return events;
        }
        assert!(
            Instant::now() < deadline,
            "only {} hook events",
            events.len()
        );
        thread::sleep(Duration::from_millis(20));
    }
}

fn names(events: &[Event]) -> Vec<(String, String)> {
    events
        .iter()
        .map(|event| {
            (
                event.event_type.to_owned(),
                event.payload["hook"].as_str().unwrap_or("").to_owned(),
            )
        })
        .collect()
}

const HOOKS: &str = r#"{"schema_version": 1, "hooks": [
    {"name": "follow-up", "scope": "global", "trigger": "task.completed", "order": 1,
     "filter": {"task_type": "implementation"},
     "action": {"type": "create_task", "title": "Review the change", "task_type": "review"}},
    {"name": "done-notify", "scope": "global", "trigger": "task.completed", "order": 0,
     "action": {"type": "notify", "message": "A task completed"}},
    {"name": "shell", "scope": "global", "trigger": "task.completed",
     "action": {"type": "run_command", "command": "del /s *"}}
]}"#;

const BEHAVIORS: &str = r#"{"schema_version": 1, "behaviors": [
    {"name": "patient", "scope": "global",
     "retry": {"max_retries": 3, "backoff_ms": 100, "retry_on": ["failed"]},
     "idle": {"release_after_secs": 600},
     "permissions": {"git.force_push": "allow"}},
    {"name": "typo", "scope": "global", "retyr": {}}
]}"#;

#[test]
fn hooks_and_behaviors_from_the_data_directory_run_through_the_real_core() {
    let setup = Setup::new(HOOKS, BEHAVIORS);
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));
    fake.set_turns(FakeTurns::Complete);
    common::seed_verified_project(&setup.data_dir(), &setup.project_dir());
    let core = setup.boot(&fake);
    let (seen, _watching) = watch_hooks(&core);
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

    let created = core
        .api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Ship".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Implement".to_owned(),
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

    // The user's Task completes: the notification, then the follow-up Task;
    // that one completes too: only the notification (the filter keeps the
    // follow-up hook out, and its chain would refuse it anyway).
    let events = wait_hook_events(&seen, 3);
    assert_eq!(
        names(&events),
        [
            ("hook.executed".to_owned(), "done-notify".to_owned()),
            ("hook.executed".to_owned(), "follow-up".to_owned()),
            ("hook.executed".to_owned(), "done-notify".to_owned()),
        ]
    );
    assert_eq!(
        events[2].payload["origin"]["hooks"],
        json!(["follow-up", "done-notify"])
    );
    let objectives = core.api().list_objectives().unwrap();
    assert_eq!(objectives.len(), 2);
    let review = &objectives[1].tasks[0].task;
    assert_eq!(review.title(), "Review the change");
    assert_eq!(review.status(), TaskState::Completed);
    assert_eq!(review.origin().unwrap().hooks(), ["follow-up"]);
    let policy = created.tasks[0].task.retry_policy();
    assert_eq!(
        (
            policy.max_retries,
            policy.backoff_ms,
            policy.retry_on.failed,
            policy.retry_on.crashed
        ),
        (3, 100, true, false),
        "the retry behavior set the S8 retry policy"
    );

    let begun = Instant::now();
    core.shutdown().unwrap();
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "the hooks and the idle monitor end"
    );

    let loaded = &setup.logged("policies.loaded")[0];
    assert_eq!(loaded["fields"]["hooks"], 2);
    assert_eq!(loaded["fields"]["invalid_hooks"], 1);
    assert_eq!(loaded["fields"]["invalid_behaviors"], 1);
    let ignored = &setup.logged("behavior.permission_ignored")[0];
    assert_eq!(ignored["fields"]["critical"], "git.force_push");
    assert!(
        setup.logged("hook.invalid")[0]["fields"]["problem"]
            .as_str()
            .unwrap()
            .contains("run_command")
    );
    assert_eq!(setup.logged("hook.executed").len(), 3);
    assert_eq!(setup.logged("hook.notification").len(), 2);
}

#[test]
fn unreadable_policy_files_never_stop_the_core() {
    let setup = Setup::new("{ not json", r#"{"schema_version": 7, "behaviors": []}"#);
    let fake = Arc::new(FakeRuntime::with_turns(RUNTIME));

    let core = setup.boot(&fake);

    assert!(core.api().list_projects().unwrap().is_empty());
    core.shutdown().unwrap();
    assert!(
        setup.logged("hook.invalid")[0]["fields"]["problem"]
            .as_str()
            .unwrap()
            .contains("not a valid record")
    );
    assert!(
        setup.logged("behavior.invalid")[0]["fields"]["problem"]
            .as_str()
            .unwrap()
            .contains("schema_version")
    );
}

// ---- The installed Claude Code (opt-in) ----

/// Whether a process with this PID runs, asked of the OS without Cortex.
fn pid_is_running(pid: u64) -> bool {
    let output = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("if (Get-Process -Id {pid} -ErrorAction SilentlyContinue) {{ 'running' }}"),
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains("running")
}

/// The validation of TODO S11 on the real runtime: a notification hook on
/// `task.completed` and an idle behavior of 60 s. One cheap `haiku` turn.
#[test]
#[ignore = "drives the installed and logged-in Claude Code CLI for about 90 s; run with --ignored"]
fn real_claude_code_runs_a_hooked_task_then_is_released_when_idle() {
    let setup = Setup::new(
        r#"{"schema_version": 1, "hooks": [
            {"name": "done-notify", "scope": "global", "trigger": "task.completed",
             "action": {"type": "notify", "message": "A task completed"}}]}"#,
        r#"{"schema_version": 1, "behaviors": [
            {"name": "release-idle", "scope": "global", "idle": {"release_after_secs": 60}}]}"#,
    );
    fs::write(
        setup.data_dir().join("config.json"),
        r#"{"schema_version": 1, "mcp": {"enabled": false},
            "resources": {"max_active_processes": 1}}"#,
    )
    .unwrap();
    common::seed_verified_project(&setup.data_dir(), &setup.project_dir());
    let core = cortex_bootstrap::start_isolated(BootOptions {
        data_dir: Some(setup.data_dir()),
    })
    .unwrap();
    let (seen, _watching) = watch_hooks(&core);
    let all = Seen::default();
    let sink = Arc::clone(&all);
    let _all = core.api().subscribe_events(Arc::new(move |event: &Event| {
        sink.lock().unwrap().push(event.clone());
        Ok(())
    }));
    let project = core.api().list_projects().unwrap().remove(0);
    let create = |name: &str| {
        core.api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: "claude-code".to_owned(),
                config: BTreeMap::from([("model".to_owned(), "haiku".to_owned())]),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap()
    };
    let worker = create("Worker");
    let spare = create("Spare");
    core.api().start_agent(worker.agent_id()).unwrap();
    let pid = all
        .lock()
        .unwrap()
        .iter()
        .rev()
        .find(|event| event.event_type == "process.started")
        .and_then(|event| event.payload["pid"].as_u64())
        .unwrap();
    assert_eq!(
        core.api().start_agent(spare.agent_id()).unwrap_err().code(),
        "resource.limit_reached",
        "the only process slot is taken"
    );

    core.api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Say OK".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "ok".to_owned(),
                title: "Reply OK".to_owned(),
                description: "Reply with exactly the word OK and nothing else.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: Some(0),
            }],
        })
        .unwrap();
    let events = wait_hook_events(&seen, 1);
    assert_eq!(events[0].payload["hook"], "done-notify");
    assert_eq!(events[0].payload["outcome"], "executed");
    assert!(events[0].payload["duration_ms"].is_u64());

    let deadline = Instant::now() + Duration::from_secs(150);
    while core.api().get_agent(worker.agent_id()).unwrap().state()
        != cortex_application::AgentState::Stopped
    {
        assert!(
            Instant::now() < deadline,
            "the idle Agent was never released"
        );
        thread::sleep(Duration::from_millis(500));
    }
    assert!(!pid_is_running(pid), "claude.exe outlived the idle release");
    let restarted = core.api().start_agent(spare.agent_id()).unwrap();
    assert_eq!(
        restarted.state(),
        cortex_application::AgentState::Ready,
        "the slot is free again"
    );
    core.api().stop_agent(spare.agent_id()).unwrap();
    core.shutdown().unwrap();

    let released = &setup.logged("agent.idle_released")[0];
    assert_eq!(released["fields"]["idle_limit_secs"], 60);
    assert_eq!(setup.logged("hook.notification").len(), 1);
}
