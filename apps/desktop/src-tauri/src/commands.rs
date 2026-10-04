//! Tauri commands of ADR 0004 §"Contrato IPC". Each one is a Cortex API call
//! plus the conversion of its result into a DTO: no business rules here, and
//! no logging either, since the API already logs a failure at its boundary.

use std::collections::BTreeMap;
use std::path::Path;

use cortex_application::{Agent, AgentId, CortexApi, CortexError, CreateAgentRequest, ProjectId};
use serde::Deserialize;
use tauri::State;

use crate::dto::{AgentDto, CoreStatusDto, ErrorDto, OutputSliceDto, ProjectDto};
use crate::state::CoreState;

#[derive(Debug, Deserialize)]
pub struct NewProject {
    name: String,
    root_path: String,
}

#[derive(Debug, Deserialize)]
pub struct NewAgent {
    display_name: String,
    project_id: String,
    runtime_id: String,
    config: BTreeMap<String, String>,
}

/// Never fails, with or without a Core. It returns a `Result` only because
/// Tauri requires it of an async command that borrows the state.
#[tauri::command]
pub async fn core_status(state: State<'_, CoreState>) -> Result<CoreStatusDto, ErrorDto> {
    Ok(state.status())
}

#[tauri::command]
pub async fn list_projects(state: State<'_, CoreState>) -> Result<Vec<ProjectDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_projects()
                .map(|projects| projects.iter().map(ProjectDto::from).collect())
        })
        .await
}

#[tauri::command]
pub async fn create_project(
    state: State<'_, CoreState>,
    request: NewProject,
) -> Result<ProjectDto, ErrorDto> {
    state
        .call(move |api| {
            api.create_project(&request.name, Path::new(&request.root_path))
                .map(|project| ProjectDto::from(&project))
        })
        .await
}

#[tauri::command]
pub async fn list_agents(state: State<'_, CoreState>) -> Result<Vec<AgentDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_agents()
                .map(|agents| agents.iter().map(AgentDto::from).collect())
        })
        .await
}

#[tauri::command]
pub async fn get_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::get_agent).await
}

#[tauri::command]
pub async fn create_agent(
    state: State<'_, CoreState>,
    request: NewAgent,
) -> Result<AgentDto, ErrorDto> {
    state
        .call(move |api| {
            api.create_agent(CreateAgentRequest {
                display_name: request.display_name,
                project_id: ProjectId::from_string(request.project_id),
                runtime_id: request.runtime_id,
                config: request.config,
            })
            .map(|agent| AgentDto::from(&agent))
        })
        .await
}

/// Returns only once the Agent is `READY` or the start failed (up to 60 s).
#[tauri::command]
pub async fn start_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::start_agent).await
}

#[tauri::command]
pub async fn stop_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::stop_agent).await
}

#[tauri::command]
pub async fn send_to_agent(
    state: State<'_, CoreState>,
    agent_id: String,
    input: String,
) -> Result<(), ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| api.send_to_agent(&agent_id, &input))
        .await
}

#[tauri::command]
pub async fn agent_output(
    state: State<'_, CoreState>,
    agent_id: String,
    after: Option<u64>,
) -> Result<OutputSliceDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| {
            api.agent_output(&agent_id, after)
                .map(|slice| OutputSliceDto::from(&slice))
        })
        .await
}

/// The commands that take an Agent id and answer with its new snapshot.
async fn agent_call(
    state: &CoreState,
    agent_id: String,
    call: fn(&CortexApi, &AgentId) -> Result<Agent, CortexError>,
) -> Result<AgentDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| call(api, &agent_id).map(|agent| AgentDto::from(&agent)))
        .await
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use cortex_bootstrap::BootOptions;
    use serde_json::{Value, json};
    use tauri::async_runtime::block_on;
    use tauri::{Listener, Manager};

    use super::*;
    use crate::dto::ErrorCategoryDto;
    use crate::events::EVENT_NAME;
    use crate::test_support::Harness;

    /// A Harness whose `claude-code` executable is a path that does not exist.
    fn without_claude_code() -> Harness {
        Harness::start_with_config(|root| {
            let missing = root.join("No Such Dir").join("claude.exe");
            Some(json!({
                "schema_version": 1,
                "runtimes": {"claude-code": {"executable": missing}}
            }))
        })
    }

    fn new_project(harness: &Harness) -> ProjectDto {
        let request = NewProject {
            name: "Demo".to_owned(),
            root_path: harness.project_dir().to_string_lossy().into_owned(),
        };
        block_on(create_project(harness.state(), request)).unwrap()
    }

    fn new_agent(
        harness: &Harness,
        project: &ProjectDto,
        runtime_id: &str,
        config: &[(&str, &str)],
    ) -> Result<AgentDto, ErrorDto> {
        let request = NewAgent {
            display_name: "Reviewer".to_owned(),
            project_id: project.project_id.clone(),
            runtime_id: runtime_id.to_owned(),
            config: config
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        };
        block_on(create_agent(harness.state(), request))
    }

    /// `2026-10-03T21:05:09.042Z`: the only shape the Domain produces.
    fn is_rfc3339(text: &str) -> bool {
        let bytes = text.as_bytes();
        bytes.len() == 24
            && bytes.iter().enumerate().all(|(index, byte)| match index {
                4 | 7 => *byte == b'-',
                10 => *byte == b'T',
                13 | 16 => *byte == b':',
                19 => *byte == b'.',
                23 => *byte == b'Z',
                _ => byte.is_ascii_digit(),
            })
    }

    /// The JSON the UI receives is the contract of ADR 0004: it must not
    /// change with the Domain's own representation.
    #[test]
    fn project_and_agent_serialize_as_the_adr_contract() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[("model", "sonnet")]).unwrap();

        assert!(is_rfc3339(&project.created_at), "{}", project.created_at);
        assert_eq!(
            serde_json::to_value(&project).unwrap(),
            json!({
                "project_id": project.project_id,
                "name": "Demo",
                "root_path": harness.project_dir().to_string_lossy(),
                "created_at": project.created_at,
            })
        );
        assert!(is_rfc3339(&agent.created_at), "{}", agent.created_at);
        assert!(is_rfc3339(&agent.updated_at), "{}", agent.updated_at);
        let expected = json!({
            "agent_id": agent.agent_id,
            "display_name": "Reviewer",
            "project_id": project.project_id,
            "runtime_id": "claude-code",
            "config": {"model": "sonnet"},
            "state": "CREATED",
            "created_at": agent.created_at,
            "updated_at": agent.updated_at,
            "last_failure": null,
        });
        assert_eq!(serde_json::to_value(&agent).unwrap(), expected);
        let listed = block_on(list_agents(harness.state())).unwrap();
        assert_eq!(serde_json::to_value(&listed).unwrap(), json!([expected]));
        let fetched = block_on(get_agent(harness.state(), agent.agent_id.clone())).unwrap();
        assert_eq!(serde_json::to_value(&fetched).unwrap(), expected);
    }

    #[test]
    fn a_project_root_that_does_not_exist_is_a_user_error_with_a_remediation() {
        let harness = Harness::start();
        let request = NewProject {
            name: "Demo".to_owned(),
            root_path: harness.missing_dir().to_string_lossy().into_owned(),
        };

        let error = block_on(create_project(harness.state(), request)).unwrap_err();

        assert_eq!(error.code, "project.invalid_root");
        assert_eq!(error.category, ErrorCategoryDto::User);
        assert!(error.remediation.is_some());
        assert!(!error.correlation_id.is_empty());
        let json = serde_json::to_value(&error).unwrap();
        let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "category",
                "causes",
                "code",
                "correlation_id",
                "message",
                "remediation"
            ]
        );
        assert!(block_on(list_projects(harness.state())).unwrap().is_empty());
    }

    #[test]
    fn an_unregistered_runtime_is_refused_and_creates_no_agent() {
        let harness = Harness::start();
        let project = new_project(&harness);

        let error = new_agent(&harness, &project, "no-such-runtime", &[]).unwrap_err();

        assert_eq!(error.code, "agent.runtime_not_registered");
        assert_eq!(error.category, ErrorCategoryDto::User);
        assert!(block_on(list_agents(harness.state())).unwrap().is_empty());
    }

    #[test]
    fn a_claude_code_that_is_not_installed_fails_the_start_and_the_agent_shows_why() {
        let harness = without_claude_code();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();

        let error = block_on(start_agent(harness.state(), agent.agent_id.clone())).unwrap_err();

        assert_eq!(error.code, "runtime.not_installed");
        assert!(error.remediation.is_some());
        let failed = block_on(get_agent(harness.state(), agent.agent_id)).unwrap();
        assert_eq!(failed.state, "FAILED");
        let failure = serde_json::to_value(&failed.last_failure).unwrap();
        assert_eq!(failure["code"], "runtime.not_installed");
        assert!(failure["message"].is_string());
        assert_eq!(failure.as_object().unwrap().len(), 2);
    }

    #[test]
    fn an_agent_without_a_session_has_no_output() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();

        let output = block_on(agent_output(harness.state(), agent.agent_id.clone(), None)).unwrap();
        let after = block_on(agent_output(harness.state(), agent.agent_id, Some(7))).unwrap();

        assert_eq!(
            serde_json::to_value(&output).unwrap(),
            json!({"lines": [], "dropped": 0})
        );
        assert!(after.lines.is_empty());
        let unknown = block_on(agent_output(harness.state(), "missing".to_owned(), None));
        assert_eq!(unknown.unwrap_err().code, "agent.not_found");
    }

    #[test]
    fn core_status_reports_the_phase_of_a_running_core() {
        let harness = Harness::start();

        let status = block_on(core_status(harness.state())).unwrap();

        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "phase": "READY",
                "startup_error": null,
            })
        );
    }

    /// A Core that did not start (here: the data directory is taken by
    /// another instance) still lets the window open and say why.
    #[test]
    fn without_a_core_every_command_but_core_status_rejects_with_the_startup_error() {
        let running = Harness::start();
        let startup_error = cortex_bootstrap::start(BootOptions {
            data_dir: Some(running.data_dir()),
        })
        .err()
        .expect("a second instance cannot take the data directory");
        let app = tauri::test::mock_app();
        app.manage(CoreState::unavailable(&startup_error));
        let state = || app.state::<CoreState>();

        let status = block_on(core_status(state())).unwrap();
        assert_eq!(status.phase, None);
        let reported = status.startup_error.unwrap();
        assert_eq!(reported.code, startup_error.code());
        assert_eq!(
            reported.correlation_id,
            startup_error.correlation_id().to_string()
        );

        let rejections = [
            block_on(list_projects(state())).map(drop),
            block_on(get_agent(state(), "a".to_owned())).map(drop),
            block_on(start_agent(state(), "a".to_owned())).map(drop),
            block_on(send_to_agent(state(), "a".to_owned(), "hi".to_owned())),
            block_on(agent_output(state(), "a".to_owned(), None)).map(drop),
        ];
        for rejection in rejections {
            let error = rejection.unwrap_err();
            assert_eq!(error.code, startup_error.code());
            assert_eq!(error.message, startup_error.message());
        }
    }

    /// The bridge emits `agent.created` and `agent.state_changed` as
    /// `CortexEventDto` on `cortex://event` and nothing else the Core publishes.
    #[test]
    fn the_bridge_emits_only_the_agent_events_of_the_adr() {
        let harness = without_claude_code();
        let (sender, receiver) = mpsc::channel();
        harness.app.listen(EVENT_NAME, move |event| {
            sender
                .send(serde_json::from_str::<Value>(event.payload()).unwrap())
                .unwrap();
        });
        harness.state().forward_events(harness.app.handle().clone());

        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        block_on(start_agent(harness.state(), agent.agent_id.clone())).unwrap_err();

        let events: Vec<Value> = receiver.try_iter().collect();
        let types: Vec<_> = events
            .iter()
            .map(|event| event["event_type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            [
                "agent.created",
                "agent.state_changed",
                "agent.state_changed"
            ]
        );
        let mut keys: Vec<_> = events[0].as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            ["correlation_id", "event_type", "payload", "timestamp"]
        );
        assert!(is_rfc3339(events[0]["timestamp"].as_str().unwrap()));
        assert_eq!(events[0]["payload"]["agent_id"], json!(agent.agent_id));
        let (starting, failed) = (&events[1]["payload"], &events[2]["payload"]);
        assert_eq!(
            (starting["from"].as_str(), starting["to"].as_str()),
            (Some("CREATED"), Some("STARTING"))
        );
        assert_eq!(
            (failed["from"].as_str(), failed["to"].as_str()),
            (Some("STARTING"), Some("FAILED"))
        );
        assert_eq!(failed["failure_code"], "runtime.not_installed");
    }
}
