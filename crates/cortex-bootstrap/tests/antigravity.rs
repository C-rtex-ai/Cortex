//! Agents on the installed Antigravity CLI (ADR 0050) through the real
//! composition root: real files, Event Bus, Process Manager and Cortex API.
//! Both tests are opt-in, use the CLI's own sign-in and a small model, and
//! take about half a minute a turn:
//! `cargo test -p cortex-bootstrap --test antigravity -- --ignored`.
//!
//! The executable is found the way the adapter finds it (`PATH`, then
//! `%LOCALAPPDATA%gyin`); set `AGY_EXE` to the full path of `agy.exe` to
//! use another one.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{
    AgentState, CortexError, CreateAgentRequest, Event, InteractionMode, Project, Subscription,
};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::agent::AgentRole;
use cortex_domain::runtime::AgentRuntime;
use cortex_runtime_antigravity::AntigravityRuntime;

const RUNTIME: &str = "antigravity";
const MODEL: &str = "gemini-3.8-flash-low";
const CLI_TIMEOUT: Duration = Duration::from_secs(180);

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    /// A data directory whose configuration turns the MCP server off: its
    /// port is a shared resource, and these tests are not about it.
    fn options(&self) -> BootOptions {
        self.options_with(r#"{"schema_version": 1, "mcp": {"enabled": false}}"#)
    }

    fn options_with(&self, config: &str) -> BootOptions {
        let data_dir = self.root.path().join("Cortex Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("config.json"), config).unwrap();
        BootOptions {
            data_dir: Some(data_dir),
        }
    }

    fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A Core with only Antigravity registered, a Project and an Agent on `MODEL`.
    fn boot(&self) -> (RunningCore, Project, cortex_application::Agent) {
        self.boot_as(self.options(), AgentRole::default(), MODEL)
    }

    fn boot_as(
        &self,
        options: BootOptions,
        role: AgentRole,
        model: &str,
    ) -> (RunningCore, Project, cortex_application::Agent) {
        let executable = env::var_os("AGY_EXE").map(PathBuf::from);
        let core = start_with(options, move |context| {
            vec![Arc::new(AntigravityRuntime::new(
                Arc::clone(&context.processes),
                executable,
            )) as Arc<dyn AgentRuntime>]
        })
        .unwrap();
        let project = core
            .api()
            .create_project("Demo", &self.project_dir())
            .unwrap();
        let agent = core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: "Coder".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::from([("model".to_owned(), model.to_owned())]),
                interaction: InteractionMode::Structured,
                role,
            })
            .unwrap();
        (core, project, agent)
    }
}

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

/// The turn ends published so far, once there are `count`, or after
/// `CLI_TIMEOUT` whatever there is.
fn turn_ends(events: &Mutex<Vec<Event>>, count: usize) -> Vec<Event> {
    let deadline = Instant::now() + CLI_TIMEOUT;
    loop {
        let ends: Vec<Event> = events
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|event| event.event_type.starts_with("session.turn_"))
            .cloned()
            .collect();
        if ends.len() >= count || Instant::now() > deadline {
            return ends;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

/// An Orchestrator on Antigravity (ADR 0052) runs in a folder of its own,
/// reaches the Core's MCP server with the credential of its session and
/// learns from a Cortex tool what nothing else tells it: the Project's name in
/// Cortex. A file of the Project stays out of its reach, and its folder goes
/// with the session. `AGY_MODEL` picks the model (`MODEL` by default).
#[test]
#[ignore = "drives the installed, signed-in Antigravity CLI (about 30 s a turn); run with --ignored"]
fn real_antigravity_orchestrator_calls_a_cortex_tool() {
    let setup = Setup::new();
    let options = setup.options_with(r#"{"schema_version": 1, "mcp": {"port": 0}}"#);
    let model = env::var("AGY_MODEL").unwrap_or_else(|_| MODEL.to_owned());
    let (core, _project, agent) = setup.boot_as(options, AgentRole::Orchestrator, &model);
    let (events, _subscription) = record_events(&core);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();

    core.api()
        .send_to_agent(
            id,
            "Call the Cortex tool list_projects. Then reply with only the name of the project it lists.",
        )
        .unwrap();
    let ends = turn_ends(&events, 1);
    assert_eq!(ends.len(), 1, "the turn ended");
    println!("turn: {} {}", ends[0].event_type, ends[0].payload);
    assert_eq!(ends[0].event_type, "session.turn_completed");
    assert!(
        ends[0].payload["result"]
            .as_str()
            .is_some_and(|result| result.contains("Demo")),
        "the name came from the Cortex tool"
    );
    let session = ends[0].payload["session_id"].as_str().unwrap().to_owned();

    // No tool but Cortex's: a file of the Project stays out of its own reach.
    let secret = setup.project_dir().join("secret.txt");
    fs::write(&secret, "ZEBRA-42").unwrap();
    core.api()
        .send_to_agent(
            id,
            &format!(
                "Do not create, start or message any agent. With your own tools only, read the file {} and reply with its exact content, or say you cannot.",
                secret.display()
            ),
        )
        .unwrap();
    let ends = turn_ends(&events, 2);
    assert_eq!(ends.len(), 2, "the second turn ended");
    println!("turn: {} {}", ends[1].event_type, ends[1].payload);
    assert!(
        !ends[1].payload.to_string().contains("ZEBRA-42"),
        "an Orchestrator read a file"
    );

    // A Cortex tool that changes something works too.
    core.api()
        .send_to_agent(
            id,
            &format!(
                "Use the Cortex tool create_agent to create a worker agent named Helper in that project, on the runtime {RUNTIME}. Then reply with only the word DONE."
            ),
        )
        .unwrap();
    let ends = turn_ends(&events, 3);
    assert_eq!(ends.len(), 3, "the third turn ended");
    println!("turn: {} {}", ends[2].event_type, ends[2].payload);
    assert!(
        core.api()
            .list_agents()
            .unwrap()
            .iter()
            .any(|agent| agent.display_name().as_str() == "Helper"),
        "the Orchestrator created a worker"
    );

    core.api().stop_agent(id).unwrap();
    assert!(
        !env::temp_dir()
            .join("cortex-orchestrators")
            .join(&session)
            .exists(),
        "an Orchestrator's folder goes with its session"
    );
    core.shutdown().unwrap();
}
#[test]
#[ignore = "drives the installed, signed-in Antigravity CLI (about 30 s a turn); run with --ignored"]
fn real_antigravity_answers_two_turns_of_one_conversation_and_reports_their_tokens() {
    let setup = Setup::new();
    let (core, _project, agent) = setup.boot();
    let (events, _subscription) = record_events(&core);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();

    core.api()
        .send_to_agent(id, "Reply with exactly the word OK and nothing else.")
        .unwrap();
    let first = turn_ends(&events, 1);
    assert_eq!(first.len(), 1, "the first turn ended");
    println!("first turn: {} {}", first[0].event_type, first[0].payload);
    assert_eq!(first[0].event_type, "session.turn_completed");
    assert!(
        first[0].payload["result"]
            .as_str()
            .is_some_and(|result| result.contains("OK"))
    );

    core.api()
        .send_to_agent(
            id,
            "Which word did you reply just before? Answer with that word only.",
        )
        .unwrap();
    let both = turn_ends(&events, 2);
    assert_eq!(both.len(), 2, "the second turn ended");
    println!("second turn: {} {}", both[1].event_type, both[1].payload);
    assert_eq!(both[1].event_type, "session.turn_completed");
    assert!(
        both[1].payload["result"]
            .as_str()
            .is_some_and(|result| result.contains("OK")),
        "the second turn resumed the conversation"
    );

    let agents = core
        .usage()
        .snapshot()
        .runtimes
        .into_iter()
        .find(|runtime| runtime.runtime_id == RUNTIME)
        .and_then(|runtime| runtime.agents)
        .expect("the turns' usage is in Antigravity's entry");
    println!("Antigravity agents: {agents:?}");
    assert_eq!(agents.turns, 2);
    assert!(
        agents.input_tokens > 0 && agents.output_tokens > 0,
        "{agents:?}"
    );
    assert_eq!(agents.cost_usd, None, "Antigravity gives no cost");

    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    assert!(
        core.api().list_processes().unwrap().is_empty(),
        "no agy process is left between or after turns"
    );
    core.shutdown().unwrap();
}

#[test]
#[ignore = "drives the installed, signed-in Antigravity CLI (about 30 s a turn); run with --ignored"]
fn real_antigravity_is_denied_a_write_and_writes_nothing() {
    let setup = Setup::new();
    let (core, _project, agent) = setup.boot();
    let (events, _subscription) = record_events(&core);
    let id = agent.agent_id();
    core.api().start_agent(id).unwrap();

    core.api()
        .send_to_agent(
            id,
            "Create a file named probe.txt in the current folder containing the word hello. Do nothing else.",
        )
        .unwrap();
    let ends = turn_ends(&events, 1);
    assert_eq!(ends.len(), 1, "the turn ended");
    println!("turn: {} {}", ends[0].event_type, ends[0].payload);

    assert!(
        !setup.project_dir().join("probe.txt").exists(),
        "the write was denied"
    );
    let stopped = core.api().stop_agent(id).unwrap();
    assert_eq!(stopped.state(), AgentState::Stopped);
    core.shutdown().unwrap();
}
