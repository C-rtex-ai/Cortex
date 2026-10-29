//! The task tools of the MCP server through the real composition root (TODO
//! S8, 8.10): the Core is started by `start_with` with the fake runtime that
//! reports the end of each turn, and spoken to over real HTTP on the loopback
//! interface. The tools and the UI are two views of the same Core, so what
//! `list_tasks` says must be what `CortexApi::list_objectives` says.

mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{Agent, CreateAgentRequest, InteractionMode, Project};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::{Value, json};

const RUNTIME: &str = "turn-runtime";
/// What the fake reference runtime answers to a planning turn.
const PLAN: &str = r#"{"title": "Login", "tasks": [
    {"key": "page", "title": "Add the page", "description": "A login form."},
    {"key": "tests", "title": "Test the page", "type": "test", "depends_on": ["page"]}]}"#;
const PATIENCE: Duration = Duration::from_secs(20);

/// A Core with the MCP server on an ephemeral port and one project.
struct Harness {
    _root: tempfile::TempDir,
    data_dir: PathBuf,
    core: RunningCore,
    runtime: Arc<FakeRuntime>,
    /// The reference runtime the planner runs on (ADR 0021).
    planner: Arc<FakeRuntime>,
    port: u16,
    token: String,
    project: Project,
}

impl Harness {
    fn start() -> Self {
        Self::start_with_verification(json!({ "command": ["hostname"] }))
    }

    /// The same, with the project's verification entry `verification`.
    fn start_with_verification(verification: Value) -> Self {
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
        common::seed_project(&data_dir, &project_dir, verification);

        let runtime = Arc::new(FakeRuntime::with_turns(RUNTIME));
        let planner = Arc::new(FakeRuntime::with_turns("claude-code"));
        planner.set_turns(FakeTurns::Answer(PLAN.to_owned()));
        let runtimes: Vec<Arc<dyn AgentRuntime>> =
            vec![Arc::clone(&runtime) as _, Arc::clone(&planner) as _];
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
        let record: Value =
            serde_json::from_str(&fs::read_to_string(data_dir.join("mcp.json")).unwrap()).unwrap();
        let token = record["user_token"].as_str().unwrap().to_owned();
        let project = core.api().list_projects().unwrap().remove(0);
        Self {
            _root: root,
            data_dir,
            core,
            runtime,
            planner,
            port,
            token,
            project,
        }
    }

    fn project_id(&self) -> &str {
        self.project.project_id().as_str()
    }

    /// A structured agent of the turn runtime, created and started through
    /// the API (as the UI does).
    fn ready_agent(&self, name: &str) -> Agent {
        let agent = self
            .core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: self.project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: Default::default(),
                interaction: InteractionMode::Structured,
            })
            .unwrap();
        self.core.api().start_agent(agent.agent_id()).unwrap()
    }

    /// One JSON-RPC call over HTTP as `token`; returns the `result`.
    fn rpc_as(&self, token: &str, method: &str, params: Value) -> Value {
        let body =
            json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\n\
             Authorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            self.port,
            body.len()
        );
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        stream.set_write_timeout(Some(PATIENCE)).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").expect("a complete response");
        assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
        let response: Value = serde_json::from_str(body).unwrap();
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    /// Calls a tool as `token`: `(is_error, structuredContent)`. The text of
    /// the result must repeat the structured content.
    fn call_as(&self, token: &str, tool: &str, arguments: Value) -> (bool, Value) {
        let result = self.rpc_as(
            token,
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
        );
        let structured = result["structuredContent"].clone();
        let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap())
            .expect("the text is JSON");
        assert_eq!(text, structured);
        (result["isError"].as_bool().unwrap(), structured)
    }

    /// Calls a tool as the user and requires it to succeed.
    fn ok(&self, tool: &str, arguments: Value) -> Value {
        let (is_error, structured) = self.call_as(&self.token, tool, arguments);
        assert!(!is_error, "{tool} failed: {structured}");
        structured
    }

    /// Calls a tool as the user and requires it to fail; returns the error.
    fn fails(&self, tool: &str, arguments: Value) -> Value {
        let (is_error, structured) = self.call_as(&self.token, tool, arguments);
        assert!(is_error, "{tool} succeeded: {structured}");
        structured["error"].clone()
    }

    fn task(&self, task_id: &str) -> Value {
        self.ok("get_task_status", json!({"task_id": task_id}))["task"].clone()
    }

    fn agent_state(&self, agent_id: &str) -> String {
        self.ok("get_agent_status", json!({"agent_id": agent_id}))["agent"]["state"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// Polls `get_task_status` until `done` holds for the task.
    fn wait_task(&self, task_id: &str, what: &str, done: impl Fn(&Value) -> bool) -> Value {
        eventually(what, || Some(self.task(task_id)).filter(&done))
    }

    fn wait_status(&self, task_id: &str, status: &str) -> Value {
        self.wait_task(task_id, status, |task| task["status"] == status)
    }

    fn wait_agent(&self, agent_id: &str, state: &str) {
        eventually(state, || {
            (self.agent_state(agent_id) == state).then_some(())
        });
    }

    /// The session credential the runtime put in the agent's environment.
    fn agent_token(&self, session: usize) -> String {
        self.runtime.environments()[session]
            .iter()
            .find(|(name, _)| name == "CORTEX_MCP_TOKEN")
            .map(|(_, value)| value.clone())
            .expect("the session has an MCP credential")
    }
}

fn eventually<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "never got to: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// `(objective_id, status, [(task_id, status, waiting code)])` of every
/// objective, as the Core API lists them.
type Summary = Vec<(String, String, Vec<(String, String, Option<String>)>)>;

fn summary_of_api(core: &RunningCore) -> Summary {
    core.api()
        .list_objectives()
        .unwrap()
        .iter()
        .map(|objective| {
            (
                objective.objective.objective_id().to_string(),
                objective.status.as_str().to_owned(),
                objective
                    .tasks
                    .iter()
                    .map(|view| {
                        (
                            view.task.task_id().to_string(),
                            view.task.status().as_str().to_owned(),
                            view.waiting.as_ref().map(|waiting| waiting.code.to_owned()),
                        )
                    })
                    .collect(),
            )
        })
        .collect()
}

fn summary_of_tool(listed: &Value) -> Summary {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    listed["objectives"]
        .as_array()
        .unwrap()
        .iter()
        .map(|objective| {
            (
                text(&objective["objective_id"]),
                text(&objective["status"]),
                objective["tasks"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|task| {
                        (
                            text(&task["task_id"]),
                            text(&task["status"]),
                            task["waiting"].get("code").map(text),
                        )
                    })
                    .collect(),
            )
        })
        .collect()
}

fn task(key: &str, depends_on: &[&str]) -> Value {
    json!({
        "key": key,
        "title": format!("Task {key}"),
        "description": format!("Do {key}."),
        "depends_on": depends_on,
    })
}

/// S10 (ADR 0026) over HTTP and on the real disk: the producer declares its
/// outputs, the Core seals the ones that exist when it is approved, and the
/// dependent is told what it got, with the digest it can check. A path that
/// leaves the project is refused when the objective is created.
#[test]
fn a_task_declares_outputs_and_its_dependent_receives_them_sealed_through_the_tools() {
    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";
    let harness = Harness::start();
    harness.ready_agent("Worker");
    let project = harness.project.root_path().to_path_buf();
    fs::create_dir_all(project.join("out")).unwrap();
    fs::write(project.join("out").join("report.txt"), "hello").unwrap();

    for bad in ["../outside.txt", "/etc/passwd", "C:\\Windows\\win.ini", ""] {
        let refused = harness.fails(
            "create_objective",
            json!({
                "project_id": harness.project_id(),
                "title": "Escape",
                "tasks": [{"key": "a", "title": "A", "outputs": [bad]}],
            }),
        );
        assert!(
            refused["message"]
                .as_str()
                .is_some_and(|message| message.contains("inside the project")),
            "{bad:?}: {refused}"
        );
    }
    assert_eq!(
        harness.ok("list_tasks", json!({})),
        json!({"objectives": []})
    );

    let created = harness.ok(
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Report",
            "tasks": [
                {"key": "a", "title": "Task a", "description": "Do a.",
                 "outputs": ["out/report.txt", "out/missing.txt", "out/report.txt"]},
                task("b", &["a"]),
            ],
        }),
    );
    let tasks = created["objective"]["tasks"].as_array().unwrap();
    assert_eq!(
        tasks[0]["outputs"],
        json!(["out/report.txt", "out/missing.txt"]),
        "declared once each, in order"
    );
    let (a, b) = (
        tasks[0]["task_id"].as_str().unwrap(),
        tasks[1]["task_id"].as_str().unwrap(),
    );

    let done_a = harness.wait_status(a, "COMPLETED");
    let done_b = harness.wait_status(b, "COMPLETED");

    let handoff = &done_a["attempts"][0]["handoff"];
    assert_eq!(handoff["version"], 1);
    assert_eq!(handoff["source"]["task_id"], a);
    assert_eq!(handoff["source"]["project_id"], harness.project_id());
    assert_eq!(
        handoff["source"]["execution_id"],
        done_a["result"]["execution_id"]
    );
    assert_eq!(handoff["outcome"]["status"], "completed");
    assert_eq!(handoff["outcome"]["evidence"]["kind"], "verification");
    assert_eq!(
        handoff["outcome"]["artifacts"],
        json!([{"path": "out/report.txt", "bytes": 5, "sha256": HELLO_SHA256}])
    );
    assert_eq!(
        handoff["outcome"]["refused"],
        json!([{"path": "out/missing.txt", "reason": "missing"}])
    );
    assert_eq!(done_b["attempts"][0]["handoff"]["source"]["task_id"], b);
    // The fake echoes the instruction B received as its result.
    let received = done_b["result"]["text"].as_str().unwrap();
    for expected in [
        format!(
            "execution {}",
            done_a["result"]["execution_id"].as_str().unwrap()
        ),
        format!("out/report.txt: 5 bytes, sha256 {HELLO_SHA256}, intact"),
        "out/missing.txt: not handed over (missing)".to_owned(),
    ] {
        assert!(received.contains(&expected), "{expected}: {received}");
    }
}

/// TODO 8.10: an objective of two tasks, B after A, created and followed
/// through the tools, and the same state shown by the API.
#[test]
fn an_objective_runs_to_completion_through_the_tools_and_the_ui_shows_the_same_state() {
    let harness = Harness::start();
    let agent = harness.ready_agent("Worker");
    let agent_id = agent.agent_id().as_str();

    let created = harness.ok(
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Ship it",
            "tasks": [task("a", &[]), task("b", &["a"])],
        }),
    );
    let objective = &created["objective"];
    assert_eq!(objective["project_id"], harness.project_id());
    assert_eq!(objective["title"], "Ship it");
    assert_eq!(objective["status"], "RUNNING");
    assert!(
        objective["created_at"]
            .as_str()
            .is_some_and(|at| at.contains('T'))
    );
    let tasks = objective["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 2);
    let (a, b) = (
        tasks[0]["task_id"].as_str().unwrap(),
        tasks[1]["task_id"].as_str().unwrap(),
    );
    assert_eq!(tasks[0]["title"], "Task a");
    assert_eq!(tasks[0]["description"], "Do a.");
    assert_eq!(tasks[0]["type"], "implementation");
    assert_eq!(tasks[0]["priority"], "normal");
    assert_eq!(tasks[0]["max_retries"], 1);
    assert_eq!(tasks[0]["assigned_agent_id"], Value::Null);
    assert_eq!(tasks[0]["dependencies"], json!([]));
    assert_eq!(tasks[1]["dependencies"], json!([a]));
    assert_eq!(tasks[1]["objective_id"], objective["objective_id"]);

    // Both end COMPLETED, each with one attempt and the result of its turn.
    let done_a = harness.wait_status(a, "COMPLETED");
    let done_b = harness.wait_status(b, "COMPLETED");
    for (done, key) in [(&done_a, "a"), (&done_b, "b")] {
        let attempts = done["attempts"].as_array().unwrap();
        assert_eq!(attempts.len(), 1, "{done}");
        let attempt = &attempts[0];
        assert_eq!(attempt["attempt_number"], 1);
        assert_eq!(attempt["agent_id"], agent_id);
        assert_eq!(attempt["runtime_id"], RUNTIME);
        assert!(
            attempt["session_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        assert!(
            attempt["execution_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
        assert!(attempt["process_refs"].is_array());
        assert!(attempt["started_at"].is_string() && attempt["finished_at"].is_string());
        assert_eq!(attempt["outcome"], "COMPLETED");
        assert_eq!(attempt["cause"], Value::Null);
        assert_eq!(attempt["failure_class"], Value::Null);
        let result = &done["result"];
        assert_eq!(result["execution_id"], attempt["execution_id"]);
        assert_eq!(result["truncated"], false);
        let text = result["text"].as_str().expect("the turn has a result");
        assert!(text.contains(&format!("Task {key}")), "{text}");
        assert_eq!(done["waiting"], Value::Null);
        assert_eq!(done["cause"], Value::Null);
        assert!(done["started_at"].is_string() && done["finished_at"].is_string());
    }
    // B was handed the result of A (the fake echoes every instruction).
    let inputs = harness.runtime.sessions()[0].inputs();
    assert_eq!(inputs.len(), 2);
    assert!(
        inputs[1].contains("Handoffs from the tasks it depends on"),
        "{}",
        inputs[1]
    );
    let first_line = done_a["result"]["text"]
        .as_str()
        .unwrap()
        .lines()
        .next()
        .unwrap();
    assert!(
        inputs[1].contains(&format!("summary: {first_line}")),
        "{}",
        inputs[1]
    );
    harness.wait_agent(agent_id, "READY");

    // The tool and the UI show the same state.
    let listed = harness.ok("list_tasks", json!({}));
    let seen_by_the_ui = summary_of_api(&harness.core);
    assert_eq!(summary_of_tool(&listed), seen_by_the_ui);
    assert_eq!(seen_by_the_ui.len(), 1);
    assert_eq!(seen_by_the_ui[0].1, "COMPLETED");
    let listed_tasks = listed["objectives"][0]["tasks"].as_array().unwrap();
    assert_eq!(
        listed_tasks[0], done_a,
        "get_task_status and list_tasks agree"
    );
    assert_eq!(listed_tasks[1], done_b);
    let viewed = harness
        .core
        .api()
        .get_task(&cortex_application::TaskId::from_string(b))
        .unwrap();
    assert_eq!(viewed.task.status().as_str(), done_b["status"]);
    assert_eq!(
        viewed.task.result().unwrap().text.as_deref(),
        done_b["result"]["text"].as_str()
    );

    // An objective made by the UI is listed by the tool too.
    let by_the_ui = harness
        .core
        .api()
        .create_objective(cortex_application::CreateObjectiveRequest {
            project_id: harness.project.project_id().clone(),
            title: "From the UI".to_owned(),
            tasks: vec![cortex_application::CreateTaskRequest {
                model: None,
                key: "x".to_owned(),
                title: "Task x".to_owned(),
                description: String::new(),
                task_type: Some("review".to_owned()),
                priority: Some("high".to_owned()),
                depends_on: Vec::new(),
                assigned_agent_id: Some(agent.agent_id().clone()),
                requirements: vec!["interrupt".to_owned()],
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: Some(0),
            }],
        })
        .unwrap();
    let x = by_the_ui.tasks[0].task.task_id().as_str().to_owned();
    let seen = harness.wait_status(&x, "COMPLETED");
    assert_eq!(seen["type"], "review");
    assert_eq!(seen["priority"], "high");
    assert_eq!(seen["max_retries"], 0);
    assert_eq!(seen["requirements"], json!(["interrupt"]));
    assert_eq!(seen["assigned_agent_id"], agent_id);
    let listed = harness.ok("list_tasks", json!({}));
    assert_eq!(listed["objectives"].as_array().unwrap().len(), 2);
    assert_eq!(summary_of_tool(&listed), summary_of_api(&harness.core));

    // The credential of an agent reads tasks and changes none.
    let session = harness.agent_token(0);
    let (is_error, read) = harness.call_as(&session, "list_tasks", json!({}));
    assert!(!is_error, "{read}");
    assert_eq!(summary_of_tool(&read), summary_of_api(&harness.core));
    let (is_error, read) = harness.call_as(&session, "get_task_status", json!({"task_id": a}));
    assert!(!is_error && read["task"]["task_id"] == a, "{read}");
    for (tool, arguments) in [
        (
            "create_objective",
            json!({"project_id": harness.project_id(), "title": "Spawn", "tasks": [task("z", &[])]}),
        ),
        ("cancel_task", json!({"task_id": b})),
    ] {
        let (is_error, denied) = harness.call_as(&session, tool, arguments);
        assert!(is_error, "{tool}");
        assert_eq!(denied["error"]["kind"], "authorization_error", "{tool}");
        assert_eq!(denied["error"]["code"], "permission.denied", "{tool}");
    }
    assert_eq!(harness.core.api().list_objectives().unwrap().len(), 2);

    // A task that completed cannot be cancelled.
    let conflict = harness.fails("cancel_task", json!({"task_id": a}));
    assert_eq!(conflict["kind"], "state_conflict");
    assert_eq!(conflict["code"], "task.state_conflict");
    assert!(
        conflict["correlation_id"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    assert_eq!(harness.task(a)["status"], "COMPLETED");
}

/// TODO 8.10: with no READY agent a task waits, says why, and `cancel_task`
/// cancels it and the tasks that depend on it.
#[test]
fn a_waiting_task_is_cancelled_with_its_dependents_and_cancelling_again_is_not_an_error() {
    let harness = Harness::start();
    let agent = harness.ready_agent("Worker");
    harness.core.api().stop_agent(agent.agent_id()).unwrap();

    let created = harness.ok(
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Waits",
            "tasks": [task("a", &[]), task("b", &["a"])],
        }),
    );
    let tasks = created["objective"]["tasks"].as_array().unwrap();
    let (a, b) = (
        tasks[0]["task_id"].as_str().unwrap(),
        tasks[1]["task_id"].as_str().unwrap(),
    );

    let waiting_a = harness.wait_task(a, "a waits for an agent", |task| {
        task["waiting"].is_object()
    });
    assert_eq!(waiting_a["status"], "READY");
    let code = waiting_a["waiting"]["code"].as_str().unwrap();
    assert!(code.starts_with("waiting."), "{code}");
    assert!(
        waiting_a["waiting"]["message"]
            .as_str()
            .is_some_and(|message| !message.is_empty())
    );
    assert_eq!(waiting_a["attempts"], json!([]));
    assert_eq!(waiting_a["result"], Value::Null);
    let waiting_b = harness.task(b);
    assert_eq!(waiting_b["status"], "CREATED");
    assert_eq!(waiting_b["waiting"]["code"], "waiting.dependencies");

    let cancelled = harness.ok("cancel_task", json!({"task_id": a}));
    assert_eq!(cancelled["task"]["task_id"], a);
    assert_eq!(cancelled["task"]["status"], "CANCELLED");
    assert_eq!(cancelled["task"]["cause"]["code"], "task.cancelled");
    assert_eq!(cancelled["task"]["waiting"], Value::Null);
    assert!(cancelled["task"]["finished_at"].is_string());
    let dependent = harness.task(b);
    assert_eq!(dependent["status"], "CANCELLED");
    assert_eq!(dependent["cause"]["code"], "task.dependency_cancelled");

    let again = harness.ok("cancel_task", json!({"task_id": a}));
    assert_eq!(again["task"]["status"], "CANCELLED");

    let listed = harness.ok("list_tasks", json!({}));
    assert_eq!(listed["objectives"][0]["status"], "CANCELLED");
    assert_eq!(summary_of_tool(&listed), summary_of_api(&harness.core));
    assert!(
        harness.runtime.sessions()[0].inputs().is_empty(),
        "nothing was sent to the agent"
    );
}

/// TODO 8.9/8.10: a task holds its agent BUSY, a BUSY agent refuses manual
/// input, and `cancel_task` ends the running attempt and releases the agent.
#[test]
fn cancelling_a_running_task_releases_its_busy_agent() {
    let harness = Harness::start();
    let agent = harness.ready_agent("Worker");
    let agent_id = agent.agent_id().as_str();
    harness.runtime.sessions()[0].set_turns(FakeTurns::Hold);

    let created = harness.ok(
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Long",
            "tasks": [{
                "key": "a", "title": "Task a", "assigned_agent_id": agent_id, "max_retries": 0
            }],
        }),
    );
    let a = created["objective"]["tasks"][0]["task_id"]
        .as_str()
        .unwrap();
    assert_eq!(
        created["objective"]["tasks"][0]["assigned_agent_id"],
        agent_id
    );

    let running = harness.wait_status(a, "RUNNING");
    assert_eq!(running["attempts"][0]["agent_id"], agent_id);
    assert_eq!(running["attempts"][0]["outcome"], Value::Null);
    assert_eq!(running["attempts"][0]["finished_at"], Value::Null);
    harness.wait_agent(agent_id, "BUSY");
    let busy = harness.ok("get_agent_status", json!({"agent_id": agent_id}));
    assert_eq!(
        busy["agent"]["current_execution_id"], running["attempts"][0]["execution_id"],
        "a BUSY agent names the attempt it hosts"
    );

    // A task is the agent's work: manual input and interrupt are refused.
    for (tool, arguments) in [
        (
            "send_message",
            json!({"agent_id": agent_id, "message": "hi"}),
        ),
        ("interrupt_agent", json!({"agent_id": agent_id})),
    ] {
        let refused = harness.fails(tool, arguments);
        assert_eq!(refused["kind"], "state_conflict", "{tool}");
        assert_eq!(refused["code"], "agent.state_conflict", "{tool}");
    }

    let cancelled = harness.ok("cancel_task", json!({"task_id": a}));
    assert_eq!(cancelled["task"]["status"], "CANCELLED");
    let attempt = &cancelled["task"]["attempts"][0];
    assert_eq!(attempt["outcome"], "CANCELLED");
    assert_eq!(attempt["cause"]["code"], "task.cancelled");
    assert!(attempt["finished_at"].is_string());
    assert_eq!(cancelled["task"]["result"], Value::Null);
    harness.wait_agent(agent_id, "READY");

    let listed = harness.ok("list_tasks", json!({}));
    assert_eq!(listed["objectives"][0]["status"], "CANCELLED");
    assert_eq!(summary_of_tool(&listed), summary_of_api(&harness.core));
}

/// The errors of the task tools are structured like those of the agent tools.
#[test]
fn the_task_tools_refuse_what_the_core_refuses_with_the_right_kind() {
    let harness = Harness::start();
    let project = harness.project_id();
    assert_eq!(
        harness.ok("list_tasks", json!({})),
        json!({"objectives": []})
    );

    let cases = [
        (
            "get_task_status",
            json!({"task_id": "nope"}),
            "not_found",
            "task.not_found",
        ),
        (
            "cancel_task",
            json!({"task_id": "nope"}),
            "not_found",
            "task.not_found",
        ),
        (
            "create_objective",
            json!({"project_id": "nope", "title": "t", "tasks": [task("a", &[])]}),
            "not_found",
            "project.not_found",
        ),
        (
            "create_objective",
            json!({"project_id": project, "title": "t", "tasks": []}),
            "invalid_argument",
            "validation.invalid_objective",
        ),
        (
            "create_objective",
            json!({"project_id": project, "title": "t", "tasks": [task("a", &["z"])]}),
            "invalid_argument",
            "task.unknown_dependency",
        ),
        (
            "create_objective",
            json!({"project_id": project, "title": "t", "tasks": [task("a", &["b"]), task("b", &["a"])]}),
            "invalid_argument",
            "task.dependency_cycle",
        ),
        (
            "create_objective",
            json!({
                "project_id": project, "title": "t",
                "tasks": [{"key": "a", "title": "A", "type": "poetry"}],
            }),
            "invalid_argument",
            "validation.invalid_objective",
        ),
        (
            "create_objective",
            json!({
                "project_id": project, "title": "t",
                "tasks": [{"key": "a", "title": "A", "assigned_agent_id": "ghost"}],
            }),
            "not_found",
            "agent.not_found",
        ),
    ];
    for (tool, arguments, kind, code) in cases {
        let error = harness.fails(tool, arguments.clone());
        assert_eq!(error["kind"], kind, "{tool} {arguments}: {error}");
        assert_eq!(error["code"], code, "{tool} {arguments}: {error}");
        assert!(
            error["correlation_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
    }

    // Arguments that do not fit the schema never reach the use case.
    for (tool, arguments, field) in [
        ("get_task_status", json!({}), "task_id"),
        ("cancel_task", json!({"task_id": 5}), "task_id"),
        (
            "create_objective",
            json!({"project_id": project, "title": "t"}),
            "tasks",
        ),
        (
            "create_objective",
            json!({"project_id": project, "title": "t", "tasks": [{"key": "a"}]}),
            "title",
        ),
        (
            "create_objective",
            json!({"project_id": project, "title": "t", "tasks": [{"key": "a", "title": "A", "max_retries": -1}]}),
            "max_retries",
        ),
        ("list_tasks", json!({"verbose": true}), "verbose"),
    ] {
        let error = harness.fails(tool, arguments);
        assert_eq!(error["kind"], "invalid_argument", "{tool}");
        assert!(
            error["message"].as_str().unwrap().contains(field),
            "{tool}: {error}"
        );
    }
    assert_eq!(
        harness.ok("list_tasks", json!({})),
        json!({"objectives": []})
    );
}

/// ADR 0020 §2.5 over HTTP: the person decides about `BLOCKED` tasks through
/// the tools exactly as in the window, an agent cannot, and a decision aimed
/// at an attempt the task has left is refused or, if already made, repeated
/// without being recorded twice.
#[test]
fn a_blocked_task_is_approved_and_retried_through_the_tools_bound_to_its_attempt() {
    let harness = Harness::start_with_verification(json!({
        "command": ["cmd", "/d", "/c", "exit", "3"],
    }));
    harness.ready_agent("Worker");
    let no_retries = |key: &str, depends_on: &[&str]| {
        let mut task = task(key, depends_on);
        task["max_retries"] = json!(0);
        task
    };
    let created = harness.ok(
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Verify it",
            "tasks": [no_retries("a", &[]), no_retries("b", &["a"])],
        }),
    );
    let tasks = created["objective"]["tasks"].as_array().unwrap();
    let (a, b) = (
        tasks[0]["task_id"].as_str().unwrap(),
        tasks[1]["task_id"].as_str().unwrap(),
    );

    let blocked = harness.wait_status(a, "BLOCKED");
    assert_eq!(blocked["cause"]["code"], "verification.failed");
    assert_eq!(blocked["result"], Value::Null, "never reported as done");
    let verification = &blocked["attempts"][0]["verification"];
    assert_eq!(verification["status"], "FAILED");
    assert_eq!(verification["exit_code"], 3);
    assert_eq!(
        verification["spec"]["command"],
        json!(["cmd", "/d", "/c", "exit", "3"])
    );
    assert_eq!(harness.task(b)["status"], "CREATED", "no cascade");
    let first = blocked["attempts"][0]["execution_id"].as_str().unwrap();

    // An agent never decides, and an attempt the task has not got is not it.
    let agent = harness.agent_token(0);
    let (refused, error) = harness.call_as(&agent, "approve_task", json!({"task_id": a}));
    assert!(refused, "{error}");
    assert_eq!(error["error"]["code"], "permission.denied");
    let stale = harness.fails(
        "approve_task",
        json!({"task_id": a, "execution_id": "elsewhere"}),
    );
    assert_eq!(stale["code"], "task.state_conflict");
    assert_eq!(harness.task(a)["status"], "BLOCKED");

    let approved = harness.ok(
        "approve_task",
        json!({"task_id": a, "execution_id": first, "note": "flaky on this machine"}),
    );
    let task_a = &approved["task"];
    assert_eq!(task_a["status"], "COMPLETED");
    assert_eq!(task_a["result"]["evidence"]["kind"], "human_approval");
    let decision = &task_a["decisions"][0];
    assert_eq!(decision["decision"], "approve");
    assert_eq!(decision["execution_id"], first);
    assert_eq!(decision["approver"]["origin"], "mcp");
    assert_eq!(decision["note"], "flaky on this machine");
    let again = harness.ok("approve_task", json!({"task_id": a, "execution_id": first}));
    assert_eq!(again["task"]["decisions"].as_array().unwrap().len(), 1);

    // b was waiting for a: it runs now, and its own check blocks it.
    let blocked_b = harness.wait_status(b, "BLOCKED");
    let seen_b = blocked_b["attempts"][0]["execution_id"].as_str().unwrap();
    let retried = harness.ok("retry_task", json!({"task_id": b, "execution_id": seen_b}));
    assert_eq!(retried["task"]["decisions"][0]["decision"], "retry");
    assert_eq!(retried["task"]["decisions"][0]["execution_id"], seen_b);
    let blocked_again = harness.wait_task(b, "a second attempt blocked", |task| {
        task["status"] == "BLOCKED" && task["attempts"].as_array().unwrap().len() == 2
    });
    assert_eq!(
        blocked_again["cause"]["code"], "verification.failed",
        "a person's retry blocks again, it does not fail"
    );
    let repeated = harness.ok("retry_task", json!({"task_id": b, "execution_id": seen_b}));
    assert_eq!(repeated["task"]["decisions"].as_array().unwrap().len(), 1);
    assert_eq!(repeated["task"]["status"], "BLOCKED", "not retried again");
    assert_eq!(
        repeated["task"]["attempts"].as_array().unwrap().len(),
        2,
        "no attempt for the repeat"
    );
}

#[test]
fn a_planned_draft_creates_nothing_until_create_objective_gets_it_unchanged() {
    let harness = Harness::start();
    let objectives = harness.data_dir.join("objectives.json");
    let before = fs::read(&objectives).ok();
    let goal = json!({"project_id": harness.project_id(), "goal": "Add a login page."});

    let planned = harness.ok("plan_objective", goal.clone());

    assert_eq!(
        fs::read(&objectives).ok(),
        before,
        "objectives.json is untouched"
    );
    assert_eq!(harness.ok("list_tasks", json!({}))["objectives"], json!([]));
    let sessions = harness.planner.sessions();
    assert_eq!(sessions.len(), 1, "one planning session");
    assert!(sessions[0].inputs()[0].ends_with("Goal:\nAdd a login page."));
    assert_eq!(harness.planner.running(), 0, "the planning session ended");
    let draft = planned["draft"].clone();
    assert_eq!(draft["project_id"], harness.project_id());
    assert_eq!(draft["tasks"][1]["depends_on"], json!(["page"]));

    harness
        .planner
        .set_turns(FakeTurns::Answer(format!("Here is the plan:\n{PLAN}")));
    let error = harness.fails("plan_objective", goal);
    assert_eq!(error["code"], "planner.invalid_plan");
    assert_eq!(error["kind"], "runtime_error");
    assert_eq!(fs::read(&objectives).ok(), before, "still untouched");

    let created = harness.ok("create_objective", draft);

    let objective = &created["objective"];
    assert_eq!(objective["title"], "Login");
    let statuses: Vec<&Value> = objective["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| &task["status"])
        .collect();
    assert_eq!(statuses, [&json!("READY"), &json!("CREATED")]);
    assert_eq!(
        objective["tasks"][1]["dependencies"],
        json!([objective["tasks"][0]["task_id"]])
    );
    assert_ne!(
        fs::read(&objectives).ok(),
        before,
        "create_objective stored it"
    );
    assert_eq!(harness.core.api().list_objectives().unwrap().len(), 1);
}

#[test]
fn a_proposal_creates_nothing_until_the_user_approves_it_and_an_agent_cannot() {
    let harness = Harness::start();
    let agent = harness.ready_agent("worker");
    let objectives = harness.data_dir.join("objectives.json");
    let proposals = harness.data_dir.join("proposals.json");
    let before = fs::read(&objectives).ok();
    let goal = json!({"project_id": harness.project_id(), "goal": "Add a login page."});

    let proposed = harness.ok("propose_objective", goal.clone())["proposal"].clone();

    let first = proposed["proposal_id"].as_str().unwrap().to_owned();
    assert_eq!(proposed["state"], "pending");
    assert_eq!(proposed["revision"], 1);
    assert_eq!(proposed["source"]["kind"], "planner");
    assert_eq!(proposed["plan"]["tasks"][1]["depends_on"], json!(["page"]));
    assert_eq!(proposed["resolution"], Value::Null);
    assert!(proposals.exists(), "proposals.json holds the proposal");
    assert_eq!(
        fs::read(&objectives).ok(),
        before,
        "objectives.json is untouched"
    );
    assert_eq!(harness.ok("list_tasks", json!({}))["objectives"], json!([]));
    let worker = &harness.runtime.sessions()[0];
    assert!(
        worker.inputs().is_empty(),
        "the idle agent was given no turn"
    );

    // An agent's credential reads proposals and decides none.
    let session = harness.agent_token(0);
    let (is_error, read) = harness.call_as(&session, "list_proposals", json!({}));
    assert!(
        !is_error && read["proposals"][0]["proposal_id"] == first.as_str(),
        "{read}"
    );
    for (tool, arguments) in [
        ("propose_objective", goal.clone()),
        (
            "edit_proposal",
            json!({"proposal_id": first, "title": "T", "tasks": [{"key": "a", "title": "A"}]}),
        ),
        ("approve_proposal", json!({"proposal_id": first})),
        ("reject_proposal", json!({"proposal_id": first})),
    ] {
        let (is_error, denied) = harness.call_as(&session, tool, arguments);
        assert!(is_error, "{tool}");
        assert_eq!(denied["error"]["kind"], "authorization_error", "{tool}");
        assert_eq!(denied["error"]["code"], "permission.denied", "{tool}");
    }
    assert_eq!(fs::read(&objectives).ok(), before, "still untouched");

    // An injected field is refused by the schema, before the Core.
    let injected = harness.fails(
        "edit_proposal",
        json!({"proposal_id": first, "title": "T", "tasks": [
            {"key": "a", "title": "A", "assigned_agent_id": agent.agent_id().as_str()}]}),
    );
    assert_eq!(injected["code"], "validation.invalid_arguments");

    let edited = harness.ok(
        "edit_proposal",
        json!({"proposal_id": first, "title": "Login v2", "tasks": [
            {"key": "all", "title": "Everything", "estimate": "large"}]}),
    )["proposal"]
        .clone();
    let second = edited["proposal_id"].as_str().unwrap().to_owned();
    assert_eq!(
        (edited["revision"].clone(), edited["previous"].clone()),
        (json!(2), json!(first))
    );
    assert_eq!(edited["source"]["kind"], "operator");
    let stale = harness.fails("approve_proposal", json!({"proposal_id": first}));
    assert_eq!(stale["kind"], "state_conflict");
    assert_eq!(stale["code"], "proposal.superseded");
    assert_eq!(fs::read(&objectives).ok(), before, "nothing was approved");
    let listed = harness.ok("list_proposals", json!({"state": "pending"}));
    assert_eq!(listed["proposals"].as_array().unwrap().len(), 1);
    assert_eq!(listed["proposals"][0]["proposal_id"], second.as_str());

    let approved = harness.ok("approve_proposal", json!({"proposal_id": second}));

    assert_eq!(approved["proposal"]["state"], "approved");
    let objective = &approved["objective"];
    assert_eq!(objective["title"], "Login v2");
    assert_eq!(
        approved["proposal"]["resolution"]["objective_id"],
        objective["objective_id"]
    );
    assert_eq!(objective["tasks"].as_array().unwrap().len(), 1);
    assert_eq!(objective["tasks"][0]["paths"], json!([]));
    assert_eq!(objective["tasks"][0]["timeout_secs"], Value::Null);
    assert_ne!(
        fs::read(&objectives).ok(),
        before,
        "approval stored the objective"
    );
    let again = harness.fails("approve_proposal", json!({"proposal_id": second}));
    assert_eq!(again["kind"], "state_conflict");
    assert_eq!(again["code"], "proposal.already_decided");
    assert_eq!(harness.core.api().list_objectives().unwrap().len(), 1);

    // Every revision is kept with its decision, across a read of the file.
    let stored: Value = serde_json::from_str(&fs::read_to_string(&proposals).unwrap()).unwrap();
    let states: Vec<&Value> = stored["proposals"]
        .as_array()
        .unwrap()
        .iter()
        .map(|proposal| &proposal["state"])
        .collect();
    assert_eq!(states, [&json!("superseded"), &json!("approved")]);
}
