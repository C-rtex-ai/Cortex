//! The Orchestrator role (ADR 0035) and the pause of an Agent through the real
//! composition root: an Orchestrator talks to the real MCP server with its own
//! Session credential, the Core refuses everything it must not do, the role and
//! the Agents it made survive a restart, and a paused Agent is held, then
//! stopped cleanly by the shutdown.

mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cortex_application::{Agent, AgentRole, CreateAgentRequest, InteractionMode, Project};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::approval::{PermissionAnswer, ToolRequest};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::{Value, json};

const WORKER_RUNTIME: &str = "turn-runtime";
const CONDUCTOR_RUNTIME: &str = "conductor-runtime";
const PATIENCE: Duration = Duration::from_secs(20);

/// A Core with the MCP server on an ephemeral port, one project, a runtime for
/// Workers and a runtime that can host an Orchestrator.
struct Harness {
    root: tempfile::TempDir,
    data_dir: PathBuf,
    core: RunningCore,
    workers: Arc<FakeRuntime>,
    conductors: Arc<FakeRuntime>,
    port: u16,
    project: Project,
}

impl Harness {
    fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("Cortex Data");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("config.json"),
            json!({"schema_version": 1, "mcp": {"port": 0}}).to_string(),
        )
        .unwrap();
        let project_dir = root.path().join("My Project");
        fs::create_dir_all(&project_dir).unwrap();
        common::seed_verified_project(&data_dir, &project_dir);
        Self::boot(root, data_dir)
    }

    fn boot(root: tempfile::TempDir, data_dir: PathBuf) -> Self {
        let workers = Arc::new(FakeRuntime::with_turns(WORKER_RUNTIME));
        let conductors = Arc::new(FakeRuntime::orchestrating(CONDUCTOR_RUNTIME));
        let runtimes: Vec<Arc<dyn AgentRuntime>> =
            vec![Arc::clone(&workers) as _, Arc::clone(&conductors) as _];
        let core = start_with(
            BootOptions {
                data_dir: Some(data_dir.clone()),
            },
            move |_| runtimes,
        )
        .unwrap();
        let port = core
            .mcp_endpoint()
            .expect("the MCP server is up")
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix("/mcp"))
            .and_then(|port| port.parse().ok())
            .expect("a loopback endpoint");
        let project = core.api().list_projects().unwrap().remove(0);
        Self {
            root,
            data_dir,
            core,
            workers,
            conductors,
            port,
            project,
        }
    }

    /// Shuts the Core down and boots another one over the same data.
    fn restart(self) -> Self {
        self.core.shutdown().unwrap();
        let Self { root, data_dir, .. } = self;
        Self::boot(root, data_dir)
    }

    fn project_id(&self) -> &str {
        self.project.project_id().as_str()
    }

    fn request(&self, name: &str, runtime: &str, role: AgentRole) -> CreateAgentRequest {
        CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: self.project.project_id().clone(),
            runtime_id: runtime.to_owned(),
            config: Default::default(),
            interaction: InteractionMode::Structured,
            role,
        }
    }

    /// An Orchestrator the user created in the window, started, with the MCP
    /// credential of its Session.
    fn orchestrator(&self) -> (Agent, String) {
        let agent = self
            .core
            .api()
            .create_agent(self.request("Conductor", CONDUCTOR_RUNTIME, AgentRole::Orchestrator))
            .unwrap();
        self.run(agent)
    }

    fn run(&self, agent: Agent) -> (Agent, String) {
        let runtime = if agent.runtime_id().as_str() == CONDUCTOR_RUNTIME {
            &self.conductors
        } else {
            &self.workers
        };
        let agent = self.core.api().start_agent(agent.agent_id()).unwrap();
        let token = runtime
            .environments()
            .last()
            .unwrap()
            .iter()
            .find(|(name, _)| name == "CORTEX_MCP_TOKEN")
            .map(|(_, value)| value.clone())
            .expect("the session has an MCP credential");
        (agent, token)
    }

    /// Calls a tool as `token`: `(is_error, structuredContent)`.
    fn call_as(&self, token: &str, tool: &str, arguments: Value) -> (bool, Value) {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        })
        .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
             Authorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").expect("a complete response");
        assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
        let response: Value = serde_json::from_str(body).unwrap();
        let result = &response["result"];
        (
            result["isError"].as_bool().unwrap(),
            result["structuredContent"].clone(),
        )
    }

    fn ok_as(&self, token: &str, tool: &str, arguments: Value) -> Value {
        let (is_error, structured) = self.call_as(token, tool, arguments);
        assert!(!is_error, "{tool} failed: {structured}");
        structured
    }

    fn fails_as(&self, token: &str, tool: &str, arguments: Value) -> Value {
        let (is_error, structured) = self.call_as(token, tool, arguments);
        assert!(is_error, "{tool} succeeded: {structured}");
        structured["error"].clone()
    }

    /// The orchestrator plans before any worker exists (ADR 0055): one task
    /// of its project, which then waits for a worker.
    fn plan_as(&self, token: &str) -> Value {
        let early = self.fails_as(
            token,
            "create_agent",
            json!({
                "display_name": "Too early",
                "project_id": self.project_id(),
                "runtime_id": WORKER_RUNTIME,
            }),
        );
        assert_eq!(early["code"], "orchestrator.plan_first");
        self.ok_as(
            token,
            "create_objective",
            json!({
                "project_id": self.project_id(),
                "title": "Login",
                "tasks": [{"key": "page", "title": "Add the page",
                           "description": "A login form.", "paths": ["src/login.rs"]}],
            }),
        )
    }

    /// Whether a call with `token` is refused as unauthenticated (HTTP 401).
    fn fails_as_unauthenticated(&self, token: &str) -> bool {
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "list_agents", "arguments": {}},
        })
        .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
             Authorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        raw.starts_with("HTTP/1.1 401")
    }
}

/// The workflow of the task: the user asks the orchestrator, which creates and
/// configures a worker, starts it, hands it the work and hears back.
#[test]
fn an_orchestrator_creates_configures_and_starts_a_worker_and_exchanges_messages_with_it() {
    let harness = Harness::start();
    let (conductor, conductor_token) = harness.orchestrator();
    assert_eq!(conductor.role(), AgentRole::Orchestrator);
    assert_eq!(
        harness.conductors.roles(),
        [AgentRole::Orchestrator],
        "the runtime was told what it hosts"
    );

    // It sees its place in the system, and what it can create.
    let status = harness.ok_as(
        &conductor_token,
        "get_agent_status",
        json!({"agent_id": conductor.agent_id().as_str()}),
    );
    assert_eq!(status["agent"]["role"], "orchestrator");
    assert_eq!(status["agent"]["state"], "READY");
    let runtimes = harness.ok_as(&conductor_token, "list_runtimes", json!({}));
    assert!(
        runtimes["runtimes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|runtime| runtime["runtime_id"] == WORKER_RUNTIME)
    );

    // Plan first, then create, configure and start a worker.
    harness.plan_as(&conductor_token);
    let created = harness.ok_as(
        &conductor_token,
        "create_agent",
        json!({
            "display_name": "Backend dev",
            "project_id": harness.project_id(),
            "runtime_id": WORKER_RUNTIME,
        }),
    );
    let worker_id = created["agent"]["agent_id"].as_str().unwrap().to_owned();
    assert_eq!(created["agent"]["role"], "worker");
    assert_eq!(created["agent"]["state"], "CREATED");
    let renamed = harness.ok_as(
        &conductor_token,
        "update_agent",
        json!({"agent_id": worker_id, "display_name": "Backend developer"}),
    );
    assert_eq!(renamed["agent"]["display_name"], "Backend developer");
    let started = harness.ok_as(
        &conductor_token,
        "start_agent",
        json!({"agent_id": worker_id}),
    );
    assert_eq!(started["agent"]["state"], "READY");
    let worker_token = harness
        .workers
        .environments()
        .last()
        .unwrap()
        .iter()
        .find(|(name, _)| name == "CORTEX_MCP_TOKEN")
        .map(|(_, value)| value.clone())
        .unwrap();

    // It hands the work over through the Message Bus, as every agent does.
    let handed = harness.ok_as(
        &conductor_token,
        "post_message",
        json!({
            "project_id": harness.project_id(),
            "to_agent_id": worker_id,
            "body": "Please add the login endpoint",
        }),
    );
    assert_eq!(
        handed["message"]["from"]["agent_id"],
        conductor.agent_id().as_str()
    );
    let inbox = harness.ok_as(&worker_token, "read_messages", json!({}));
    assert_eq!(
        inbox["messages"][0]["body"],
        "Please add the login endpoint"
    );

    // The worker reports back; the orchestrator receives, reads and acks it.
    harness.ok_as(
        &worker_token,
        "post_message",
        json!({
            "project_id": harness.project_id(),
            "to_agent_id": conductor.agent_id().as_str(),
            "body": "login endpoint done, tests pass",
        }),
    );
    let received = harness.ok_as(&conductor_token, "read_messages", json!({}));
    let report = &received["messages"][0];
    assert_eq!(report["body"], "login endpoint done, tests pass");
    assert_eq!(report["from"]["agent_id"], worker_id.as_str());
    let acked = harness.ok_as(
        &conductor_token,
        "ack_message",
        json!({"message_id": report["message_id"]}),
    );
    assert_eq!(acked["message"]["state"], "ACKED");
}

/// The restrictions hold whatever the model is told: the Core refuses every
/// tool request that would change or run something (reading the project and
/// the web is its research, WIT-58) and every Cortex tool that is not
/// coordination.
#[test]
fn an_orchestrator_cannot_run_code_stop_feed_or_escalate_even_when_explicitly_asked() {
    let harness = Harness::start();
    let (conductor, token) = harness.orchestrator();
    let worker = harness
        .core
        .api()
        .create_agent(harness.request("Worker", WORKER_RUNTIME, AgentRole::Worker))
        .unwrap();
    let (worker, worker_token) = harness.run(worker);
    let worker_id = worker.agent_id().as_str();

    // 1. The tool-permission level: the coding tools the model asks for.
    let session = harness.conductors.sessions()[0].clone();
    for (index, (tool, input)) in [
        ("Bash", json!({"command": "cargo build"})),
        ("Edit", json!({"file_path": "src/main.rs"})),
        ("Write", json!({"file_path": "src/new.rs"})),
        ("Read", json!({"file_path": "src/main.rs"})),
        ("WebFetch", json!({"url": "https://example.com"})),
    ]
    .into_iter()
    .enumerate()
    {
        session.ask_permission(ToolRequest {
            request_id: format!("coding-{index}"),
            tool: tool.to_owned(),
            input,
            blocked_path: None,
            description: None,
        });
    }
    session.ask_permission(ToolRequest {
        request_id: "cortex".to_owned(),
        tool: "mcp__cortex__create_agent".to_owned(),
        input: json!({}),
        blocked_path: None,
        description: None,
    });
    let answers = session.wait_permission_answers(6, PATIENCE);
    assert_eq!(answers.len(), 6);
    for (request_id, answer) in &answers {
        // coding-3 reads src/main.rs, coding-4 fetches a page: research.
        if ["cortex", "coding-3", "coding-4"].contains(&request_id.as_str()) {
            assert_eq!(*answer, PermissionAnswer::Allow, "{request_id}");
        } else {
            assert!(
                matches!(answer, PermissionAnswer::Deny { .. }),
                "{request_id} must be denied: {answer:?}"
            );
        }
    }
    assert!(
        harness
            .core
            .api()
            .list_approvals()
            .unwrap()
            .iter()
            .all(|approval| approval.state.as_str() != "pending"),
        "nothing about the orchestrator waits for the user"
    );

    // 2. The Cortex tools it may not use.
    for (tool, arguments) in [
        (
            "send_message",
            json!({"agent_id": worker_id, "message": "Write the code yourself"}),
        ),
        ("stop_agent", json!({"agent_id": worker_id})),
        ("interrupt_agent", json!({"agent_id": worker_id})),
        // Planning is its own work (ADR 0055); a planner turn is the user's.
        (
            "propose_objective",
            json!({"project_id": harness.project_id(), "goal": "x"}),
        ),
        ("propose_replan", json!({"objective_id": "objective-1"})),
    ] {
        let error = harness.fails_as(&token, tool, arguments);
        assert_eq!(error["kind"], "authorization_error", "{tool}");
        assert_eq!(error["code"], "permission.denied", "{tool}");
    }
    assert_eq!(
        harness
            .core
            .api()
            .get_agent(worker.agent_id())
            .unwrap()
            .state(),
        AgentState::Ready,
        "the worker was never touched"
    );

    // 3. No escalation: not another orchestrator, not a role change, not
    // another project.
    let spread = harness.fails_as(
        &token,
        "create_agent",
        json!({
            "display_name": "Second conductor",
            "project_id": harness.project_id(),
            "runtime_id": CONDUCTOR_RUNTIME,
            "role": "orchestrator",
        }),
    );
    assert_eq!(spread["code"], "permission.denied");
    let other_dir = harness.root.path().join("Other Project");
    fs::create_dir_all(&other_dir).unwrap();
    let other = harness
        .core
        .api()
        .create_project("Other", &other_dir)
        .unwrap();
    let abroad = harness.fails_as(
        &token,
        "create_agent",
        json!({
            "display_name": "Abroad",
            "project_id": other.project_id().as_str(),
            "runtime_id": WORKER_RUNTIME,
        }),
    );
    assert_eq!(abroad["kind"], "not_found");
    let foreign = harness
        .core
        .api()
        .create_agent(CreateAgentRequest {
            project_id: other.project_id().clone(),
            ..harness.request("Foreign", WORKER_RUNTIME, AgentRole::Worker)
        })
        .unwrap();
    let hijack = harness.fails_as(
        &token,
        "update_agent",
        json!({"agent_id": foreign.agent_id().as_str(), "display_name": "Hijacked"}),
    );
    assert_eq!(hijack["kind"], "not_found");
    assert_eq!(
        harness
            .core
            .api()
            .get_agent(foreign.agent_id())
            .unwrap()
            .display_name()
            .as_str(),
        "Foreign"
    );

    // 4. A plain worker still cannot do what an orchestrator can.
    for (tool, arguments) in [
        (
            "create_agent",
            json!({
                "display_name": "Sneaky",
                "project_id": harness.project_id(),
                "runtime_id": WORKER_RUNTIME,
            }),
        ),
        (
            "update_agent",
            json!({"agent_id": worker_id, "display_name": "Renamed"}),
        ),
        ("start_agent", json!({"agent_id": worker_id})),
    ] {
        let error = harness.fails_as(&worker_token, tool, arguments);
        assert_eq!(error["code"], "permission.denied", "{tool}");
    }
    assert_eq!(conductor.role(), AgentRole::Orchestrator);
}

/// The role is persisted with the Agent: it, and the Agents the orchestrator
/// made, are there after a restart, and the orchestrator runs as one again.
#[test]
fn the_role_and_the_agents_an_orchestrator_made_survive_a_restart() {
    let harness = Harness::start();
    let (conductor, token) = harness.orchestrator();
    harness.plan_as(&token);
    let created = harness.ok_as(
        &token,
        "create_agent",
        json!({
            "display_name": "Builder",
            "project_id": harness.project_id(),
            "runtime_id": WORKER_RUNTIME,
            "config": {"model": "fast"},
        }),
    );
    let worker_id = created["agent"]["agent_id"].as_str().unwrap().to_owned();
    harness.ok_as(&token, "start_agent", json!({"agent_id": worker_id}));
    let stored = fs::read_to_string(harness.data_dir.join("agents.json")).unwrap();
    assert!(
        stored.contains("\"role\": \"orchestrator\"")
            || stored.contains("\"role\":\"orchestrator\"")
    );

    let harness = harness.restart();

    let after = harness.core.api().list_agents().unwrap();
    assert_eq!(after.len(), 2);
    let conductor_after = after
        .iter()
        .find(|agent| agent.agent_id() == conductor.agent_id())
        .unwrap();
    assert_eq!(conductor_after.role(), AgentRole::Orchestrator);
    // The shutdown stopped both cleanly; neither is running.
    assert_eq!(conductor_after.state(), AgentState::Stopped);
    let worker_after = after
        .iter()
        .find(|agent| agent.agent_id().as_str() == worker_id)
        .unwrap();
    assert_eq!(worker_after.role(), AgentRole::Worker);
    assert_eq!(worker_after.display_name().as_str(), "Builder");
    assert_eq!(worker_after.config().get("model"), Some("fast"));

    // It starts again as an orchestrator, with a fresh credential, and carries on.
    let (restarted, new_token) = harness.run(conductor_after.clone());
    assert_eq!(restarted.state(), AgentState::Ready);
    assert_eq!(harness.conductors.roles(), [AgentRole::Orchestrator]);
    let listed = harness.ok_as(&new_token, "list_agents", json!({}));
    assert_eq!(listed["agents"].as_array().unwrap().len(), 2);
    assert_ne!(new_token, token, "the old session's credential is gone");
    let stale = harness.fails_as_unauthenticated(&token);
    assert!(stale, "the credential of the first run no longer works");
}

/// An Orchestrator is never run as a Worker: on a Core without the MCP
/// server it does not start at all.
#[test]
fn an_orchestrator_does_not_start_on_a_core_without_the_mcp_server() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("config.json"),
        json!({"schema_version": 1, "mcp": {"enabled": false}}).to_string(),
    )
    .unwrap();
    let project_dir = root.path().join("My Project");
    fs::create_dir_all(&project_dir).unwrap();
    common::seed_verified_project(&data_dir, &project_dir);
    let conductors = Arc::new(FakeRuntime::orchestrating(CONDUCTOR_RUNTIME));
    let runtimes: Vec<Arc<dyn AgentRuntime>> = vec![Arc::clone(&conductors) as _];
    let core = start_with(
        BootOptions {
            data_dir: Some(data_dir),
        },
        move |_| runtimes,
    )
    .unwrap();
    let project = core.api().list_projects().unwrap().remove(0);
    let agent = core
        .api()
        .create_agent(CreateAgentRequest {
            display_name: "Conductor".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: CONDUCTOR_RUNTIME.to_owned(),
            config: Default::default(),
            interaction: InteractionMode::Structured,
            role: AgentRole::Orchestrator,
        })
        .unwrap();

    let refused = core.api().start_agent(agent.agent_id()).unwrap_err();

    assert_eq!(refused.code(), "mcp.disabled");
    assert!(conductors.roles().is_empty(), "no process was asked for");
    assert_eq!(
        core.api().get_agent(agent.agent_id()).unwrap().state(),
        AgentState::Created
    );
    core.shutdown().unwrap();
}

/// A paused Agent keeps its session and takes nothing; the shutdown still ends
/// it cleanly from `PAUSED`: nothing is left running and no hold outlives the
/// process.
#[test]
fn a_paused_agent_is_held_and_the_shutdown_ends_it_cleanly() {
    let harness = Harness::start();
    let worker = harness
        .core
        .api()
        .create_agent(harness.request("Worker", WORKER_RUNTIME, AgentRole::Worker))
        .unwrap();
    let (worker, _) = harness.run(worker);
    let id = worker.agent_id();

    let paused = harness.core.api().pause_agent(id).unwrap();

    assert_eq!(paused.state(), AgentState::Paused);
    assert_eq!(harness.workers.running(), 1, "the process is still alive");
    let refused = harness.core.api().send_to_agent(id, "hello").unwrap_err();
    assert_eq!(refused.code(), "agent.state_conflict");
    assert!(
        fs::read_to_string(harness.data_dir.join("agents.json"))
            .unwrap()
            .contains("\"PAUSED\""),
        "the state is written"
    );
    let resumed = harness.core.api().resume_agent(id).unwrap();
    assert_eq!(resumed.state(), AgentState::Ready);
    harness.core.api().send_to_agent(id, "hello").unwrap();

    // Once the reply ended it can be held again, and then the Core shuts down.
    let deadline = Instant::now() + PATIENCE;
    loop {
        match harness.core.api().pause_agent(id) {
            Ok(held) => {
                assert_eq!(held.state(), AgentState::Paused);
                break;
            }
            Err(error) => {
                assert!(Instant::now() < deadline, "never held: {error:?}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }
    let harness = harness.restart();

    let after = harness.core.api().get_agent(id).unwrap();
    assert_eq!(
        after.state(),
        AgentState::Stopped,
        "ended cleanly, not left paused"
    );
    assert_eq!(harness.workers.running(), 0);
    // A Core that starts it again has an ordinary, usable Agent.
    let (again, _) = harness.run(after);
    assert_eq!(again.state(), AgentState::Ready);
    harness
        .core
        .api()
        .send_to_agent(again.agent_id(), "back")
        .unwrap();
}
