//! Skills through the real composition root (TODO S10, ADR 0014): folders on
//! disk, the approvals in `skills.json`, the effective set handed to a runtime
//! that declares `skills`, and the read-only `list_skills` tool over real HTTP
//! on the loopback interface.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cortex_application::{CreateAgentRequest, InteractionMode, SkillDecision, SkillId};
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::{Value, json};

const RUNTIME: &str = "skills-runtime";
const PATIENCE: Duration = Duration::from_secs(20);

struct Booted {
    core: RunningCore,
    runtime: Arc<FakeRuntime>,
    port: u16,
    token: String,
}

fn boot(data_dir: &Path) -> Booted {
    let runtime = Arc::new(FakeRuntime::taking_skills(RUNTIME));
    let runtimes: Vec<Arc<dyn AgentRuntime>> = vec![Arc::clone(&runtime) as _];
    let core = start_with(
        BootOptions {
            data_dir: Some(data_dir.to_path_buf()),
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
    Booted {
        core,
        runtime,
        port,
        token,
    }
}

impl Booted {
    fn rpc(&self, token: &str, method: &str, params: Value) -> Value {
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
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = String::new();
        stream.read_to_string(&mut raw).unwrap();
        let (head, body) = raw.split_once("\r\n\r\n").expect("a complete response");
        assert!(head.starts_with("HTTP/1.1 200"), "{head}\n{body}");
        let response: Value = serde_json::from_str(body).unwrap();
        assert!(response.get("error").is_none(), "{response}");
        response["result"].clone()
    }

    /// `list_skills` as `token`, which must succeed.
    fn list_skills(&self, token: &str, arguments: Value) -> Value {
        let result = self.rpc(
            token,
            "tools/call",
            json!({"name": "list_skills", "arguments": arguments}),
        );
        assert_eq!(result["isError"], false, "{result}");
        result["structuredContent"].clone()
    }
}

fn write_skill(dir: &Path, folder: &str, scope: Value, content: &str) -> PathBuf {
    let folder = dir.join(folder);
    fs::create_dir_all(&folder).unwrap();
    fs::write(
        folder.join("skill.json"),
        json!({
            "name": "review",
            "version": "1.0.0",
            "description": "Review checklist",
            "scope": scope,
        })
        .to_string(),
    )
    .unwrap();
    fs::write(folder.join("SKILL.md"), content).unwrap();
    folder.join("SKILL.md")
}

fn delivered(runtime: &FakeRuntime, start: usize) -> Vec<(String, PathBuf)> {
    runtime.skills()[start]
        .iter()
        .map(|skill| (skill.name.clone(), skill.content_path.clone()))
        .collect()
}

fn states(listed: &Value) -> Vec<(String, String)> {
    listed["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|skill| {
            (
                skill["skill_id"].as_str().unwrap().to_owned(),
                skill["state"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn skills_on_disk_reach_the_runtime_only_once_enabled_and_the_decisions_survive_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("config.json"),
        json!({"schema_version": 1, "mcp": {"port": 0}}).to_string(),
    )
    .unwrap();
    let project_dir = root.path().join("My Project");
    let global_review = write_skill(
        &data_dir.join("skills"),
        "review",
        json!("global"),
        "# Global review",
    );
    let style = write_skill(
        &data_dir.join("skills"),
        "style",
        json!("global"),
        "# Style",
    );
    fs::write(
        style.with_file_name("skill.json"),
        json!({"name": "style", "version": "2.0.0", "description": "Style", "scope": "global"})
            .to_string(),
    )
    .unwrap();
    fs::create_dir_all(data_dir.join("skills").join("broken")).unwrap();
    fs::write(
        data_dir.join("skills").join("broken").join("skill.json"),
        "{ not json",
    )
    .unwrap();
    let project_review = write_skill(
        &project_dir.join(".cortex").join("skills"),
        "review",
        json!("project"),
        "# Project review",
    );

    let booted = boot(&data_dir);
    let api = booted.core.api();
    let project = api.create_project("Demo", &project_dir).unwrap();
    let agent = api
        .create_agent(CreateAgentRequest {
            display_name: "Reviewer".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: RUNTIME.to_owned(),
            config: Default::default(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    let project_skill = format!("project/{}/review", project.project_id());

    let found = booted.list_skills(&booted.token, json!({}));
    assert_eq!(
        states(&found),
        [
            ("global/review".to_owned(), "disabled".to_owned()),
            ("global/style".to_owned(), "disabled".to_owned()),
            (project_skill.clone(), "disabled".to_owned()),
        ]
    );
    assert_eq!(found["invalid"][0]["skill_id"], "global/broken");
    assert!(found.get("effective").is_none());

    for skill in api.list_skills(None).unwrap().skills {
        let definition = skill.definition;
        api.set_skill_enabled(
            definition.skill_id(),
            SkillDecision::Enable {
                fingerprint: definition.fingerprint().to_owned(),
            },
        )
        .unwrap();
    }
    let listed = booted.list_skills(
        &booted.token,
        json!({"agent_id": agent.agent_id().as_str()}),
    );
    assert_eq!(listed["conflicts"][0]["kind"], "override");
    assert_eq!(listed["conflicts"][0]["name"], "review");
    let effective: Vec<(&str, &str)> = listed["effective"]["skills"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["skill_id"].as_str().unwrap(),
                entry["status"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        effective,
        [
            (project_skill.as_str(), "delivered"),
            ("global/review", "overridden"),
            ("global/style", "delivered"),
        ]
    );

    api.start_agent(agent.agent_id()).unwrap();
    api.set_skill_enabled(
        &SkillId::from_string("global/style"),
        SkillDecision::Disable,
    )
    .unwrap();
    api.restart_agent(agent.agent_id()).unwrap();

    assert_eq!(
        delivered(&booted.runtime, 0),
        [
            ("review".to_owned(), project_review.clone()),
            ("style".to_owned(), style.clone()),
        ]
    );
    assert_eq!(
        delivered(&booted.runtime, 1),
        [("review".to_owned(), project_review.clone())]
    );
    let agent_token = booted.runtime.environments()[1]
        .iter()
        .find(|(name, _)| name == "CORTEX_MCP_TOKEN")
        .map(|(_, value)| value.clone())
        .expect("the session has an MCP credential");
    let as_agent = booted.list_skills(&agent_token, json!({}));
    assert_eq!(as_agent["skills"].as_array().unwrap().len(), 3);
    let tools = booted.rpc(&booted.token, "tools/list", json!({}));
    let skill_tools: Vec<&str> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .filter(|name| name.contains("skill"))
        .collect();
    assert_eq!(skill_tools, ["list_skills"], "no tool changes a skill");

    fs::write(&project_review, "# Project review, edited").unwrap();
    api.stop_agent(agent.agent_id()).unwrap();
    booted.core.shutdown().unwrap();

    let rebooted = boot(&data_dir);
    let after = rebooted.list_skills(&rebooted.token, json!({}));
    assert_eq!(
        states(&after),
        [
            ("global/review".to_owned(), "enabled".to_owned()),
            ("global/style".to_owned(), "disabled".to_owned()),
            (project_skill.clone(), "changed".to_owned()),
        ]
    );
    assert_eq!(after["skills"][2]["approved_version"], "1.0.0");
    rebooted.core.api().start_agent(agent.agent_id()).unwrap();
    assert_eq!(
        delivered(&rebooted.runtime, 0),
        [("review".to_owned(), global_review)],
        "the changed project skill is held back, so the global one is used"
    );
    let stored: Value =
        serde_json::from_str(&fs::read_to_string(data_dir.join("skills.json")).unwrap()).unwrap();
    assert_eq!(stored["schema_version"], 1);
    rebooted.core.shutdown().unwrap();
}
