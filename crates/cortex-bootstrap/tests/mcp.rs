//! The MCP server through the real composition root (ADR 0008, TODO S6): the
//! Core is started by `start_with` with the fake runtime and spoken to over
//! real HTTP on the loopback interface, so the transport, the JSON-RPC layer,
//! the authentication of the Core and the use cases are all the production
//! ones.

use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::AgentId;
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::{FakeRuntime, FakeTurns};
use serde_json::{Value, json};

const RUNTIME: &str = "test-runtime";
/// A runtime that reports turn ends and can interrupt them.
const TURN_RUNTIME: &str = "turn-runtime";
const TOOLS: [&str; 49] = [
    "list_projects",
    "list_runtimes",
    "list_accounts",
    "list_agents",
    "get_agent_status",
    "create_agent",
    "update_agent",
    "start_agent",
    "send_message",
    "interrupt_agent",
    "stop_agent",
    "poll_agent_events",
    "create_objective",
    "plan_objective",
    "propose_objective",
    "list_proposals",
    "edit_proposal",
    "approve_proposal",
    "reject_proposal",
    "propose_replan",
    "get_objective_report",
    "list_tasks",
    "get_task_status",
    "cancel_task",
    "cancel_objective",
    "pause_objective",
    "resume_objective",
    "reassign_task",
    "approve_task",
    "retry_task",
    "integrate_task",
    "list_skills",
    "post_message",
    "read_messages",
    "ack_message",
    "post_to_group",
    "read_group",
    "list_peers",
    "delegate_task",
    "get_delegation",
    "graph_status",
    "graph_query",
    "graph_explain",
    "graph_affected",
    "browser_open",
    "browser_action",
    "browser_close",
    "browser_sessions",
    "browser_fetch",
];

// ------------------------------------------------------------------ setup --

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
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

    /// Writes the `mcp` section of `config.json`.
    fn configure(&self, mcp: Value) {
        fs::write(
            self.data_dir().join("config.json"),
            json!({"schema_version": 1, "mcp": mcp}).to_string(),
        )
        .unwrap();
    }

    fn options(&self) -> BootOptions {
        BootOptions {
            data_dir: Some(self.data_dir()),
        }
    }

    fn boot(&self, fake: &Arc<FakeRuntime>) -> RunningCore {
        self.boot_with(&[fake])
    }

    fn boot_with(&self, fakes: &[&Arc<FakeRuntime>]) -> RunningCore {
        let fakes: Vec<Arc<dyn AgentRuntime>> = fakes
            .iter()
            .map(|fake| Arc::clone(*fake) as Arc<dyn AgentRuntime>)
            .collect();
        start_with(self.options(), move |_| fakes).unwrap()
    }

    /// The user token, turned on as the user does in the MCP screen: the file
    /// holds it sealed and off (SEC-002).
    fn user_token(&self, core: &RunningCore) -> String {
        core.api().set_local_token_enabled(true).unwrap();
        core.api().reveal_local_token().unwrap().expose().to_owned()
    }

    fn log_text(&self) -> String {
        fs::read_to_string(self.data_dir().join("logs").join("cortex.log")).unwrap()
    }

    /// Every record of the log, oldest first.
    fn records(&self) -> Vec<Value> {
        self.log_text()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn logged(&self, event: &str) -> Vec<Value> {
        self.records()
            .into_iter()
            .filter(|record| record["event"] == event)
            .collect()
    }

    fn events(&self) -> Vec<String> {
        self.records()
            .iter()
            .map(|record| record["event"].as_str().unwrap().to_owned())
            .collect()
    }
}

/// A free port: bound and released at once, so a Core may be told to take it.
fn free_port() -> u16 {
    TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// A Core with the MCP server on an ephemeral port.
struct Server {
    setup: Setup,
    core: RunningCore,
    fake: Arc<FakeRuntime>,
    /// Registered as `TURN_RUNTIME`.
    turns: Arc<FakeRuntime>,
    endpoint: String,
    port: u16,
    token: String,
}

impl Server {
    fn start() -> Self {
        let setup = Setup::new();
        setup.configure(json!({"port": 0}));
        let fake = Arc::new(FakeRuntime::new(RUNTIME));
        let turns = Arc::new(FakeRuntime::with_turns(TURN_RUNTIME));
        let core = setup.boot_with(&[&fake, &turns]);
        let endpoint = core
            .mcp_endpoint()
            .expect("the MCP server is up")
            .to_owned();
        let port = endpoint
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix("/mcp"))
            .and_then(|port| port.parse().ok())
            .unwrap_or_else(|| panic!("unexpected endpoint {endpoint}"));
        let token = setup.user_token(&core);
        Self {
            setup,
            core,
            fake,
            turns,
            endpoint,
            port,
            token,
        }
    }

    /// A `POST /mcp` that is valid in everything but its authentication.
    fn request(&self) -> Request {
        Request::post(self.port)
    }

    /// A valid request of the user.
    fn authorized(&self) -> Request {
        self.request().bearer(&self.token)
    }

    /// A JSON-RPC request; returns the JSON-RPC response (HTTP `200`).
    fn rpc_as(&self, token: &str, method: &str, params: Value) -> Value {
        let reply = self
            .request()
            .bearer(token)
            .json(&rpc_request(method, params))
            .send(self.port);
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.header("content-type"), Some("application/json"));
        let response = reply.json();
        assert_eq!(response["jsonrpc"], "2.0");
        response
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        self.rpc_as(&self.token, method, params)
    }

    /// Calls a tool as `token`; the call itself must have been understood
    /// (a tool failure is a result, not a JSON-RPC error).
    fn call_as(&self, token: &str, tool: &str, arguments: Value) -> ToolResult {
        let response = self.rpc_as(
            token,
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
        );
        assert!(response.get("error").is_none(), "{response}");
        let result = &response["result"];
        let structured = result["structuredContent"].clone();
        let text: Value = serde_json::from_str(result["content"][0]["text"].as_str().unwrap())
            .expect("the text is JSON");
        assert_eq!(result["content"][0]["type"], "text");
        assert_eq!(text, structured, "the text repeats the structured content");
        ToolResult {
            is_error: result["isError"].as_bool().unwrap(),
            structured,
        }
    }

    /// Calls a tool as the user and requires it to succeed.
    fn ok(&self, tool: &str, arguments: Value) -> Value {
        let result = self.call_as(&self.token, tool, arguments);
        assert!(!result.is_error, "{tool} failed: {}", result.structured);
        result.structured
    }

    /// Calls a tool as the user and requires it to fail; returns the error.
    fn fails(&self, tool: &str, arguments: Value) -> Value {
        let result = self.call_as(&self.token, tool, arguments);
        assert!(result.is_error, "{tool} succeeded: {}", result.structured);
        result.structured["error"].clone()
    }

    /// Creates an Agent of the fake runtime through the MCP and returns its id.
    fn create_agent(&self, project_id: &str, name: &str) -> String {
        let created = self.ok(
            "create_agent",
            json!({"display_name": name, "project_id": project_id, "runtime_id": RUNTIME}),
        );
        created["agent"]["agent_id"].as_str().unwrap().to_owned()
    }

    fn project_id(&self) -> String {
        self.core
            .api()
            .create_project("Demo", &self.setup.project_dir())
            .unwrap()
            .project_id()
            .to_string()
    }
}

struct ToolResult {
    is_error: bool,
    structured: Value,
}

// ------------------------------------------------------------ HTTP client --

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn rpc_request(method: &str, params: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": NEXT_ID.fetch_add(1, Ordering::SeqCst),
        "method": method,
        "params": params,
    })
}

enum Length {
    /// The length of the body.
    Auto,
    Explicit(String),
    Missing,
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    length: Length,
    body: Vec<u8>,
}

impl Request {
    fn post(port: u16) -> Self {
        Self {
            method: "POST".to_owned(),
            path: "/mcp".to_owned(),
            headers: Vec::new(),
            length: Length::Auto,
            body: Vec::new(),
        }
        .header("Host", &format!("127.0.0.1:{port}"))
        .header("Content-Type", "application/json")
    }

    fn method(mut self, method: &str) -> Self {
        self.method = method.to_owned();
        self
    }

    fn path(mut self, path: &str) -> Self {
        self.path = path.to_owned();
        self
    }

    /// Sets a header, replacing the one of the same name.
    fn header(mut self, name: &str, value: &str) -> Self {
        self = self.without(name);
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    fn without(mut self, name: &str) -> Self {
        self.headers
            .retain(|(candidate, _)| !candidate.eq_ignore_ascii_case(name));
        self
    }

    fn bearer(self, token: &str) -> Self {
        self.header("Authorization", &format!("Bearer {token}"))
    }

    fn json(self, body: &Value) -> Self {
        self.body(body.to_string().into_bytes())
    }

    fn body(mut self, body: Vec<u8>) -> Self {
        self.body = body;
        self
    }

    fn length(mut self, length: Length) -> Self {
        self.length = length;
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = format!("{} {} HTTP/1.1\r\n", self.method, self.path).into_bytes();
        for (name, value) in &self.headers {
            bytes.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        match &self.length {
            Length::Auto => bytes
                .extend_from_slice(format!("Content-Length: {}\r\n", self.body.len()).as_bytes()),
            Length::Explicit(value) => {
                bytes.extend_from_slice(format!("Content-Length: {value}\r\n").as_bytes());
            }
            Length::Missing => {}
        }
        bytes.extend_from_slice(b"\r\n");
        bytes.extend_from_slice(&self.body);
        bytes
    }

    fn send(&self, port: u16) -> Reply {
        exchange(port, &self.bytes())
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {:?}", self.body))
    }

    fn error(&self) -> Value {
        self.json()["error"].clone()
    }
}

fn connect(port: u16) -> TcpStream {
    let stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    stream
}

/// Writes `bytes` on a new connection and reads the response to its end (the
/// server closes after each response).
fn exchange(port: u16, bytes: &[u8]) -> Reply {
    let mut stream = connect(port);
    stream.write_all(bytes).unwrap();
    read_reply(&mut stream)
}

fn read_reply(stream: &mut TcpStream) -> Reply {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    parse_reply(&raw)
}

fn parse_reply(raw: &[u8]) -> Reply {
    let split = raw
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .unwrap_or_else(|| panic!("no complete response: {:?}", String::from_utf8_lossy(raw)));
    let head = std::str::from_utf8(&raw[..split]).unwrap();
    let body = String::from_utf8(raw[split + 4..].to_vec()).unwrap();
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .and_then(|status| status.parse().ok())
        .unwrap();
    let headers = lines
        .map(|line| {
            let (name, value) = line.split_once(": ").unwrap();
            (name.to_owned(), value.to_owned())
        })
        .collect();
    let reply = Reply {
        status,
        headers,
        body,
    };
    // Every response says how long it is and that the connection ends.
    assert_eq!(
        reply.header("content-length"),
        Some(reply.body.len().to_string().as_str())
    );
    assert_eq!(reply.header("connection"), Some("close"));
    reply
}

// ------------------------------------------------------------- lifecycle --

#[test]
fn serves_the_mcp_lifecycle_and_stops_with_the_core() {
    let server = Server::start();
    assert_eq!(server.core.api().phase(), CorePhase::Ready);

    let initialized = server.rpc(
        "initialize",
        json!({
            "protocolVersion": "2025-06-18",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"},
        }),
    );
    let result = &initialized["result"];
    assert_eq!(result["protocolVersion"], "2025-06-18");
    assert_eq!(
        result["capabilities"],
        json!({"tools": {"listChanged": false}})
    );
    assert_eq!(result["serverInfo"]["name"], "cortex");

    let notified = server
        .authorized()
        .json(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        .send(server.port);
    assert_eq!(notified.status, 202);
    assert_eq!(notified.body, "");

    let listed = server.rpc("tools/list", json!({}));
    let tools = listed["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, TOOLS);
    for tool in tools {
        let schema = &tool["inputSchema"];
        assert_eq!(schema["type"], "object", "{tool}");
        assert_eq!(schema["additionalProperties"], false, "{tool}");
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }

    assert_eq!(
        server.ok("list_projects", json!({})),
        json!({"projects": []})
    );

    let port = server.port;
    server.core.shutdown().unwrap();

    assert!(
        TcpStream::connect(("127.0.0.1", port)).is_err(),
        "the port is free once the Core is stopped"
    );
    // The health checks of the boot log on their own threads, at any moment.
    let lifecycle: Vec<String> = server
        .setup
        .events()
        .into_iter()
        .filter(|event| event != "runtime.health_changed")
        .collect();
    assert_eq!(
        lifecycle,
        [
            "core.starting",
            "config.loaded",
            "recovery.completed",
            "core.ready",
            "mcp.started",
            // `Server::start` turns the user token on, as the user would.
            "mcp.local_token_changed",
            "core.draining",
            "core.stopped",
            "mcp.stopped",
        ]
    );
    let started = &server.setup.logged("mcp.started")[0];
    assert_eq!(started["fields"]["endpoint"], server.endpoint.as_str());
    assert!(
        !server.setup.log_text().contains(&server.token),
        "the token never reaches the log"
    );
}

/// QA B-04: another program held the default port and MCP silently stopped.
/// The server takes the next free port instead and says so.
#[test]
fn a_port_in_use_moves_the_server_to_the_next_free_one() {
    let setup = Setup::new();
    let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = occupied.local_addr().unwrap().port();
    setup.configure(json!({"port": port}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));

    let core = setup.boot(&fake);

    assert_eq!(core.api().phase(), CorePhase::Ready);
    let endpoint = core.mcp_endpoint().expect("the server runs").to_owned();
    assert_ne!(endpoint, format!("http://127.0.0.1:{port}/mcp"));
    let notice = core.mcp_notice().expect("the move is reported");
    assert_eq!(notice.code, "mcp.port_fallback");
    assert!(notice.message.contains(&port.to_string()), "{}", notice.message);
    let moved = setup.logged("mcp.port_fallback");
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0]["fields"]["configured_port"], port);
    assert!(setup.logged("mcp.start_failed").is_empty());
    core.shutdown().unwrap();
    drop(occupied);
}

#[test]
fn a_port_in_use_with_no_free_one_after_it_leaves_the_core_running_without_mcp() {
    let setup = Setup::new();
    let occupied = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = occupied.local_addr().unwrap().port();
    // The fallbacks too: those another program holds already are just as taken.
    let fallbacks: Vec<_> = (1..=9)
        .filter_map(|step| port.checked_add(step))
        .filter_map(|next| TcpListener::bind(("127.0.0.1", next)).ok())
        .collect();
    setup.configure(json!({"port": port}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));

    let core = setup.boot(&fake);

    assert_eq!(core.api().phase(), CorePhase::Ready);
    assert_eq!(core.mcp_endpoint(), None);
    assert_eq!(core.mcp_notice().map(|notice| notice.code), Some("mcp.bind_failed"));
    assert!(core.api().list_agents().unwrap().is_empty());
    let failed = setup.logged("mcp.start_failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["level"], "error");
    assert_eq!(failed[0]["fields"]["port"], port);
    assert_eq!(failed[0]["fields"]["code"], "mcp.bind_failed");
    assert!(
        failed[0]["fields"]["cause"]
            .as_str()
            .is_some_and(|cause| !cause.is_empty())
    );
    assert!(setup.logged("mcp.started").is_empty());
    // Without a server there is nothing to call back: no credential is issued.
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = core
        .api()
        .create_agent(cortex_application::CreateAgentRequest {
            display_name: "Agent".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: Default::default(),
            interaction: cortex_application::InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    core.api().start_agent(agent.agent_id()).unwrap();
    assert_eq!(fake.environments(), [Vec::<(String, String)>::new()]);

    core.shutdown().unwrap();
    assert!(setup.logged("mcp.stopped").is_empty());
    drop(fallbacks);
    drop(occupied);
}

#[test]
fn an_invalid_token_record_leaves_the_core_running_without_mcp_and_the_port_free() {
    let setup = Setup::new();
    let port = free_port();
    setup.configure(json!({"port": port}));
    fs::write(
        setup.data_dir().join("mcp.json"),
        json!({"schema_version": 1, "user_token": "not-a-token"}).to_string(),
    )
    .unwrap();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));

    let core = setup.boot(&fake);

    assert_eq!(core.api().phase(), CorePhase::Ready);
    assert_eq!(core.mcp_endpoint(), None);
    let failed = setup.logged("mcp.start_failed");
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0]["fields"]["code"], "mcp.token_record_invalid");
    assert!(
        failed[0]["fields"]["remediation"]
            .as_str()
            .unwrap()
            .contains("Delete")
    );
    assert!(
        !setup.log_text().contains("not-a-token"),
        "the content of the record is not logged"
    );
    // The socket bound before the token was read was released again.
    drop(TcpListener::bind(("127.0.0.1", port)).expect("the port is free"));
    core.shutdown().unwrap();
}

#[test]
fn a_boot_that_fails_before_ready_does_not_leave_the_port_bound() {
    let setup = Setup::new();
    let port = free_port();
    setup.configure(json!({"port": port}));
    fs::write(setup.data_dir().join("processes.json"), "{ not json").unwrap();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let runtime = Arc::clone(&fake);

    let error = start_with(setup.options(), move |_| {
        vec![runtime as Arc<dyn AgentRuntime>]
    })
    .err()
    .expect("the boot stops");

    assert_eq!(error.code(), "storage.corrupt_record");
    drop(TcpListener::bind(("127.0.0.1", port)).expect("the port is free"));
}

#[test]
fn the_server_can_be_turned_off() {
    let setup = Setup::new();
    setup.configure(json!({"enabled": false}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));

    let core = setup.boot(&fake);
    core.shutdown().unwrap();

    assert_eq!(core.mcp_endpoint(), None);
    assert!(!setup.events().iter().any(|event| event.starts_with("mcp.")));
    assert!(
        !setup.data_dir().join("mcp.json").exists(),
        "no token is made"
    );
}

fn port_of(core: &RunningCore) -> u16 {
    core.mcp_endpoint()
        .unwrap()
        .rsplit(':')
        .next()
        .unwrap()
        .trim_end_matches("/mcp")
        .parse()
        .unwrap()
}

fn ping_status(port: u16, token: &str) -> u16 {
    Request::post(port)
        .bearer(token)
        .json(&rpc_request("ping", json!({})))
        .send(port)
        .status
}

#[test]
fn the_user_token_and_its_switch_survive_a_restart() {
    let setup = Setup::new();
    setup.configure(json!({"port": 0}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let first = setup.boot(&fake);
    let token = setup.user_token(&first);
    assert_eq!(token.len(), 64);
    first.shutdown().unwrap();

    let second = setup.boot(&fake);

    assert_eq!(ping_status(port_of(&second), &token), 200);
    assert!(second.api().local_token_status().unwrap().enabled);
    assert!(second.api().reveal_local_token().unwrap().matches(&token));
    second.shutdown().unwrap();
}

/// SEC-002: a fresh token is sealed on disk and refused until the user turns
/// it on; a regenerated one retires the old value at once.
#[test]
fn the_user_token_is_sealed_off_until_turned_on_and_retired_by_a_new_one() {
    let setup = Setup::new();
    setup.configure(json!({"port": 0}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    let core = setup.boot(&fake);
    let port = port_of(&core);
    let token = core.api().reveal_local_token().unwrap().expose().to_owned();

    let record = fs::read_to_string(setup.data_dir().join("mcp.json")).unwrap();
    assert!(
        !record.contains(&token),
        "the file never holds it in the clear"
    );
    assert!(!core.api().local_token_status().unwrap().enabled);
    assert_eq!(ping_status(port, &token), 401);

    core.api().set_local_token_enabled(true).unwrap();
    assert_eq!(ping_status(port, &token), 200);

    core.api().regenerate_local_token().unwrap();
    let new = core.api().reveal_local_token().unwrap().expose().to_owned();
    assert_eq!(ping_status(port, &token), 401);
    assert_eq!(ping_status(port, &new), 200);
    assert!(
        !setup.log_text().contains(&new) && !setup.log_text().contains(&token),
        "no value reaches the log"
    );
    core.shutdown().unwrap();
}

/// A token of an earlier Cortex, in the clear, keeps its value but is sealed
/// and off until the user turns it on (SEC-002).
#[test]
fn a_token_in_the_clear_is_sealed_and_turned_off_at_the_next_start() {
    let setup = Setup::new();
    setup.configure(json!({"port": 0}));
    let old = "a".repeat(64);
    fs::write(
        setup.data_dir().join("mcp.json"),
        json!({"schema_version": 1, "user_token": old}).to_string(),
    )
    .unwrap();
    let fake = Arc::new(FakeRuntime::new(RUNTIME));

    let core = setup.boot(&fake);

    assert_eq!(ping_status(port_of(&core), &old), 401);
    assert!(core.api().reveal_local_token().unwrap().matches(&old));
    assert!(
        !fs::read_to_string(setup.data_dir().join("mcp.json"))
            .unwrap()
            .contains(&old)
    );
    core.api().set_local_token_enabled(true).unwrap();
    assert_eq!(ping_status(port_of(&core), &old), 200);
    core.shutdown().unwrap();
}

// ------------------------------------------------------------------- auth --

#[test]
fn a_call_without_a_valid_credential_is_refused_with_a_challenge() {
    let server = Server::start();
    let body = rpc_request("tools/list", json!({}));

    let missing = server.request().json(&body).send(server.port);
    let wrong = server
        .request()
        .bearer("0".repeat(64).as_str())
        .json(&body)
        .send(server.port);
    let basic = server
        .request()
        .header("Authorization", "Basic dXNlcjpwdw==")
        .json(&body)
        .send(server.port);

    for reply in [&missing, &wrong, &basic] {
        assert_eq!(reply.status, 401);
        // RFC 9728: the challenge says where to learn how to get a token.
        let challenge = format!(
            "Bearer resource_metadata=\"http://127.0.0.1:{}/.well-known/oauth-protected-resource\"",
            server.port
        );
        // RFC 6750: a token that was presented and refused is named as such.
        let expected = if std::ptr::eq(reply, &wrong) {
            format!("{challenge}, error=\"invalid_token\"")
        } else {
            challenge.clone()
        };
        assert_eq!(reply.header("www-authenticate"), Some(expected.as_str()));
        assert_eq!(reply.header("content-type"), Some("application/json"));
        let error = reply.error();
        assert_eq!(error["kind"], "authorization_error");
        assert!(
            error["message"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(
            error["remediation"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
        assert!(
            error["correlation_id"]
                .as_str()
                .is_some_and(|text| !text.is_empty())
        );
    }
    assert_eq!(missing.error()["code"], "auth.credential_missing");
    assert_eq!(basic.error()["code"], "auth.credential_missing");
    assert_eq!(wrong.error()["code"], "auth.credential_invalid");
    assert!(
        !wrong.body.contains(&"0".repeat(64)),
        "the credential is not echoed"
    );
    // The Core records the first refusal, with the surface it came through;
    // the next ones within 10 s are only counted.
    let refused = server.setup.logged("api.command_failed");
    assert_eq!(refused.len(), 1);
    assert!(refused.iter().all(|record| {
        record["fields"]["operation"] == "authenticate" && record["fields"]["origin"] == "mcp"
    }));

    let accepted = server.authorized().json(&body).send(server.port);
    assert_eq!(accepted.status, 200);
}

#[test]
fn the_credential_of_a_session_reads_but_cannot_administer_and_dies_with_its_session() {
    let server = Server::start();
    let project_id = server.project_id();
    let agent_id = server.create_agent(&project_id, "Worker");
    let other_id = server.create_agent(&project_id, "Other");
    let elsewhere = server
        .core
        .api()
        .create_project("Elsewhere", &std::env::temp_dir())
        .unwrap()
        .project_id()
        .to_string();
    let stranger_id = server.create_agent(&elsewhere, "Stranger");
    server.ok("start_agent", json!({"agent_id": agent_id}));
    let environment = server.fake.environments().remove(0);
    let value = |name: &str| {
        environment
            .iter()
            .find(|(candidate, _)| candidate == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_else(|| panic!("{name} is not in the environment"))
    };
    assert_eq!(value("CORTEX_MCP_URL"), server.endpoint);
    let session = value("CORTEX_MCP_TOKEN");
    assert_ne!(
        session, server.token,
        "a session never gets the token of the user"
    );

    // It reads what the user reads in its own project, and nothing of
    // another (SEC-001).
    let seen = server.call_as(&session, "list_agents", json!({}));
    assert!(!seen.is_error);
    assert_eq!(seen.structured["agents"].as_array().unwrap().len(), 2);
    assert!(
        !server
            .call_as(&session, "get_agent_status", json!({"agent_id": other_id}))
            .is_error
    );
    let hidden = server.call_as(
        &session,
        "get_agent_status",
        json!({"agent_id": stranger_id}),
    );
    assert!(hidden.is_error);
    assert_eq!(hidden.structured["error"]["code"], "agent.not_found");
    assert_eq!(
        server.ok("list_agents", json!({}))["agents"]
            .as_array()
            .unwrap()
            .len(),
        3,
        "the user reads every project"
    );
    assert!(
        !server
            .call_as(&session, "poll_agent_events", json!({}))
            .is_error
    );
    // Nor the name and folder of another project (WIT-57).
    let projects = server.call_as(&session, "list_projects", json!({}));
    assert!(!projects.is_error);
    let projects = projects.structured["projects"].as_array().unwrap().clone();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0]["project_id"], json!(project_id));
    assert!(
        server.ok("list_projects", json!({}))["projects"]
            .as_array()
            .unwrap()
            .len()
            >= 2,
        "the user lists every project"
    );

    // It changes nothing: creating, sending and controlling are the user's.
    for (tool, arguments) in [
        (
            "create_agent",
            json!({"display_name": "Spawn", "project_id": project_id, "runtime_id": RUNTIME}),
        ),
        (
            "send_message",
            json!({"agent_id": agent_id, "message": "hi"}),
        ),
        ("start_agent", json!({"agent_id": other_id})),
        ("interrupt_agent", json!({"agent_id": agent_id})),
        ("stop_agent", json!({"agent_id": agent_id})),
    ] {
        let denied = server.call_as(&session, tool, arguments);
        assert!(denied.is_error, "{tool}");
        let error = &denied.structured["error"];
        assert_eq!(error["kind"], "authorization_error", "{tool}");
        assert_eq!(error["code"], "permission.denied", "{tool}");
        assert!(
            error["correlation_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty())
        );
    }
    assert_eq!(
        server.core.api().list_agents().unwrap().len(),
        3,
        "nothing was created"
    );
    assert!(server.fake.sessions()[0].inputs().is_empty());
    let denials: Vec<Value> = server
        .setup
        .logged("api.command_failed")
        .into_iter()
        .filter(|record| record["fields"]["code"] == "permission.denied")
        .collect();
    assert_eq!(denials.len(), 5);
    assert!(denials.iter().all(|record| {
        record["fields"]["origin"] == "mcp"
            && record["fields"]["caller"] == format!("agent:{agent_id}").as_str()
    }));

    // What the user does is recorded as allowed.
    let granted = server.setup.logged("permission.granted");
    assert!(granted.iter().any(|record| {
        record["fields"]["operation"] == "start_agent"
            && record["fields"]["caller"] == "user"
            && record["fields"]["origin"] == "mcp"
    }));

    // Once its session is over the credential is worth nothing.
    server.ok("stop_agent", json!({"agent_id": agent_id}));
    let body = rpc_request("tools/list", json!({}));
    let reply = server
        .request()
        .bearer(&session)
        .json(&body)
        .send(server.port);
    assert_eq!(reply.status, 401);
    assert_eq!(reply.error()["code"], "auth.credential_invalid");
    let log = server.setup.log_text();
    assert!(!log.contains(&session) && !log.contains(&server.token));
}

// ---------------------------------------------------------- HTTP boundary --

#[test]
fn a_host_or_origin_that_is_not_local_is_refused_before_anything_else() {
    let server = Server::start();
    let body = rpc_request("ping", json!({}));
    let port = server.port;

    // Even without a credential: the check comes first (DNS rebinding).
    for host in [
        "evil.example".to_owned(),
        format!("evil.example:{port}"),
        format!("127.0.0.1:{}", port.wrapping_add(1)),
        "127.0.0.1".to_owned(),
        format!("localhost.evil.example:{port}"),
    ] {
        let reply = server
            .request()
            .header("Host", &host)
            .json(&body)
            .send(port);
        assert_eq!(reply.status, 403, "Host: {host}");
        assert_eq!(reply.header("www-authenticate"), None);
    }
    for origin in [
        "http://evil.example",
        "https://evil.example:3000",
        "null",
        "http://localhost.evil.example",
    ] {
        let reply = server
            .authorized()
            .header("Origin", origin)
            .json(&body)
            .send(port);
        assert_eq!(reply.status, 403, "Origin: {origin}");
    }

    for (host, origin) in [
        (format!("localhost:{port}"), None),
        (format!("LOCALHOST:{port}"), None),
        (format!("127.0.0.1:{port}"), Some("http://localhost:5173")),
        (format!("127.0.0.1:{port}"), Some("https://127.0.0.1")),
    ] {
        let mut request = server.authorized().header("Host", &host);
        if let Some(origin) = origin {
            request = request.header("Origin", origin);
        }
        assert_eq!(
            request.json(&body).send(port).status,
            200,
            "{host} {origin:?}"
        );
    }
}

#[test]
fn only_post_to_the_mcp_path_is_served() {
    let server = Server::start();
    let body = rpc_request("ping", json!({}));

    let get = server.authorized().method("GET").send(server.port);
    assert_eq!(get.status, 405);
    assert_eq!(get.header("allow"), Some("POST"));
    for method in ["PUT", "DELETE", "PATCH", "OPTIONS", "HEAD"] {
        let reply = server
            .authorized()
            .method(method)
            .json(&body)
            .send(server.port);
        assert_eq!(reply.status, 405, "{method}");
    }
    for path in ["/", "/mcp/", "/MCP", "/other", "/mcp/extra"] {
        let reply = server.authorized().path(path).json(&body).send(server.port);
        assert_eq!(reply.status, 404, "{path}");
    }
    // The path comes before the method.
    let reply = server
        .authorized()
        .method("GET")
        .path("/other")
        .send(server.port);
    assert_eq!(reply.status, 404);
    // A query string is not part of the path.
    let reply = server
        .authorized()
        .path("/mcp?x=1")
        .json(&body)
        .send(server.port);
    assert_eq!(reply.status, 200);
}

#[test]
fn the_content_type_and_the_length_of_the_body_are_checked_in_order() {
    let server = Server::start();
    let body = rpc_request("ping", json!({}));
    let port = server.port;

    let text = server
        .authorized()
        .header("Content-Type", "text/plain")
        .json(&body)
        .send(port);
    assert_eq!(text.status, 415);
    let none = server
        .authorized()
        .without("Content-Type")
        .json(&body)
        .send(port);
    assert_eq!(none.status, 415);
    let charset = server
        .authorized()
        .header("Content-Type", "application/json; charset=utf-8")
        .json(&body)
        .send(port);
    assert_eq!(charset.status, 200);

    // The type comes before the length, which comes before the credential.
    let both = server
        .request()
        .header("Content-Type", "text/plain")
        .header("Transfer-Encoding", "chunked")
        .length(Length::Missing)
        .send(port);
    assert_eq!(both.status, 415);
    let missing = server
        .request()
        .json(&body)
        .length(Length::Missing)
        .send(port);
    assert_eq!(missing.status, 411);
    let chunked = server
        .authorized()
        .header("Transfer-Encoding", "chunked")
        .length(Length::Missing)
        .body(b"2\r\n{}\r\n0\r\n\r\n".to_vec())
        .send(port);
    assert_eq!(chunked.status, 411);
    let malformed = server
        .authorized()
        .json(&body)
        .length(Length::Explicit("abc".to_owned()))
        .send(port);
    assert_eq!(malformed.status, 400);
}

#[test]
fn a_body_over_1_mib_is_refused_without_being_read_and_the_server_goes_on() {
    let server = Server::start();
    let port = server.port;
    let over = (1024 * 1024 + 1).to_string();

    let declared = server
        .authorized()
        .length(Length::Explicit(over.clone()))
        .send(port);
    assert_eq!(declared.status, 413);

    // The refusal reaches a client that is still sending the whole body.
    let mut stream = connect(port);
    let request = server
        .authorized()
        .length(Length::Explicit(over))
        .body(vec![b'x'; 1024 * 1024 + 1])
        .bytes();
    stream.write_all(&request).unwrap();
    assert_eq!(read_reply(&mut stream).status, 413);

    let exactly = vec![b' '; 1024 * 1024 - 100];
    let mut body = rpc_request("ping", json!({})).to_string().into_bytes();
    body.extend(exactly);
    assert_eq!(server.authorized().body(body).send(port).status, 200);
}

#[test]
fn a_body_cut_short_is_answered_400() {
    let server = Server::start();
    let mut request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .length(Length::Explicit("500".to_owned()))
        .bytes();
    request.truncate(request.len() - 5);
    let mut stream = connect(server.port);
    stream.write_all(&request).unwrap();
    stream.shutdown(std::net::Shutdown::Write).unwrap();

    let reply = read_reply(&mut stream);

    assert_eq!(reply.status, 400);
    assert_eq!(reply.error()["code"], "mcp.incomplete_body");
}

#[test]
fn a_client_that_expects_100_continue_gets_it_before_sending_its_body() {
    let server = Server::start();
    let request = server
        .authorized()
        .header("Expect", "100-continue")
        .json(&rpc_request("ping", json!({})));
    let bytes = request.bytes();
    let head_end = bytes.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
    let mut stream = connect(server.port);
    stream.write_all(&bytes[..head_end]).unwrap();

    let mut interim = [0_u8; 25];
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream.read_exact(&mut interim).unwrap();
    assert_eq!(&interim, b"HTTP/1.1 100 Continue\r\n\r\n");
    stream.write_all(&bytes[head_end..]).unwrap();
    let reply = read_reply(&mut stream);

    assert_eq!(reply.status, 200);
}

#[test]
fn malformed_http_is_refused_and_never_takes_the_server_down() {
    let server = Server::start();
    let port = server.port;

    let garbage = exchange(port, b"\xFF\xFE\x00\x01 not http\r\n\r\n");
    assert_eq!(garbage.status, 400);
    let bad_version = exchange(port, b"POST /mcp HTTP/9.9\r\nHost: x\r\n\r\n");
    assert_eq!(bad_version.status, 400);
    let no_colon = exchange(port, b"POST /mcp HTTP/1.1\r\nnot a header\r\n\r\n");
    assert_eq!(no_colon.status, 400);
    let mut huge = b"POST /mcp HTTP/1.1\r\nX-Fill: ".to_vec();
    huge.extend(vec![b'a'; 20 * 1024]);
    huge.extend_from_slice(b"\r\n\r\n");
    assert_eq!(exchange(port, &huge).status, 431);

    // A peer that goes away half way is not answered and not a problem.
    let mut half = connect(port);
    half.write_all(b"POST /mcp HTTP/1.1\r\nHost: ").unwrap();
    drop(half);
    let mut short = connect(port);
    let request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .length(Length::Explicit("1000".to_owned()))
        .bytes();
    short.write_all(&request).unwrap();
    short.shutdown(Shutdown::Write).unwrap();
    assert_eq!(
        read_reply(&mut short).status,
        400,
        "a body that ended early is answered"
    );

    assert_eq!(
        server
            .authorized()
            .json(&rpc_request("ping", json!({})))
            .send(port)
            .status,
        200
    );
}

// ------------------------------------------------------------- JSON-RPC --

#[test]
fn protocol_errors_are_json_rpc_errors_over_http_200() {
    let server = Server::start();
    let port = server.port;
    let send = |body: &[u8]| {
        let reply = server.authorized().body(body.to_vec()).send(port);
        assert_eq!(reply.status, 200);
        reply.json()
    };

    let parse = send(b"{ not json");
    assert_eq!(parse["error"]["code"], -32700);
    assert_eq!(parse["id"], Value::Null);
    let empty = send(b"");
    assert_eq!(empty["error"]["code"], -32700);
    let invalid_utf8 = send(b"{\"jsonrpc\":\"\xFF\"}");
    assert_eq!(invalid_utf8["error"]["code"], -32700);

    let batch = send(br#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#);
    assert_eq!(batch["error"]["code"], -32600);
    let scalar = send(b"42");
    assert_eq!(scalar["error"]["code"], -32600);
    let no_version = send(br#"{"id":1,"method":"ping"}"#);
    assert_eq!(no_version["error"]["code"], -32600);

    let unknown = server.rpc("resources/list", json!({}));
    assert_eq!(unknown["error"]["code"], -32601);
    let tool = server.rpc(
        "tools/call",
        json!({"name": "delete_everything", "arguments": {}}),
    );
    assert_eq!(tool["error"]["code"], -32602);
    assert!(tool["result"].is_null());

    assert_eq!(server.rpc("ping", json!({}))["result"], json!({}));
}

#[test]
fn initialize_negotiates_the_protocol_version() {
    let server = Server::start();
    let version = |requested: &str| {
        server.rpc("initialize", json!({"protocolVersion": requested}))["result"]["protocolVersion"]
            .as_str()
            .unwrap()
            .to_owned()
    };

    assert_eq!(version("2025-03-26"), "2025-03-26");
    assert_eq!(version("2025-06-18"), "2025-06-18");
    assert_eq!(version("2025-11-25"), "2025-11-25");
    assert_eq!(version("2024-11-05"), "2025-11-25");
    assert_eq!(version("2099-01-01"), "2025-11-25");
}

#[test]
fn notifications_and_responses_of_the_client_get_202_and_nothing_else() {
    let server = Server::start();
    for message in [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": 1}}),
        json!({"jsonrpc": "2.0", "id": 1, "result": {}}),
        json!({"jsonrpc": "2.0", "id": "a", "error": {"code": -1, "message": "no"}}),
    ] {
        let reply = server.authorized().json(&message).send(server.port);
        assert_eq!(reply.status, 202, "{message}");
        assert_eq!(reply.body, "");
    }
}

#[test]
fn arguments_that_do_not_match_the_schema_are_tool_errors_naming_the_field() {
    let server = Server::start();
    let project_id = server.project_id();
    let cases = [
        ("get_agent_status", json!({}), "agent_id"),
        ("get_agent_status", json!({"agent_id": 5}), "agent_id"),
        (
            "stop_agent",
            json!({"agent_id": "a", "force": true}),
            "force",
        ),
        ("list_agents", json!({"verbose": true}), "verbose"),
        (
            "create_agent",
            json!({"display_name": "x", "runtime_id": RUNTIME}),
            "project_id",
        ),
        (
            "create_agent",
            json!({"display_name": "x", "project_id": project_id, "runtime_id": RUNTIME, "config": {"model": 1}}),
            "config.model",
        ),
        ("send_message", json!({"agent_id": "a"}), "message"),
        ("poll_agent_events", json!({"after": -1}), "after"),
        ("poll_agent_events", json!({"after": "7"}), "after"),
        ("start_agent", json!("agent"), "object"),
        (
            "stop_agent",
            json!({"agent_id": "a".repeat(129)}),
            "agent_id",
        ),
    ];

    for (tool, arguments, field) in cases {
        let error = server.fails(tool, arguments.clone());
        assert_eq!(error["kind"], "invalid_argument", "{tool} {arguments}");
        assert_eq!(
            error["code"], "validation.invalid_arguments",
            "{tool} {arguments}"
        );
        assert!(
            error["correlation_id"]
                .as_str()
                .is_some_and(|id| !id.is_empty()),
            "the Core refused it: {error}"
        );
        let message = error["message"].as_str().unwrap();
        assert!(message.contains(field), "{tool} {arguments}: {message}");
        assert!(error["remediation"].as_str().unwrap().contains(tool));
    }
    // A call that names no arguments is a call with none.
    let response = server.rpc("tools/call", json!({"name": "list_agents"}));
    assert_eq!(response["result"]["isError"], false);
    assert!(
        server.core.api().list_agents().unwrap().is_empty(),
        "nothing ran for a bad call"
    );
}

// ------------------------------------------------------------------ tools --

#[test]
fn the_tools_have_the_effect_of_the_use_cases_they_call() {
    let server = Server::start();
    let project = server
        .core
        .api()
        .create_project("Demo", &server.setup.project_dir())
        .unwrap();
    let project_id = project.project_id().to_string();

    let projects = server.ok("list_projects", json!({}));
    assert_eq!(
        projects,
        json!({"projects": [{
            "project_id": project_id,
            "name": "Demo",
            "root_path": project.root_path().display().to_string(),
            "created_at": project.created_at().to_rfc3339(),
        }]})
    );

    // create_agent: the id comes back and the Agent is the one the UI sees.
    let created = server.ok(
        "create_agent",
        json!({
            "display_name": "Reviewer",
            "project_id": project_id,
            "runtime_id": RUNTIME,
            "config": {"model": "fast"},
        }),
    );
    let agent = &created["agent"];
    let agent_id = agent["agent_id"].as_str().unwrap();
    assert_eq!(agent["state"], "CREATED");
    assert_eq!(agent["interaction"], "structured");
    assert_eq!(agent["display_name"], "Reviewer");
    assert_eq!(agent["project_id"], project_id.as_str());
    assert_eq!(agent["runtime_id"], RUNTIME);
    assert_eq!(agent["config"], json!({"model": "fast"}));
    assert!(agent.get("last_failure").is_none());
    let seen_by_the_ui = server
        .core
        .api()
        .get_agent(&AgentId::from_string(agent_id))
        .unwrap();
    assert_eq!(seen_by_the_ui.display_name().as_str(), "Reviewer");
    assert_eq!(seen_by_the_ui.state().as_str(), "CREATED");
    assert_eq!(
        seen_by_the_ui.created_at().to_rfc3339(),
        agent["created_at"]
    );

    // The other way round: an Agent made by the UI is listed by the tool.
    let by_the_ui = server
        .core
        .api()
        .create_agent(cortex_application::CreateAgentRequest {
            display_name: "From the UI".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: Default::default(),
            interaction: cortex_application::InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let listed = server.ok("list_agents", json!({}));
    let ids: Vec<&str> = listed["agents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|agent| agent["agent_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [agent_id, by_the_ui.agent_id().as_str()]);

    let status = server.ok("get_agent_status", json!({"agent_id": agent_id}));
    assert_eq!(status["agent"], created["agent"]);

    // start, send, stop.
    let started = server.ok("start_agent", json!({"agent_id": agent_id}));
    assert_eq!(started["agent"]["state"], "READY");
    assert_eq!(
        server
            .core
            .api()
            .get_agent(&AgentId::from_string(agent_id))
            .unwrap()
            .state()
            .as_str(),
        "READY"
    );
    let sent = server.ok(
        "send_message",
        json!({"agent_id": agent_id, "message": "review it"}),
    );
    assert_eq!(sent, json!({"agent_id": agent_id, "delivered": true}));
    assert_eq!(server.fake.sessions()[0].inputs(), ["review it"]);

    let stopped = server.ok("stop_agent", json!({"agent_id": agent_id}));
    assert_eq!(stopped["agent"]["state"], "STOPPED");
    let again = server.ok("stop_agent", json!({"agent_id": agent_id}));
    assert_eq!(
        again["agent"]["state"], "STOPPED",
        "stopping twice is not an error"
    );
    assert_eq!(server.fake.running(), 0);
}

#[test]
fn a_failed_use_case_is_a_structured_error_of_the_right_kind() {
    let server = Server::start();
    let project_id = server.project_id();
    let agent_id = server.create_agent(&project_id, "Worker");

    let missing = server.fails("get_agent_status", json!({"agent_id": "no-such-agent"}));
    assert_eq!(missing["kind"], "not_found");
    assert_eq!(missing["code"], "agent.not_found");
    assert_eq!(missing["agent_id"], "no-such-agent");
    assert!(
        missing["message"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert!(
        missing["correlation_id"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );
    assert!(missing.get("cause").is_none() && missing.get("source").is_none());
    assert_eq!(
        server.fails("start_agent", json!({"agent_id": "no-such-agent"}))["kind"],
        "not_found"
    );

    let project = server.fails(
        "create_agent",
        json!({"display_name": "x", "project_id": "no-such-project", "runtime_id": RUNTIME}),
    );
    assert_eq!(project["kind"], "not_found");
    assert_eq!(project["code"], "project.not_found");
    assert!(project.get("agent_id").is_none());
    let runtime = server.fails(
        "create_agent",
        json!({"display_name": "x", "project_id": project_id, "runtime_id": "nothing"}),
    );
    assert_eq!(runtime["kind"], "not_found");
    assert_eq!(runtime["code"], "agent.runtime_not_registered");
    let name = server.fails(
        "create_agent",
        json!({"display_name": "", "project_id": project_id, "runtime_id": RUNTIME}),
    );
    assert_eq!(name["kind"], "invalid_argument");
    assert!(name["remediation"].is_string() || name["remediation"].is_null());

    // A message to an agent that is not READY.
    let not_ready = server.fails(
        "send_message",
        json!({"agent_id": agent_id, "message": "hi"}),
    );
    assert_eq!(not_ready["kind"], "state_conflict");
    assert_eq!(not_ready["agent_id"], agent_id.as_str());
    server.ok("start_agent", json!({"agent_id": agent_id}));
    let blank = server.fails(
        "send_message",
        json!({"agent_id": agent_id, "message": "   "}),
    );
    assert_eq!(blank["kind"], "invalid_argument");
    // Starting what is running changes nothing, which is why the tool is idempotent.
    let running = server.ok("start_agent", json!({"agent_id": agent_id}));
    assert_eq!(running["agent"]["state"], "READY");
    server.ok("stop_agent", json!({"agent_id": agent_id}));
    let stopped = server.fails(
        "send_message",
        json!({"agent_id": agent_id, "message": "hi"}),
    );
    assert_eq!(stopped["kind"], "state_conflict");
}

#[test]
fn poll_agent_events_follows_a_cursor() {
    let server = Server::start();
    let project_id = server.project_id();
    let agent_id = server.create_agent(&project_id, "Worker");
    server.ok("start_agent", json!({"agent_id": agent_id}));
    server.ok("stop_agent", json!({"agent_id": agent_id}));

    let all = server.ok("poll_agent_events", json!({}));
    let events = all["events"].as_array().unwrap();
    let steps: Vec<(String, Option<&str>)> = events
        .iter()
        .map(|event| {
            (
                event["type"].as_str().unwrap().to_owned(),
                event["to"].as_str(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("agent.created".to_owned(), None),
            ("agent.state_changed".to_owned(), Some("STARTING")),
            ("agent.state_changed".to_owned(), Some("READY")),
            ("agent.state_changed".to_owned(), Some("STOPPING")),
            ("agent.state_changed".to_owned(), Some("STOPPED")),
        ]
    );
    assert_eq!(all["dropped"], 0);
    let seqs: Vec<u64> = events
        .iter()
        .map(|event| event["seq"].as_u64().unwrap())
        .collect();
    // Numbered from the start of this run of Cortex, consecutively.
    assert!(seqs[0] > 1_000_000_000_000_000, "{seqs:?}");
    assert_eq!(seqs, (seqs[0]..seqs[0] + 5).collect::<Vec<_>>());
    assert_eq!(all["next_after"], seqs[4]);
    assert!(
        events
            .iter()
            .all(|event| event["agent_id"] == agent_id.as_str())
    );
    assert!(
        events
            .iter()
            .all(|event| event["at"].as_str().is_some_and(|at| at.ends_with('Z')))
    );
    assert_eq!(events[0].get("from"), None);
    assert_eq!(events[1]["from"], "CREATED");
    assert!(
        events[1]["reason"]
            .as_str()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(events[1].get("failure_code"), None);

    // Nothing new after the last event.
    let quiet = server.ok("poll_agent_events", json!({"after": seqs[4]}));
    assert_eq!(quiet["events"], json!([]));
    assert_eq!(quiet["dropped"], 0);

    // The next event is the only one after the cursor.
    let second = server.create_agent(&project_id, "Second");
    let next = server.ok("poll_agent_events", json!({"after": all["next_after"]}));
    assert_eq!(next["events"].as_array().unwrap().len(), 1);
    assert_eq!(next["events"][0]["seq"], seqs[4] + 1);
    assert_eq!(next["events"][0]["type"], "agent.created");
    assert_eq!(next["events"][0]["agent_id"], second.as_str());
    assert_eq!(next["next_after"], seqs[4] + 1);

    // A cursor from another run counts as none.
    let stale = server.ok("poll_agent_events", json!({"after": 1_000_000}));
    assert_eq!(stale["dropped"], 0);
    assert_eq!(stale["events"].as_array().unwrap().len(), 6);

    // The failure of a start reaches the feed with its code.
    server
        .fake
        .set_start(cortex_domain::testing::FakeStart::FailToLaunch);
    let failing = server.create_agent(&project_id, "Failing");
    let failed = server.fails("start_agent", json!({"agent_id": failing}));
    assert_eq!(failed["kind"], "runtime_error");
    assert_eq!(failed["code"], "runtime.not_installed");
    assert_eq!(failed["agent_id"], failing.as_str());
    let status = server.ok("get_agent_status", json!({"agent_id": failing}));
    assert_eq!(status["agent"]["state"], "FAILED");
    assert_eq!(
        status["agent"]["last_failure"]["code"],
        "runtime.not_installed"
    );
    let polled = server.ok("poll_agent_events", json!({"after": seqs[4] + 1}));
    let last = polled["events"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["to"], "FAILED");
    assert_eq!(last["failure_code"], "runtime.not_installed");
}

// ------------------------------------------------------------ concurrency --

#[test]
fn idle_and_slow_connections_do_not_delay_other_requests() {
    let server = Server::start();
    let _idle = connect(server.port);
    let mut half = connect(server.port);
    half.write_all(b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1")
        .unwrap();
    let mut unfinished_body = connect(server.port);
    let request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .length(Length::Explicit("500".to_owned()))
        .bytes();
    unfinished_body.write_all(&request).unwrap();

    let started = Instant::now();
    for _ in 0..5 {
        assert_eq!(server.ok("list_agents", json!({})), json!({"agents": []}));
    }

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}

/// A process started while a request is open (a runtime, a verification)
/// must not hold the connection open past its response.
#[cfg(windows)]
#[test]
fn a_process_started_during_a_request_does_not_hold_its_connection_open() {
    use std::process::{Command, Stdio};

    let server = Server::start();
    let request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .bytes();
    let mut stream = connect(server.port);
    stream.write_all(&request[..10]).unwrap();
    // Time to accept and register the connection; too little only lets the
    // test pass, never fail.
    thread::sleep(Duration::from_millis(300));
    // With piped stdio Windows hands the child every inheritable handle.
    let mut child = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    stream.write_all(&request[10..]).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();

    let mut raw = Vec::new();
    let read = stream.read_to_end(&mut raw);
    let _ = child.kill();
    let _ = child.wait();

    read.expect("the response ends the connection while the child runs");
    assert_eq!(parse_reply(&raw).status, 200);
}

#[test]
fn concurrent_calls_all_succeed() {
    let server = Server::start();
    let project_id = server.project_id();
    server.create_agent(&project_id, "Worker");

    thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    for _ in 0..5 {
                        let listed = server.ok("list_agents", json!({}));
                        assert_eq!(listed["agents"].as_array().unwrap().len(), 1);
                    }
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
    });
}

#[test]
fn idle_sockets_without_a_credential_cannot_keep_a_client_out() {
    let server = Server::start();
    let mut idle: Vec<TcpStream> = (0..32).map(|_| connect(server.port)).collect();
    // Let the server register them all.
    thread::sleep(Duration::from_millis(200));

    let started = Instant::now();
    let reply = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .send(server.port);

    assert_eq!(reply.status, 200, "the oldest idle socket gave its slot up");
    assert!(started.elapsed() < Duration::from_secs(2));
    assert_closed_by_the_server(&mut idle[0]);
}

#[test]
fn the_33rd_connection_is_told_to_come_back_once_32_authenticated_calls_hold_the_slots() {
    let server = Server::start();
    // Authenticated requests whose body never arrives keep their slot.
    let request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .length(Length::Explicit("500".to_owned()))
        .bytes();
    let held: Vec<TcpStream> = (0..32)
        .map(|_| {
            let mut stream = connect(server.port);
            stream.write_all(&request).unwrap();
            stream
        })
        .collect();
    thread::sleep(Duration::from_millis(300));

    let refused = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .send(server.port);

    assert_eq!(refused.status, 503);
    assert_eq!(refused.error()["code"], "mcp.too_many_connections");
    assert_eq!(refused.header("retry-after"), Some("1"));

    drop(held);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let reply = server
            .authorized()
            .json(&rpc_request("ping", json!({})))
            .send(server.port);
        if reply.status == 200 {
            break;
        }
        assert!(Instant::now() < deadline, "the slots were not released");
        thread::sleep(Duration::from_millis(50));
    }
}

// --------------------------------------------------------------- shutdown --

/// Reads until the server closes the connection; fails if it stays open.
fn assert_closed_by_the_server(stream: &mut TcpStream) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut buffer = [0_u8; 64];
    match stream.read(&mut buffer) {
        Ok(0) => {}
        Err(error) if !matches!(error.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {}
        other => panic!("the connection was left open: {other:?}"),
    }
}

#[test]
fn shutdown_closes_idle_connections_and_waits_for_every_thread() {
    let server = Server::start();
    let mut idle = connect(server.port);
    let mut half = connect(server.port);
    half.write_all(b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1")
        .unwrap();
    let mut unfinished_body = connect(server.port);
    let request = server
        .authorized()
        .json(&rpc_request("ping", json!({})))
        .length(Length::Explicit("500".to_owned()))
        .bytes();
    unfinished_body.write_all(&request).unwrap();
    // Let the server read what was sent, so the threads are in the middle of it.
    thread::sleep(Duration::from_millis(200));

    let started = Instant::now();
    server.core.shutdown().unwrap();

    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert_closed_by_the_server(&mut idle);
    assert_closed_by_the_server(&mut half);
    assert_closed_by_the_server(&mut unfinished_body);
    assert_eq!(server.setup.logged("mcp.stopped").len(), 1);
    assert!(server.setup.logged("mcp.shutdown_incomplete").is_empty());
}

#[test]
fn shutdown_does_not_wait_for_the_client_of_a_call_in_flight() {
    let setup = Setup::new();
    setup.configure(json!({"port": 0}));
    let fake = Arc::new(FakeRuntime::new(RUNTIME));
    fake.set_stop_delay(Duration::from_millis(1500));
    let core = setup.boot(&fake);
    let port: u16 = core
        .mcp_endpoint()
        .unwrap()
        .rsplit(':')
        .next()
        .unwrap()
        .trim_end_matches("/mcp")
        .parse()
        .unwrap();
    let token = setup.user_token(&core);
    let project = core
        .api()
        .create_project("Demo", &setup.project_dir())
        .unwrap();
    let agent = core
        .api()
        .create_agent(cortex_application::CreateAgentRequest {
            display_name: "Slow to stop".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: Default::default(),
            interaction: cortex_application::InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    core.api().start_agent(agent.agent_id()).unwrap();
    let body = rpc_request(
        "tools/call",
        json!({"name": "stop_agent", "arguments": {"agent_id": agent.agent_id().as_str()}}),
    );

    thread::scope(|scope| {
        let client = scope.spawn(|| {
            let mut stream = connect(port);
            let request = Request::post(port).bearer(&token).json(&body).bytes();
            stream.write_all(&request).unwrap();
            let mut raw = Vec::new();
            // The connection is closed under the call: no complete answer.
            let _ = stream.read_to_end(&mut raw);
            raw
        });
        // The call is in the runtime's stop now.
        let deadline = Instant::now() + Duration::from_secs(10);
        while fake.sessions()[0].stops() == 0 {
            assert!(
                Instant::now() < deadline,
                "the call never reached the runtime"
            );
            thread::sleep(Duration::from_millis(10));
        }

        let started = Instant::now();
        core.shutdown().unwrap();

        assert!(
            started.elapsed() < Duration::from_secs(8),
            "{:?}",
            started.elapsed()
        );
        let answer = client.join().unwrap();
        assert!(
            answer.is_empty(),
            "the connection was closed before the answer"
        );
    });

    assert_eq!(fake.running(), 0);
    assert_eq!(setup.logged("mcp.stopped").len(), 1);
    assert!(setup.logged("mcp.shutdown_incomplete").is_empty());
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
}

#[test]
fn shutdown_is_idempotent_with_the_server_running() {
    let server = Server::start();

    thread::scope(|scope| {
        let first = scope.spawn(|| server.core.shutdown());
        let second = scope.spawn(|| server.core.shutdown());
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
    });
    server.core.shutdown().unwrap();

    assert_eq!(server.setup.logged("mcp.stopped").len(), 1);
}

#[test]
fn interrupt_agent_is_unsupported_without_the_capability_and_interrupts_with_it() {
    let server = Server::start();
    let project_id = server.project_id();
    let plain = server.create_agent(&project_id, "Plain");
    server.ok("start_agent", json!({"agent_id": plain}));

    let unsupported = server.fails("interrupt_agent", json!({"agent_id": plain}));

    assert_eq!(unsupported["kind"], "unsupported");
    assert_eq!(unsupported["code"], "runtime.capability_missing");
    assert!(unsupported["remediation"].as_str().is_some());
    assert_eq!(
        server.fake.sessions()[0].stops(),
        0,
        "nothing was simulated"
    );

    let created = server.ok(
        "create_agent",
        json!({"display_name": "Worker", "project_id": project_id, "runtime_id": TURN_RUNTIME}),
    );
    let worker = created["agent"]["agent_id"].as_str().unwrap().to_owned();
    server.ok("start_agent", json!({"agent_id": worker}));
    server.turns.sessions()[0].set_turns(FakeTurns::Hold);
    server.ok(
        "send_message",
        json!({"agent_id": worker, "message": "long work"}),
    );

    let interrupted = server.ok("interrupt_agent", json!({"agent_id": worker}));

    assert_eq!(interrupted["interrupted"], true);
    assert_eq!(interrupted["agent"]["state"], "READY");
    let polled = server.ok("poll_agent_events", json!({}));
    let turn_ends: Vec<&Value> = polled["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event["agent_id"] == worker.as_str())
        .filter(|event| event["type"] == "session.turn_failed")
        .collect();
    assert_eq!(turn_ends.len(), 1, "{polled}");
    assert_eq!(turn_ends[0]["cause"], "interrupted");
    assert!(server.turns.running() == 1, "the session is still up");
}

#[test]
fn list_accounts_is_empty_until_the_user_adds_one() {
    let server = Server::start();

    let listed = server.ok("list_accounts", json!({}));

    assert_eq!(listed["accounts"], json!([]));
    assert_eq!(listed["auto_switch"], true);
}

#[test]
fn list_runtimes_shows_what_each_runtime_declares_and_its_health() {
    let server = Server::start();

    let listed = server.ok("list_runtimes", json!({}));

    let runtimes = listed["runtimes"].as_array().unwrap();
    let ids: Vec<&str> = runtimes
        .iter()
        .map(|runtime| runtime["runtime_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, [RUNTIME, TURN_RUNTIME]);
    let turns = &runtimes[1];
    assert_eq!(
        turns["capabilities"],
        json!([
            "interrupt",
            "streaming",
            "turn_completion",
            "context_handoff"
        ])
    );
    assert_eq!(turns["capability_state"], "declared");
    assert_eq!(turns["process_strategy"], "persistent");
    assert_eq!(turns["display_name"], format!("Fake {TURN_RUNTIME}"));
    assert!(
        ["unknown", "available"].contains(&turns["health"]["state"].as_str().unwrap()),
        "{turns}"
    );
    assert_eq!(turns["model"]["selectable"], true);
}
