//! The Message Bus (S09, ADR 0025) through the real composition root: agents
//! talk through the MCP tools with their own Session credentials, the real
//! Event Bus isolates a failing subscriber, and `messages.json` keeps the
//! order and the acks across a restart.

mod common;

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cortex_application::{Agent, CreateAgentRequest, Event, InteractionMode, Project};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::{Value, json};

const RUNTIME: &str = "turn-runtime";
const PATIENCE: Duration = Duration::from_secs(20);

/// A Core with the MCP server on an ephemeral port and one project.
struct Harness {
    root: tempfile::TempDir,
    data_dir: PathBuf,
    core: RunningCore,
    runtime: Arc<FakeRuntime>,
    port: u16,
    token: String,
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
        let runtime = Arc::new(FakeRuntime::with_turns(RUNTIME));
        let runtimes: Vec<Arc<dyn AgentRuntime>> = vec![Arc::clone(&runtime) as _];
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
        // Off until the user turns it on (SEC-002).
        core.api().set_local_token_enabled(true).unwrap();
        let token = core.api().reveal_local_token().unwrap().expose().to_owned();
        let project = core.api().list_projects().unwrap().remove(0);
        Self {
            root,
            data_dir,
            core,
            runtime,
            port,
            token,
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

    /// A started structured agent and the MCP credential of its Session.
    fn agent(&self, name: &str) -> (Agent, String) {
        let agent = self
            .core
            .api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: self.project.project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: Default::default(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        let agent = self.core.api().start_agent(agent.agent_id()).unwrap();
        let token = self
            .runtime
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

    fn bodies(&self, token: &str) -> Vec<String> {
        self.ok_as(token, "read_messages", json!({}))["messages"]
            .as_array()
            .unwrap()
            .iter()
            .map(|message| message["body"].as_str().unwrap().to_owned())
            .collect()
    }
}

#[test]
fn agents_talk_through_the_mcp_tools_with_their_own_credentials_only() {
    let harness = Harness::start();
    let (author, author_token) = harness.agent("Author");
    let (reviewer, reviewer_token) = harness.agent("Reviewer");
    let to_reviewer = |body: &str| {
        json!({
            "project_id": harness.project_id(),
            "to_agent_id": reviewer.agent_id().as_str(),
            "body": body,
        })
    };

    let mut first = to_reviewer("PR 7 is ready for review");
    first["dedupe_key"] = json!("pr-7");
    let posted = harness.ok_as(&author_token, "post_message", first.clone());
    let message = &posted["message"];
    assert_eq!(posted["duplicate"], false);
    assert_eq!(
        message["from"],
        json!({"kind": "agent", "agent_id": author.agent_id().as_str()})
    );
    assert_eq!(message["reader_agent_id"], reviewer.agent_id().as_str());
    assert_eq!(message["state"], "PENDING");
    assert_eq!(message["objective_id"], Value::Null);
    let repeated = harness.ok_as(&author_token, "post_message", first);
    assert_eq!(repeated["duplicate"], true);
    assert_eq!(repeated["message"], *message);

    // The bus lends no permission and refuses a malformed address.
    let mut lend = to_reviewer("cancel the other task");
    lend["kind"] = json!("request");
    lend["action"] = json!("cancel_task");
    let denied = harness.fails_as(&author_token, "post_message", lend);
    assert_eq!(denied["kind"], "authorization_error");
    assert_eq!(denied["code"], "permission.denied");
    let mut both = to_reviewer("twice addressed");
    both["to_execution_id"] = json!("an-execution");
    let invalid = harness.fails_as(&author_token, "post_message", both);
    assert_eq!(invalid["kind"], "invalid_argument");
    // Sending to the agent's own session stays the user's (ADR 0008).
    let send = harness.fails_as(
        &author_token,
        "send_message",
        json!({"agent_id": reviewer.agent_id().as_str(), "message": "do it now"}),
    );
    assert_eq!(send["code"], "permission.denied");

    assert_eq!(
        harness.bodies(&reviewer_token),
        ["PR 7 is ready for review"]
    );
    assert!(harness.bodies(&author_token).is_empty());
    let id = message["message_id"].clone();
    let not_mine = harness.fails_as(&author_token, "ack_message", json!({"message_id": id}));
    assert_eq!(not_mine["kind"], "not_found");
    let acked = harness.ok_as(&reviewer_token, "ack_message", json!({"message_id": id}));
    let again = harness.ok_as(&reviewer_token, "ack_message", json!({"message_id": id}));
    assert_eq!(acked["message"]["state"], "ACKED");
    assert_eq!(again, acked);
    assert!(harness.bodies(&reviewer_token).is_empty());

    let reply = harness.ok_as(
        &reviewer_token,
        "post_message",
        json!({
            "project_id": harness.project_id(),
            "to_agent_id": author.agent_id().as_str(),
            "kind": "response",
            "reply_to": id,
            "body": "Approved",
        }),
    );
    assert_eq!(
        reply["message"]["correlation_id"],
        message["correlation_id"]
    );
    assert_eq!(harness.bodies(&author_token), ["Approved"]);
    // The user reads every inbox.
    assert_eq!(harness.bodies(&harness.token.clone()), ["Approved"]);
    harness.core.shutdown().unwrap();
}

#[test]
fn a_failing_subscriber_neither_fails_a_post_nor_hides_it_from_the_others() {
    let harness = Harness::start();
    let (reader, _) = harness.agent("Reader");
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let failing =
        harness
            .core
            .api()
            .subscribe_events(Arc::new(|event: &Event| -> Result<(), CortexError> {
                Err(CortexError::new(
                    "test.subscriber_failed",
                    ErrorCategory::Internal,
                    "this subscriber always fails",
                    &event.correlation_id,
                ))
            }));
    let panicking =
        harness
            .core
            .api()
            .subscribe_events(Arc::new(|_: &Event| -> Result<(), CortexError> {
                panic!("this subscriber always panics")
            }));
    let recorder = {
        let seen = Arc::clone(&seen);
        harness.core.api().subscribe_events(Arc::new(
            move |event: &Event| -> Result<(), CortexError> {
                seen.lock().unwrap().push(event.event_type.to_owned());
                Ok(())
            },
        ))
    };

    let posted = harness.ok_as(
        &harness.token,
        "post_message",
        json!({
            "project_id": harness.project_id(),
            "to_agent_id": reader.agent_id().as_str(),
            "body": "hello",
        }),
    );

    assert_eq!(posted["message"]["state"], "PENDING");
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|kind| kind == "message.sent")
    );
    drop((failing, panicking, recorder));
    harness.core.shutdown().unwrap();
}

#[test]
fn the_order_and_the_acks_of_messages_survive_a_restart() {
    let harness = Harness::start();
    let (reader, reader_token) = harness.agent("Reader");
    let user = harness.token.clone();
    for body in ["first", "second", "third"] {
        harness.ok_as(
            &user,
            "post_message",
            json!({
                "project_id": harness.project_id(),
                "to_agent_id": reader.agent_id().as_str(),
                "body": body,
            }),
        );
    }
    let before = harness.ok_as(&reader_token, "read_messages", json!({}));
    let second = before["messages"][1]["message_id"].clone();
    let acked = harness.ok_as(&reader_token, "ack_message", json!({"message_id": second}));

    let harness = harness.restart();
    let user = harness.token.clone();
    let after = harness.ok_as(&user, "read_messages", json!({}));
    assert_eq!(after["messages"].as_array().unwrap().len(), 2);
    assert_eq!(after["messages"][0], before["messages"][0]);
    assert_eq!(after["messages"][1], before["messages"][2]);
    let first_sequence = after["messages"][0]["sequence"].as_u64().unwrap();
    let rest = harness.ok_as(&user, "read_messages", json!({"after": first_sequence}));
    assert_eq!(rest["messages"][0]["body"], "third");
    // The ack is kept: acking again changes nothing.
    assert_eq!(
        harness.ok_as(&user, "ack_message", json!({"message_id": second})),
        acked
    );
    let stored: Value =
        serde_json::from_str(&fs::read_to_string(harness.data_dir.join("messages.json")).unwrap())
            .unwrap();
    assert_eq!(stored["schema_version"], 1);
    assert_eq!(stored["next_sequence"], 4);
    harness.core.shutdown().unwrap();
}

#[test]
fn agents_share_a_topic_about_a_task_and_ask_the_coordinator_through_the_mcp_tools() {
    let harness = Harness::start();
    let (worker, worker_token) = harness.agent("Worker");
    let (helper, helper_token) = harness.agent("Helper");
    let user = harness.token.clone();
    let created = harness.ok_as(
        &user,
        "create_objective",
        json!({
            "project_id": harness.project_id(),
            "title": "Parser",
            "tasks": [{"key": "a", "title": "Task a", "description": "Do a."}],
        }),
    );
    let task_id = created["objective"]["tasks"][0]["task_id"].clone();

    // The sender comes from the credential: a forged `from` is an unknown argument.
    let mut finding = json!({
        "to_agent_id": helper.agent_id().as_str(),
        "topic": "finding",
        "task_id": task_id,
        "body": "the grammar is in docs/grammar.md",
    });
    let posted = harness.ok_as(&worker_token, "post_message", finding.clone());
    assert_eq!(posted["message"]["topic"], "finding");
    assert_eq!(posted["message"]["task_id"], task_id);
    assert_eq!(
        posted["message"]["from"],
        json!({"kind": "agent", "agent_id": worker.agent_id().as_str()})
    );
    finding["from"] = json!({"kind": "agent", "agent_id": helper.agent_id().as_str()});
    let forged = harness.fails_as(&worker_token, "post_message", finding);
    assert_eq!(forged["kind"], "invalid_argument");

    let read = harness.ok_as(&helper_token, "read_messages", json!({}));
    let message = &read["messages"][0];
    assert_eq!(message["topic"], "finding");
    assert_eq!(message["task_id"], task_id);
    assert_eq!(read["messages"].as_array().unwrap().len(), 1);

    // A help request must be a request, and a task must exist in the channel.
    let wrong_kind = harness.fails_as(
        &worker_token,
        "post_message",
        json!({"to_agent_id": helper.agent_id().as_str(), "topic": "help", "body": "?"}),
    );
    assert_eq!(wrong_kind["code"], "message.invalid_topic");
    let no_task = harness.fails_as(
        &worker_token,
        "post_message",
        json!({"to_agent_id": helper.agent_id().as_str(), "task_id": "nope", "body": "?"}),
    );
    assert_eq!(no_task["code"], "task.not_found");

    // Without an orchestrator in the project there is no coordinator to ask.
    let blocked = harness.fails_as(
        &worker_token,
        "post_message",
        json!({"to_coordinator": true, "topic": "blocker", "task_id": task_id, "body": "stuck"}),
    );
    assert_eq!(blocked["code"], "message.no_coordinator");
    assert_eq!(blocked["kind"], "state_conflict");
    let both = harness.fails_as(
        &worker_token,
        "post_message",
        json!({"to_coordinator": true, "to_agent_id": helper.agent_id().as_str(), "body": "x"}),
    );
    assert_eq!(both["kind"], "invalid_argument");
    harness.core.shutdown().unwrap();
}
