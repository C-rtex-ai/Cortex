//! Isolated Tasks through the real composition root (sprint session 11, ADR
//! 0027): real Git worktrees under the data directory, the real sealer and
//! verification, and the fake runtime standing for an agent that can run a
//! turn in another folder. The test writes what that agent would.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentId, AttemptOutcome, CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest,
    InteractionMode, Project, TaskId, TaskState, TaskView,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use cortex_domain::workspace::WORKSPACE_ISOLATION;
use serde_json::{Value, json};

const RUNTIME: &str = "isolating-runtime";
/// Longer than the default retry backoff (5 s).
const PATIENCE: Duration = Duration::from_secs(20);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    /// `None` when this system has no Git to test with.
    fn new() -> Option<Self> {
        let git = Command::new("git").arg("--version").output().ok()?;
        git.status.success().then(|| Self {
            root: tempfile::tempdir().unwrap(),
        })
    }

    /// The data directory, with the MCP server off and the project's
    /// verification passing.
    fn data_dir(&self) -> PathBuf {
        let dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&dir).unwrap();
        let config = dir.join("config.json");
        if !config.exists() {
            fs::write(
                &config,
                r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
            )
            .unwrap();
        }
        common::seed_verified_project(&dir, &self.project_dir());
        dir
    }

    /// The project folder: the top of a Git repository with one commit.
    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        if !dir.join(".git").exists() {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("README.md"), "demo\n").unwrap();
            git(&dir, &["init", "-q"]);
            git(&dir, &["add", "."]);
            git(&dir, &["commit", "-qm", "base"]);
        }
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

/// The test's own Git, with an identity for its commits.
fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
        .args(["-c", "core.safecrlf=false"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// A started structured Agent of the isolating runtime.
fn agent(core: &RunningCore, project: &Project, name: &str) -> AgentId {
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    core.api().start_agent(agent.agent_id()).unwrap();
    agent.agent_id().clone()
}

/// A Task that writes `paths` in a worktree of its own, on `agent`.
fn isolated(key: &str, paths: &[&str], agent: &AgentId) -> CreateTaskRequest {
    CreateTaskRequest {
        model: None,
        key: key.to_owned(),
        title: format!("Task {key}"),
        description: format!("Do {key}."),
        task_type: None,
        priority: None,
        depends_on: Vec::new(),
        assigned_agent_id: Some(agent.clone()),
        requirements: vec![WORKSPACE_ISOLATION.to_owned()],
        outputs: Vec::new(),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        timeout_secs: None,
        max_retries: None,
    }
}

fn create(core: &RunningCore, project: &Project, tasks: Vec<CreateTaskRequest>) -> Vec<TaskId> {
    core.api()
        .create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Isolated work".to_owned(),
            tasks,
        })
        .unwrap()
        .tasks
        .iter()
        .map(|view| view.task.task_id().clone())
        .collect()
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

fn wait_status(core: &RunningCore, id: &TaskId, status: TaskState) -> TaskView {
    wait_for(core, id, |view| view.task.status() == status)
}

/// The worktree of the running attempt of `id`, once it is recorded.
fn running_worktree(core: &RunningCore, id: &TaskId) -> PathBuf {
    let view = wait_for(core, id, |view| {
        view.task.status() == TaskState::Running
            && view
                .executions
                .last()
                .is_some_and(|attempt| attempt.workspace().is_some())
    });
    view.executions
        .last()
        .unwrap()
        .workspace()
        .unwrap()
        .path
        .clone()
}

fn wait_until(what: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + PATIENCE;
    while !done() {
        assert!(Instant::now() < deadline, "{what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// The sealed acceptance of S11: two Tasks of one repository write at once,
/// each in its own worktree, nothing reaches the project folder on its own,
/// and a person's integration stages one result and refuses, with nothing
/// changed, what would mix with or overwrite the user's work.
#[test]
fn isolated_tasks_write_their_own_worktrees_at_once_and_only_an_integration_reaches_the_project() {
    let Some(setup) = Setup::new() else {
        eprintln!("no Git on this system: nothing to check");
        return;
    };
    let fake = Arc::new(FakeRuntime::isolating(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let api = core.api();
    let project = api.list_projects().unwrap().remove(0);
    let first = agent(&core, &project, "First");
    let second = agent(&core, &project, "Second");
    let ids = create(
        &core,
        &project,
        vec![
            isolated("a", &["a"], &first),
            isolated("b", &["b"], &second),
        ],
    );
    let (a, b) = (ids[0].clone(), ids[1].clone());
    let project_dir = setup.project_dir();
    let head = git(&project_dir, &["rev-parse", "HEAD"]);

    let (a_tree, b_tree) = (running_worktree(&core, &a), running_worktree(&core, &b));
    let sessions = fake.sessions();
    wait_until("both turns were sent", || {
        sessions.iter().all(|session| !session.inputs().is_empty())
    });

    assert_ne!(a_tree, b_tree);
    let worktrees = fs::canonicalize(setup.data_dir().join("worktrees")).unwrap();
    for (tree, id) in [(&a_tree, &a), (&b_tree, &b)] {
        assert_eq!(
            fs::canonicalize(tree).unwrap(),
            worktrees.join(id.as_str()),
            "under the data directory, named by its task"
        );
    }
    assert_eq!(sessions[0].dirs(), [Some(a_tree.clone())]);
    assert_eq!(sessions[1].dirs(), [Some(b_tree.clone())]);
    // What the two agents write, at the same time: their own file, and one
    // file each writes differently.
    for (tree, name) in [(&a_tree, "a"), (&b_tree, "b")] {
        fs::create_dir_all(tree.join(name)).unwrap();
        fs::write(tree.join(name).join("out.txt"), format!("from {name}\n")).unwrap();
        fs::write(tree.join("shared.txt"), format!("{name}'s version\n")).unwrap();
    }
    assert_eq!(
        git(&project_dir, &["status", "--porcelain"]),
        "",
        "nothing reached the project folder"
    );
    for session in &sessions {
        session.complete_turn("done");
    }
    wait_status(&core, &a, TaskState::Completed);
    let b_done = wait_status(&core, &b, TaskState::Completed);
    assert_eq!(
        git(&project_dir, &["status", "--porcelain"]),
        "",
        "a completed task waits in its worktree for a person"
    );
    assert_eq!(b_done.task.integration(), None);

    let integrated = api.integrate_task(&a, Some("reviewed")).unwrap();

    assert!(integrated.task.integration().is_some());
    let status = git(&project_dir, &["status", "--porcelain"]);
    assert!(status.contains("A  a/out.txt"), "{status}");
    assert!(status.contains("A  shared.txt"), "{status}");
    assert!(!status.contains("b/"), "{status}");
    assert_eq!(
        git(&project_dir, &["rev-parse", "HEAD"]),
        head,
        "nothing was committed for the user"
    );
    assert!(!a_tree.exists(), "the integrated worktree is removed");
    assert!(git(&project_dir, &["branch", "--list", &format!("cortex/{a}")]).contains("cortex/"));
    assert_eq!(
        api.integrate_task(&b, None).unwrap_err().code(),
        "workspace.index_not_clean",
        "never mixed with what is staged"
    );
    git(&project_dir, &["commit", "-qm", "the result of a"]);
    let refused = api.integrate_task(&b, None).unwrap_err();
    assert_eq!(refused.code(), "workspace.conflict");
    assert!(
        refused.message().contains("shared.txt"),
        "{}",
        refused.message()
    );
    assert_eq!(
        git(&project_dir, &["status", "--porcelain"]),
        "",
        "nothing changed"
    );
    assert_eq!(
        fs::read_to_string(b_tree.join("b").join("out.txt")).unwrap(),
        "from b\n",
        "b's work stays where it is"
    );
    core.shutdown().unwrap();
}

/// A crash with an isolated attempt running: the boot recovery ends the
/// attempt, which ends its lease, leaves every folder under the worktrees
/// (the Task's and one nobody can prove is a Task's), and never ends a live
/// process whose identity is not the recorded one. The retry goes on in the
/// same worktree, with what the first attempt left there.
#[test]
fn a_crash_releases_the_lease_keeps_every_worktree_and_kills_no_process_it_cannot_prove() {
    let Some(setup) = Setup::new() else {
        eprintln!("no Git on this system: nothing to check");
        return;
    };
    let fake = Arc::new(FakeRuntime::isolating(RUNTIME));
    fake.set_turns(FakeTurns::Hold);
    let core = setup.boot(&fake);
    let project = core.api().list_projects().unwrap().remove(0);
    let worker = agent(&core, &project, "Worker");
    let a = create(&core, &project, vec![isolated("a", &["src"], &worker)]).remove(0);
    let tree = running_worktree(&core, &a);
    fs::create_dir_all(tree.join("src")).unwrap();
    fs::write(tree.join("src").join("wip.txt"), "half done\n").unwrap();
    let stray = setup.data_dir().join("worktrees").join("stray-folder");
    fs::create_dir_all(&stray).unwrap();
    fs::write(stray.join("notes.txt"), "not a task's\n").unwrap();
    let attempt = core.api().get_task(&a).unwrap().executions[0].clone();
    // A crash: nothing is stopped, only the states are persisted.
    drop(core);
    // The attempt's process record, whose PID now names another program:
    // this test.
    fs::write(
        setup.data_dir().join("processes.json"),
        json!({
            "schema_version": 1,
            "processes": [{
                "process_id": "process-of-a",
                "session_id": attempt.session_id().as_str(),
                "agent_id": attempt.agent_id().as_str(),
                "pid": std::process::id(),
                "os_created": 1,
                "executable": "C:\\Gone\\codex.exe",
                "started_at": 1_000,
            }],
        })
        .to_string(),
    )
    .unwrap();
    fake.set_turns(FakeTurns::Complete);

    let core = setup.boot(&fake);

    let recovered = core.api().get_task(&a).unwrap();
    assert_eq!(recovered.task.status(), TaskState::Ready);
    assert_eq!(
        recovered.executions[0].outcome(),
        Some(AttemptOutcome::Crashed)
    );
    assert_eq!(
        fs::read_to_string(tree.join("src").join("wip.txt")).unwrap(),
        "half done\n",
        "the worktree the attempt owned is kept, with its work"
    );
    assert_eq!(
        fs::read_to_string(stray.join("notes.txt")).unwrap(),
        "not a task's\n",
        "a folder nobody can prove is a task's is left alone"
    );
    let report = setup.logged("recovery.completed").pop().unwrap();
    assert_eq!(report["fields"]["orphans_terminated"], json!(0), "{report}");
    assert_eq!(
        report["fields"]["process_records_dropped"],
        json!(1),
        "{report}"
    );

    // The lease ended with the attempt: a task writing the same paths runs
    // while `a` waits for its agent.
    let other = agent(&core, &project, "Other");
    let b = create(&core, &project, vec![isolated("b", &["src/x.rs"], &other)]).remove(0);
    wait_status(&core, &b, TaskState::Completed);

    core.api().start_agent(&worker).unwrap();
    let done = wait_status(&core, &a, TaskState::Completed);

    assert_eq!(done.executions.len(), 2, "one new attempt, never more");
    assert_eq!(
        done.executions[1]
            .workspace()
            .map(|workspace| &workspace.path),
        Some(&tree),
        "the retry ran where the first attempt left its work"
    );
    assert!(tree.join("src").join("wip.txt").exists());
    core.shutdown().unwrap();
}
