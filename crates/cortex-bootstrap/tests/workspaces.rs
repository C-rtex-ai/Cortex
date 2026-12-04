//! Switches the real Core between workspaces (ADR 0017): each data directory
//! keeps its own Agents, the switch stops the running ones and frees the
//! directory it leaves, and a target that cannot start brings the previous
//! workspace back.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_application::{Agent, AgentState, CreateAgentRequest, InteractionMode};
use cortex_bootstrap::{
    BootOptions, RunningCore, WorkspaceHistory, WorkspaceSwitch, start_with, switch_workspace_with,
    workspace_history_in,
};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::Value;

const RUNTIME: &str = "test-runtime";

struct Setup {
    root: tempfile::TempDir,
    fake: Arc<FakeRuntime>,
    history: WorkspaceHistory,
}

impl Setup {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let history = workspace_history_in(root.path().join("Default"));
        Self {
            root,
            fake: Arc::new(FakeRuntime::new(RUNTIME)),
            history,
        }
    }

    /// The `.cortex` folder of a workspace, with the MCP server off: its port
    /// is a shared resource, and these tests are not about it.
    fn workspace(&self, name: &str) -> PathBuf {
        let dir = self.root.path().join(name).join(".cortex");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        dir
    }

    fn runtimes(
        &self,
    ) -> impl Fn(&cortex_bootstrap::RuntimeContext<'_>) -> Vec<Arc<dyn AgentRuntime>> {
        let fake = Arc::clone(&self.fake);
        move |_| vec![Arc::clone(&fake) as Arc<dyn AgentRuntime>]
    }

    fn boot(&self, data_dir: &Path) -> RunningCore {
        start_with(
            BootOptions {
                data_dir: Some(data_dir.to_path_buf()),
            },
            self.runtimes(),
        )
        .unwrap()
    }

    fn switch(&self, current: &RunningCore, target: &Path) -> WorkspaceSwitch {
        switch_workspace_with(
            current,
            target.to_path_buf(),
            Some(&self.history),
            self.runtimes(),
        )
    }

    /// A Project and a started Agent in the workspace of `core`.
    fn running_agent(&self, core: &RunningCore) -> Agent {
        let project_dir = self.root.path().join("My Project");
        fs::create_dir_all(&project_dir).unwrap();
        let project = core.api().create_project("Demo", &project_dir).unwrap();
        let agent = core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: "Reviewer".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        core.api().start_agent(agent.agent_id()).unwrap()
    }
}

fn switched(outcome: WorkspaceSwitch) -> RunningCore {
    match outcome {
        WorkspaceSwitch::Switched(core) => core,
        _ => panic!("the switch did not reach the target"),
    }
}

fn logged(data_dir: &Path, event: &str) -> Vec<Value> {
    fs::read_to_string(data_dir.join("logs").join("cortex.log"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["event"] == event)
        .collect()
}

#[test]
fn each_workspace_keeps_its_own_agents_and_the_switch_stops_and_frees_the_one_it_leaves() {
    let setup = Setup::new();
    let first = setup.workspace("First");
    let second = setup.root.path().join("Second");
    let second_data = second.join(".cortex");

    let core = setup.boot(&first);
    let agent = setup.running_agent(&core);
    assert_eq!(agent.state(), AgentState::Ready);

    // A folder that does not exist yet becomes a new, empty workspace.
    let core = switched(setup.switch(&core, &second));
    assert_eq!(core.data_dir(), second_data);
    assert_eq!(core.api().phase(), CorePhase::Ready);
    assert!(core.api().list_agents().unwrap().is_empty());
    assert!(core.api().list_projects().unwrap().is_empty());
    assert_eq!(logged(&first, "workspace.switching").len(), 1);
    assert_eq!(logged(&second_data, "workspace.switched").len(), 1);
    assert_eq!(
        setup.history.recent(&correlation_id()).unwrap(),
        [second_data.clone(), first.clone()]
    );

    // The first workspace was released, and its Agent was stopped, not lost.
    let core = switched(setup.switch(&core, &first));
    let agents = core.api().list_agents().unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].agent_id(), agent.agent_id());
    assert_eq!(agents[0].state(), AgentState::Stopped);
    assert_eq!(
        setup.history.recent(&correlation_id()).unwrap(),
        [first, second_data]
    );
    core.shutdown().unwrap();
}

#[test]
fn a_refused_target_leaves_the_current_core_and_its_agents_running() {
    let setup = Setup::new();
    let first = setup.workspace("First");
    let busy = setup.workspace("Busy");
    let core = setup.boot(&first);
    let agent = setup.running_agent(&core);
    let other = setup.boot(&busy);

    for (target, code) in [
        (busy.clone(), "instance.already_running"),
        (first.clone(), "workspace.already_open"),
        (PathBuf::from("relative"), "workspace.invalid_path"),
    ] {
        match setup.switch(&core, &target) {
            WorkspaceSwitch::Refused(error) => assert_eq!(error.code(), code),
            _ => panic!("{} was not refused", target.display()),
        }
    }

    assert_eq!(core.api().phase(), CorePhase::Ready);
    let agent = core.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(agent.state(), AgentState::Ready);
    assert_eq!(logged(&first, "workspace.switch_refused").len(), 3);
    assert!(setup.history.recent(&correlation_id()).unwrap().is_empty());
    other.shutdown().unwrap();
    core.shutdown().unwrap();
}

#[test]
fn a_target_that_cannot_start_brings_the_previous_workspace_back() {
    let setup = Setup::new();
    let first = setup.workspace("First");
    let broken = setup.root.path().join("Broken").join(".cortex");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("config.json"), "{ not json").unwrap();
    let core = setup.boot(&first);
    let agent = setup.running_agent(&core);

    let (core, error) = match setup.switch(&core, &broken) {
        WorkspaceSwitch::Restored { core, error } => (core, error),
        _ => panic!("the previous workspace did not come back"),
    };
    assert_eq!(error.code(), "config.invalid");
    assert_eq!(core.data_dir(), first);
    assert_eq!(core.api().phase(), CorePhase::Ready);
    let agent = core.api().get_agent(agent.agent_id()).unwrap();
    assert_eq!(agent.state(), AgentState::Stopped);
    let failures = logged(&first, "workspace.switch_failed");
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0]["fields"]["code"], "config.invalid");
    // Nothing is remembered, and the broken folder is not held.
    assert!(setup.history.recent(&correlation_id()).unwrap().is_empty());
    fs::write(
        broken.join("config.json"),
        r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
    )
    .unwrap();
    switched(setup.switch(&core, &broken)).shutdown().unwrap();
}

#[test]
fn when_neither_workspace_starts_no_core_runs_and_no_directory_stays_locked() {
    let setup = Setup::new();
    let first = setup.workspace("First");
    let broken = setup.root.path().join("Broken").join(".cortex");
    fs::create_dir_all(&broken).unwrap();
    fs::write(broken.join("config.json"), "{ not json").unwrap();
    let core = setup.boot(&first);
    // Read at boot only: the running Core is unaffected until it restarts.
    fs::write(first.join("config.json"), "{ not json either").unwrap();

    match setup.switch(&core, &broken) {
        WorkspaceSwitch::Failed {
            error,
            restore_error,
        } => {
            assert_eq!(error.code(), "config.invalid");
            assert_eq!(restore_error.code(), "config.invalid");
            assert!(restore_error.message().contains("First"));
        }
        _ => panic!("a Core started"),
    }
    assert_eq!(core.api().phase(), CorePhase::Stopped);

    for dir in [&first, &broken] {
        fs::write(
            dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        setup.boot(dir).shutdown().unwrap();
    }
}

fn correlation_id() -> cortex_domain::ids::CorrelationId {
    struct FixedId;
    impl cortex_domain::ports::IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-workspaces".to_owned()
        }
    }
    cortex_domain::ids::CorrelationId::generate(&FixedId)
}
