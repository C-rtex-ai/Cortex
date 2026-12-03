//! Tauri commands of ADR 0004 §"Contrato IPC". Each one is a Cortex API call
//! plus the conversion of its result into a DTO: no business rules here, and
//! no logging either, since the API already logs a failure at its boundary.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use cortex_application::GitHubPage;
use cortex_application::Provider;
use cortex_application::{AccountSettings, CliAccountsView, CoreSettings};
use cortex_application::{
    Agent, AgentId, AgentRole, AuthorizationDecision, CortexApi, CortexError, CreateAgentRequest,
    CreateObjectiveRequest, CreateTaskRequest, ExecutionId, InstructionChoice, InteractionMode,
    ObjectiveId, PausePolicy, PlanInput, ProjectId, ProposalFilter, ProposalId, SessionId,
    SkillDecision, SkillId, TaskId, UpdateAgentRequest,
};
use cortex_bootstrap::{AppPreferences, OnboardingChange, OnboardingView};
use serde::Deserialize;
use tauri::{AppHandle, Runtime, State};

use crate::dto::CliAccountsDto;
use crate::dto::{FileMatchDto, GroupPostDto, GroupReadDto};
use cortex_application::{Reference, VoiceClip};
use crate::dto::{AccountDto, ErrorCategoryDto, RestoredProjectDto, SnapshotDto, UsageDto};
use crate::dto::{
    AgentDto, ApprovalDto, ApprovedProposalDto, BehaviorsDto, CollaborationDto, ConnectedClientDto,
    ConversationDto, CoreStatusDto, ErrorDto, HooksDto, LocalTokenDto, ObjectiveDto,
    OutputSliceDto, PendingAuthorizationDto, PreferencesDto, ProcessDto, ProjectDto,
    ProjectInsightsDto, ProposalDto, RuntimeDto, RuntimeSetupDto, SettingsDto, SkillsDto, TaskDto,
    TerminalInfoDto, TerminalSliceDto, WorkspaceSwitchDto, WorkspacesDto,
};
use crate::dto::{
    BranchListDto, CommitDto, ConnectPromptDto, FileDiffDto, GitHubDto, GitHubLinkDto,
    ProjectGitHubDto, RepositoryChangesDto, RepositoryListDto,
};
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
    /// Absent means `structured`, the mode of every Agent before ADR 0006.
    #[serde(default)]
    interaction: InteractionMode,
    /// Absent means `worker`, the role of every Agent before ADR 0035.
    #[serde(default)]
    role: AgentRole,
}

/// What the UI edits of an existing Agent (ADR 0006): the mode, always named,
/// and the model when it changes (QUAL-004): `""` goes back to the runtime's
/// default, a name replaces it.
#[derive(Debug, Deserialize)]
pub struct AgentUpdate {
    interaction: InteractionMode,
    #[serde(default)]
    model: Option<String>,
    /// The role when it changes (ADR 0035); absent keeps it.
    #[serde(default)]
    role: Option<AgentRole>,
}

#[derive(Debug, Deserialize)]
pub struct NewObjective {
    project_id: String,
    title: String,
    tasks: Vec<NewTask>,
}

/// The fields the Core validates; absent options take its defaults.
#[derive(Debug, Deserialize)]
pub struct NewTask {
    key: String,
    title: String,
    description: String,
    #[serde(rename = "type")]
    task_type: Option<String>,
    priority: Option<String>,
    #[serde(default)]
    depends_on: Vec<String>,
    assigned_agent_id: Option<String>,
    #[serde(default)]
    requirements: Vec<String>,
    max_retries: Option<u32>,
    /// The model its turns run on (S13.1); absent: Cortex chooses.
    model: Option<String>,
}

impl From<NewTask> for CreateTaskRequest {
    fn from(task: NewTask) -> Self {
        Self {
            key: task.key,
            title: task.title,
            description: task.description,
            task_type: task.task_type,
            priority: task.priority,
            depends_on: task.depends_on,
            assigned_agent_id: task.assigned_agent_id.map(AgentId::from_string),
            requirements: task.requirements,
            outputs: Vec::new(),
            paths: Vec::new(),
            timeout_secs: None,
            max_retries: task.max_retries,
            model: task.model,
        }
    }
}

/// Never fails, with or without a Core. It returns a `Result` only because
/// Tauri requires it of an async command that borrows the state.
#[tauri::command]
pub async fn core_status(state: State<'_, CoreState>) -> Result<CoreStatusDto, ErrorDto> {
    Ok(state.status())
}

#[tauri::command]
pub async fn list_workspaces(state: State<'_, CoreState>) -> Result<WorkspacesDto, ErrorDto> {
    state.workspaces()
}

/// `path` as typed or pasted: Explorer's "Copy as path" quotes it.
#[tauri::command]
pub async fn switch_workspace<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, CoreState>,
    path: String,
) -> Result<WorkspaceSwitchDto, ErrorDto> {
    let path = PathBuf::from(path.trim().trim_matches('"'));
    state.switch_workspace(app, path).await
}

/// The Reset configuration of the startup error screen (QA-010): keeps the
/// `config.json` that kept the Core from starting as `config.json.invalid`
/// and starts a Core with default values. Only for `config.invalid`; the
/// Core that failed was the one of the default data directory (`main`).
#[tauri::command]
pub async fn reset_configuration<R: Runtime>(
    app: AppHandle<R>,
    state: State<'_, CoreState>,
) -> Result<CoreStatusDto, ErrorDto> {
    state
        .reset_configuration(app, cortex_bootstrap::BootOptions::default())
        .await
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

/// Every pair of Agents that wrote to each other (WIT-58), the latest first.
#[tauri::command]
pub async fn list_agent_conversations(
    state: State<'_, CoreState>,
) -> Result<Vec<crate::dto::AgentPairDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_agent_conversations()
                .map(|pairs| pairs.iter().map(crate::dto::AgentPairDto::from).collect())
        })
        .await
}

/// What two Agents wrote to each other, oldest first, whole (WIT-58).
#[tauri::command]
pub async fn read_agent_conversation(
    state: State<'_, CoreState>,
    agent_id: String,
    other_agent_id: String,
) -> Result<Vec<crate::dto::AgentMessageDto>, ErrorDto> {
    let (a, b) = (
        AgentId::from_string(agent_id),
        AgentId::from_string(other_agent_id),
    );
    state
        .call(move |api| {
            api.read_agent_conversation(&a, &b).map(|messages| {
                messages
                    .iter()
                    .map(crate::dto::AgentMessageDto::from)
                    .collect()
            })
        })
        .await
}

/// Every project's code graph (WIT-58, ADR 0057): what Graphify last built
/// and whether an update waits or runs.
#[tauri::command]
pub async fn list_code_graphs(
    state: State<'_, CoreState>,
) -> Result<Vec<crate::dto::CodeGraphDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_code_graphs()
                .map(|graphs| graphs.iter().map(crate::dto::CodeGraphDto::from).collect())
        })
        .await
}

/// Asks for an update of a project's code graph; it runs in the background
/// and `graph.status_changed` follows it.
#[tauri::command]
pub async fn refresh_code_graph(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<crate::dto::CodeGraphDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.refresh_code_graph(&project_id)
                .map(|view| crate::dto::CodeGraphDto::from(&view))
        })
        .await
}

/// Looks at a project's folder, read-only and inside the limits the answer
/// carries (session 04, ADR 0039): the repository Git reports, the stack its
/// manifests name and its instruction files with the user's decisions. Every
/// call reads the folder again; nothing is indexed in the background.
/// `project.not_found` for an unknown project; a folder that cannot be read is
/// an answer (`access`), not an error.
#[tauri::command]
pub async fn inspect_project(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<ProjectInsightsDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.inspect_project(&project_id)
                .map(|insights| ProjectInsightsDto::from(&insights))
        })
        .await
}

/// With `fingerprint` (the one the listing showed) includes the instruction
/// file, approving that content, which also settles a `changed` file; without
/// it excludes the file. The file is never touched.
/// `instruction.changed_since_listed` when the file changed after the listing,
/// `instruction.unavailable` for one that cannot be reviewed,
/// `instruction.not_found` for one the folder does not hold.
#[tauri::command]
pub async fn set_project_instruction(
    state: State<'_, CoreState>,
    project_id: String,
    path: String,
    fingerprint: Option<String>,
) -> Result<(), ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    let choice = fingerprint.map_or(InstructionChoice::Exclude, |fingerprint| {
        InstructionChoice::Include { fingerprint }
    });
    state
        .call(move |api| api.set_project_instruction(&project_id, &path, choice))
        .await
}

/// Forgets a project and what Cortex kept for it; its folder is never touched.
/// `project.in_use` while an Agent belongs to it, `project.not_found` for an
/// unknown project.
#[tauri::command]
pub async fn remove_project(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<(), ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state.call(move |api| api.remove_project(&project_id)).await
}

/// A call on the accounts of the CLIs (ADR 0059); every one of them answers
/// the accounts as they are after it.
async fn cli_accounts_call(
    state: &State<'_, CoreState>,
    run: impl FnOnce(&CortexApi) -> Result<CliAccountsView, CortexError> + Send + 'static,
) -> Result<CliAccountsDto, ErrorDto> {
    state
        .call(move |api| run(api).map(|view| CliAccountsDto::from(&view)))
        .await
}

#[tauri::command]
pub async fn list_cli_accounts(state: State<'_, CoreState>) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, CortexApi::list_accounts).await
}

/// Adds an account and opens the CLI's own sign-in window for it.
#[tauri::command]
pub async fn add_cli_account(
    state: State<'_, CoreState>,
    runtime_id: String,
    label: String,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| api.add_account(&runtime_id, &label)).await
}

#[tauri::command]
pub async fn sign_in_cli_account(
    state: State<'_, CoreState>,
    account_id: String,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| {
        api.sign_in_account(&account_id)?;
        api.list_accounts()
    })
    .await
}

#[tauri::command]
pub async fn remove_cli_account(
    state: State<'_, CoreState>,
    account_id: String,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| api.remove_account(&account_id)).await
}

#[tauri::command]
pub async fn set_cli_account_enabled(
    state: State<'_, CoreState>,
    account_id: String,
    enabled: bool,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| {
        api.set_account_enabled(&account_id, enabled)
    })
    .await
}

#[tauri::command]
pub async fn select_cli_account(
    state: State<'_, CoreState>,
    account_id: String,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| api.select_account(&account_id)).await
}

/// Ties an Agent to one account; `account_id` `null` unties it.
#[tauri::command]
pub async fn pin_cli_account(
    state: State<'_, CoreState>,
    agent_id: String,
    account_id: Option<String>,
) -> Result<CliAccountsDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    cli_accounts_call(&state, move |api| {
        api.pin_account(&agent_id, account_id.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn refresh_cli_accounts(
    state: State<'_, CoreState>,
    account_id: Option<String>,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| {
        api.refresh_accounts(account_id.as_deref())
    })
    .await
}

#[tauri::command]
pub async fn set_cli_account_settings(
    state: State<'_, CoreState>,
    settings: AccountSettings,
) -> Result<CliAccountsDto, ErrorDto> {
    cli_accounts_call(&state, move |api| api.set_account_settings(settings)).await
}

/// The registered runtimes; their health is never checked on this call.
#[tauri::command]
pub async fn list_runtimes(state: State<'_, CoreState>) -> Result<Vec<RuntimeDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_runtimes()
                .map(|runtimes| runtimes.iter().map(RuntimeDto::from).collect())
        })
        .await
}

#[tauri::command]
pub async fn list_agents(state: State<'_, CoreState>) -> Result<Vec<AgentDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_agents()
                .map(|agents| agents.iter().map(|agent| agent_dto(api, agent)).collect())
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
                interaction: request.interaction,
                role: request.role,
            })
            .map(|agent| agent_dto(api, &agent))
        })
        .await
}

/// Changes the interaction mode of an Agent, and its model when asked. The
/// Core refuses it with `agent.state_conflict` while the Agent may have a live
/// Session, and with `runtime.capability_missing` for `terminal` on a runtime
/// without a terminal.
#[tauri::command]
pub async fn update_agent_config(
    state: State<'_, CoreState>,
    agent_id: String,
    request: AgentUpdate,
) -> Result<AgentDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| {
            // The other entries of the config stay as they are.
            let config = match request.model {
                None => None,
                Some(model) => {
                    let mut config: BTreeMap<String, String> = api
                        .get_agent(&agent_id)?
                        .config()
                        .iter()
                        .map(|(key, value)| (key.to_owned(), value.to_owned()))
                        .collect();
                    if model.is_empty() {
                        config.remove("model");
                    } else {
                        config.insert("model".to_owned(), model);
                    }
                    Some(config)
                }
            };
            api.update_agent_config(
                &agent_id,
                UpdateAgentRequest {
                    display_name: None,
                    config,
                    interaction: Some(request.interaction),
                    role: request.role,
                },
            )
            .map(|agent| agent_dto(api, &agent))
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

/// Stops the Agent if it runs, then starts it again; like `start_agent`, it
/// returns only once the Agent is `READY` or the restart failed.
#[tauri::command]
pub async fn restart_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::restart_agent).await
}

/// Holds an idle `READY` structured Agent (ADR 0035): it keeps its session and
/// process but is handed nothing until `resume_agent`. The Core refuses it with
/// `agent.state_conflict` unless the Agent is `READY` with no turn running, and
/// with `agent.pause_unsupported` for a terminal Agent.
#[tauri::command]
pub async fn pause_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::pause_agent).await
}

/// Takes a `PAUSED` Agent back to `READY`.
#[tauri::command]
pub async fn resume_agent(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<AgentDto, ErrorDto> {
    agent_call(&state, agent_id, CortexApi::resume_agent).await
}

/// Removes an Agent for good. The Core refuses it with `agent.state_conflict`
/// while the Agent may have a live Session; on success the UI learns of it from
/// the `agent.removed` event.
#[tauri::command]
pub async fn remove_agent(state: State<'_, CoreState>, agent_id: String) -> Result<(), ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state.call(move |api| api.remove_agent(&agent_id)).await
}

/// The model names a runtime offers in the New agent dialog. Read from the
/// runtime's own CLI when it lists them; `runtime.models_unavailable` when that
/// CLI cannot answer.
#[tauri::command]
pub async fn list_runtime_models(
    state: State<'_, CoreState>,
    runtime_id: String,
) -> Result<Vec<String>, ErrorDto> {
    state
        .call(move |api| api.list_runtime_models(&runtime_id))
        .await
}

/// The runtime processes Cortex has alive, oldest first.
#[tauri::command]
pub async fn list_processes(state: State<'_, CoreState>) -> Result<Vec<ProcessDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_processes()
                .map(|processes| processes.iter().map(ProcessDto::from).collect())
        })
        .await
}

/// Every conversation with the orchestrator, oldest first; the last one is
/// the current chat.
#[tauri::command]
pub async fn list_conversations(
    state: State<'_, CoreState>,
) -> Result<Vec<ConversationDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_conversations()
                .map(|conversations| conversations.iter().map(ConversationDto::from).collect())
        })
        .await
}

/// Starts a new conversation: the Objectives given from now on go to it.
#[tauri::command]
pub async fn create_conversation(state: State<'_, CoreState>) -> Result<ConversationDto, ErrorDto> {
    state
        .call(|api| {
            api.create_conversation()
                .map(|conversation| ConversationDto::from(&conversation))
        })
        .await
}

/// Every Objective with its Tasks, oldest first (ADR 0011).
#[tauri::command]
pub async fn list_objectives(state: State<'_, CoreState>) -> Result<Vec<ObjectiveDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_objectives()
                .map(|objectives| objectives.iter().map(ObjectiveDto::from).collect())
        })
        .await
}

/// Validated and stored by the Core; the dispatcher then hands the Tasks to
/// Agents, so the answer shows them `CREATED` or `READY`, never finished.
#[tauri::command]
pub async fn create_objective(
    state: State<'_, CoreState>,
    request: NewObjective,
) -> Result<ObjectiveDto, ErrorDto> {
    state
        .call(move |api| {
            api.create_objective(CreateObjectiveRequest {
                project_id: ProjectId::from_string(request.project_id),
                title: request.title,
                tasks: request.tasks.into_iter().map(Into::into).collect(),
            })
            .map(|objective| ObjectiveDto::from(&objective))
        })
        .await
}

/// Asks the planner for a plan and stores it as a pending proposal (ADR
/// 0031). Nothing is created or run: only `approve_proposal` makes work. Up to
/// 5 minutes, and a turn of the reference runtime each time.
#[tauri::command]
pub async fn propose_objective(
    state: State<'_, CoreState>,
    project_id: String,
    goal: String,
) -> Result<ProposalDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.propose_objective(&project_id, &goal)
                .map(|proposal| ProposalDto::from(&proposal))
        })
        .await
}

/// The proposals, oldest first; only those of `project_id` when given.
#[tauri::command]
pub async fn list_proposals(
    state: State<'_, CoreState>,
    project_id: Option<String>,
) -> Result<Vec<ProposalDto>, ErrorDto> {
    let filter = ProposalFilter {
        project_id: project_id.map(ProjectId::from_string),
        ..ProposalFilter::default()
    };
    state
        .call(move |api| {
            api.list_proposals(&filter)
                .map(|proposals| proposals.iter().map(ProposalDto::from).collect())
        })
        .await
}

/// The person's plan replaces a pending proposal as its next revision.
#[tauri::command]
pub async fn edit_proposal(
    state: State<'_, CoreState>,
    proposal_id: String,
    plan: PlanInput,
) -> Result<ProposalDto, ErrorDto> {
    let proposal_id = ProposalId::from_string(proposal_id);
    state
        .call(move |api| {
            api.edit_proposal(&proposal_id, plan)
                .map(|proposal| ProposalDto::from(&proposal))
        })
        .await
}

/// The one step that turns a plan into an Objective, through the code of
/// `create_objective`.
#[tauri::command]
pub async fn approve_proposal(
    state: State<'_, CoreState>,
    proposal_id: String,
) -> Result<ApprovedProposalDto, ErrorDto> {
    let proposal_id = ProposalId::from_string(proposal_id);
    state
        .call(move |api| {
            api.approve_proposal(&proposal_id)
                .map(|approved| ApprovedProposalDto::from(&approved))
        })
        .await
}

#[tauri::command]
pub async fn reject_proposal(
    state: State<'_, CoreState>,
    proposal_id: String,
    reason: Option<String>,
) -> Result<ProposalDto, ErrorDto> {
    let proposal_id = ProposalId::from_string(proposal_id);
    state
        .call(move |api| {
            api.reject_proposal(&proposal_id, reason.as_deref())
                .map(|proposal| ProposalDto::from(&proposal))
        })
        .await
}

/// Also cancels the Tasks that depend on it. Idempotent on a `CANCELLED` Task;
/// `task.state_conflict` on one that completed or failed.
#[tauri::command]
pub async fn cancel_task(
    state: State<'_, CoreState>,
    task_id: String,
) -> Result<TaskDto, ErrorDto> {
    let task_id = TaskId::from_string(task_id);
    state
        .call(move |api| api.cancel_task(&task_id).map(|task| TaskDto::from(&task)))
        .await
}

/// A person approves a `BLOCKED` Task (ADR 0020): `COMPLETED` with its last
/// result, the decision recorded.
#[tauri::command]
pub async fn approve_task(
    state: State<'_, CoreState>,
    task_id: String,
    execution_id: Option<String>,
    note: Option<String>,
) -> Result<TaskDto, ErrorDto> {
    let task_id = TaskId::from_string(task_id);
    let seen = execution_id.map(ExecutionId::from_string);
    state
        .call(move |api| {
            api.approve_task(&task_id, seen.as_ref(), note.as_deref())
                .map(|task| TaskDto::from(&task))
        })
        .await
}

/// A person asks for a new attempt of a `BLOCKED` Task (ADR 0020).
#[tauri::command]
pub async fn retry_task(
    state: State<'_, CoreState>,
    task_id: String,
    execution_id: Option<String>,
    note: Option<String>,
) -> Result<TaskDto, ErrorDto> {
    let task_id = TaskId::from_string(task_id);
    let seen = execution_id.map(ExecutionId::from_string);
    state
        .call(move |api| {
            api.retry_task(&task_id, seen.as_ref(), note.as_deref())
                .map(|task| TaskDto::from(&task))
        })
        .await
}

/// Cancels every Task of the Objective that has not ended.
#[tauri::command]
pub async fn cancel_objective(
    state: State<'_, CoreState>,
    objective_id: String,
) -> Result<ObjectiveDto, ErrorDto> {
    let objective_id = ObjectiveId::from_string(objective_id);
    state
        .call(move |api| {
            api.cancel_objective(&objective_id)
                .map(|objective| ObjectiveDto::from(&objective))
        })
        .await
}

/// A person pauses an Objective (S15, ADR 0033): nothing of it starts until it
/// is resumed. `policy` is `drain` (default) or `interrupt`.
#[tauri::command]
pub async fn pause_objective(
    state: State<'_, CoreState>,
    objective_id: String,
    policy: Option<PausePolicy>,
    note: Option<String>,
) -> Result<ObjectiveDto, ErrorDto> {
    let objective_id = ObjectiveId::from_string(objective_id);
    state
        .call(move |api| {
            api.pause_objective(&objective_id, policy.unwrap_or_default(), note.as_deref())
                .map(|objective| ObjectiveDto::from(&objective))
        })
        .await
}

/// A person resumes a paused Objective (S15, ADR 0033).
#[tauri::command]
pub async fn resume_objective(
    state: State<'_, CoreState>,
    objective_id: String,
    note: Option<String>,
) -> Result<ObjectiveDto, ErrorDto> {
    let objective_id = ObjectiveId::from_string(objective_id);
    state
        .call(move |api| {
            api.resume_objective(&objective_id, note.as_deref())
                .map(|objective| ObjectiveDto::from(&objective))
        })
        .await
}

/// A person moves a Task that waits to another Agent, or to none (S15, ADR 0033).
#[tauri::command]
pub async fn reassign_task(
    state: State<'_, CoreState>,
    task_id: String,
    to_agent_id: Option<String>,
    execution_id: Option<String>,
    note: Option<String>,
) -> Result<TaskDto, ErrorDto> {
    let task_id = TaskId::from_string(task_id);
    let to = to_agent_id.map(AgentId::from_string);
    let seen = execution_id.map(ExecutionId::from_string);
    state
        .call(move |api| {
            api.reassign_task(&task_id, to.as_ref(), seen.as_ref(), note.as_deref())
                .map(|task| TaskDto::from(&task))
        })
        .await
}

#[tauri::command]
pub async fn send_to_agent(
    state: State<'_, CoreState>,
    agent_id: String,
    input: String,
    references: Option<Vec<Reference>>,
    voice: Option<VoiceClip>,
) -> Result<(), ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| {
            api.send_to_agent_with_references(&agent_id, &input, references.unwrap_or_default(), voice)
        })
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

/// The terminal session of an Agent in terminal mode, or `null` when it is
/// structured or has no `ACTIVE` session (ADR 0006).
#[tauri::command]
pub async fn agent_terminal(
    state: State<'_, CoreState>,
    agent_id: String,
) -> Result<Option<TerminalInfoDto>, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| {
            api.agent_terminal(&agent_id)
                .map(|info| info.as_ref().map(TerminalInfoDto::from))
        })
        .await
}

/// Long poll: up to 64 KiB from the cursor `after`, waiting at most 250 ms for
/// the first byte. The session is named so a late reader never gets another's
/// bytes.
#[tauri::command]
pub async fn read_terminal(
    state: State<'_, CoreState>,
    agent_id: String,
    session_id: String,
    after: Option<u64>,
) -> Result<TerminalSliceDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    let session_id = SessionId::from_string(session_id);
    state
        .call(move |api| {
            api.read_terminal(&agent_id, &session_id, after)
                .map(|slice| TerminalSliceDto::from(&slice))
        })
        .await
}

#[tauri::command]
pub async fn write_terminal(
    state: State<'_, CoreState>,
    agent_id: String,
    session_id: String,
    data: String,
) -> Result<(), ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    let session_id = SessionId::from_string(session_id);
    state
        .call(move |api| api.write_terminal(&agent_id, &session_id, &data))
        .await
}

#[tauri::command]
pub async fn resize_terminal(
    state: State<'_, CoreState>,
    agent_id: String,
    session_id: String,
    cols: u16,
    rows: u16,
) -> Result<(), ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    let session_id = SessionId::from_string(session_id);
    state
        .call(move |api| api.resize_terminal(&agent_id, &session_id, cols, rows))
        .await
}

/// The remote MCP authorization requests waiting for the user, oldest first
/// (ADR 0010). This window is the only place they are approved.
#[tauri::command]
pub async fn list_pending_authorizations(
    state: State<'_, CoreState>,
) -> Result<Vec<PendingAuthorizationDto>, ErrorDto> {
    state
        .call(|api| {
            api.pending_oauth_authorizations()
                .map(|pending| pending.iter().map(PendingAuthorizationDto::from).collect())
        })
        .await
}

/// Approving needs `user_code`, the code the browser page that started the
/// request shows (a missing one is an empty one, which the Core refuses with
/// `oauth.code_mismatch` and changes nothing). `oauth.request_not_found` when
/// the request expired or was decided already.
#[tauri::command]
pub async fn decide_authorization(
    state: State<'_, CoreState>,
    request_id: String,
    approve: bool,
    user_code: Option<String>,
) -> Result<(), ErrorDto> {
    let decision = if approve {
        AuthorizationDecision::Approve {
            user_code: user_code.unwrap_or_default(),
        }
    } else {
        AuthorizationDecision::Deny
    };
    state
        .call(move |api| api.decide_oauth_authorization(&request_id, decision))
        .await
}

/// The remote MCP clients the user approved.
#[tauri::command]
pub async fn list_mcp_clients(
    state: State<'_, CoreState>,
) -> Result<Vec<ConnectedClientDto>, ErrorDto> {
    state
        .call(|api| {
            api.oauth_clients()
                .map(|clients| clients.iter().map(ConnectedClientDto::from).collect())
        })
        .await
}

/// `oauth.client_not_found` when there is no such client.
#[tauri::command]
pub async fn revoke_mcp_client(
    state: State<'_, CoreState>,
    client_id: String,
) -> Result<(), ErrorDto> {
    state
        .call(move |api| api.revoke_oauth_client(&client_id))
        .await
}

/// Whether local MCP clients may use the user token (SEC-002); never its
/// value. `mcp.disabled` while the MCP server is off.
#[tauri::command]
pub async fn local_token_status(state: State<'_, CoreState>) -> Result<LocalTokenDto, ErrorDto> {
    state
        .call(|api| api.local_token_status().map(LocalTokenDto::from))
        .await
}

/// Turns the user token on or off for local MCP clients.
#[tauri::command]
pub async fn set_local_token_enabled(
    state: State<'_, CoreState>,
    enabled: bool,
) -> Result<LocalTokenDto, ErrorDto> {
    state
        .call(move |api| {
            api.set_local_token_enabled(enabled)
                .map(LocalTokenDto::from)
        })
        .await
}

/// Replaces the user token; the old value stops working at once.
#[tauri::command]
pub async fn regenerate_local_token(
    state: State<'_, CoreState>,
) -> Result<LocalTokenDto, ErrorDto> {
    state
        .call(|api| api.regenerate_local_token().map(LocalTokenDto::from))
        .await
}

/// The user token's value, for the MCP screen's Copy button: the only place
/// it is shown.
#[tauri::command]
pub async fn reveal_local_token(state: State<'_, CoreState>) -> Result<String, ErrorDto> {
    state
        .call(|api| {
            api.reveal_local_token()
                .map(|token| token.expose().to_owned())
        })
        .await
}

/// The skills found in the global folder and in every Project, with the user's
/// decision about each one. With `agent_id` the answer also has the skills that
/// Agent would receive and why each one is or is not delivered; `agent.not_found`
/// when there is no such Agent. Every call scans the skill folders again.
#[tauri::command]
pub async fn list_skills(
    state: State<'_, CoreState>,
    agent_id: Option<String>,
) -> Result<SkillsDto, ErrorDto> {
    let agent_id = agent_id.map(AgentId::from_string);
    state
        .call(move |api| {
            api.list_skills(agent_id.as_ref())
                .map(|view| SkillsDto::from(&view))
        })
        .await
}

/// The hooks of `hooks.json`, valid or not, and their latest runs, newest
/// first (ADR 0016). Read only: the file is edited by hand and read at boot.
#[tauri::command]
pub async fn list_hooks(state: State<'_, CoreState>) -> Result<HooksDto, ErrorDto> {
    state
        .call(|api| api.list_hooks().map(|view| HooksDto::from(&view)))
        .await
}

/// The behaviors of `behaviors.json`, valid or not, the ignored permission
/// requests and the conflicts. With `agent_id` the answer also has what they
/// decide for that Agent; `agent.not_found` when there is no such Agent.
#[tauri::command]
pub async fn list_behaviors(
    state: State<'_, CoreState>,
    agent_id: Option<String>,
) -> Result<BehaviorsDto, ErrorDto> {
    let agent_id = agent_id.map(AgentId::from_string);
    state
        .call(move |api| {
            api.list_behaviors(agent_id.as_ref())
                .map(|view| BehaviorsDto::from(&view))
        })
        .await
}

/// Turns the behavior `name` on or off; it applies at once.
/// `behavior.not_found` when `behaviors.json` has none of that name.
#[tauri::command]
pub async fn set_behavior_enabled(
    state: State<'_, CoreState>,
    name: String,
    enabled: bool,
) -> Result<BehaviorsDto, ErrorDto> {
    state
        .call(move |api| {
            api.set_behavior_enabled(&name, enabled)
                .map(|view| BehaviorsDto::from(&view))
        })
        .await
}

/// Adds `entry` (shaped like an entry of `behaviors.json`) or replaces the
/// behavior of its name; `behavior.invalid` with the problem when it is not
/// valid, and nothing is written.
#[tauri::command]
pub async fn save_behavior(
    state: State<'_, CoreState>,
    entry: serde_json::Value,
) -> Result<BehaviorsDto, ErrorDto> {
    state
        .call(move |api| api.save_behavior(entry).map(|view| BehaviorsDto::from(&view)))
        .await
}

/// Removes the behavior `name` from `behaviors.json`.
#[tauri::command]
pub async fn remove_behavior(
    state: State<'_, CoreState>,
    name: String,
) -> Result<BehaviorsDto, ErrorDto> {
    state
        .call(move |api| api.remove_behavior(&name).map(|view| BehaviorsDto::from(&view)))
        .await
}

/// Runs `run` over the CLIs' hook files (the person's global ones and each Project's) on a blocking thread.
async fn cli_hooks_call<T, F>(state: &State<'_, CoreState>, run: F) -> Result<T, ErrorDto>
where
    T: Send + 'static,
    F: FnOnce(&[crate::cli_hooks::HookFile], &Path) -> Result<T, ErrorDto> + Send + 'static,
{
    let data_dir = state.data_dir()?;
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default();
    state
        .call(move |api| {
            let projects: Vec<(String, PathBuf)> = api
                .list_projects()?
                .iter()
                .map(|project| (project.name().to_string(), project.root_path().to_path_buf()))
                .collect();
            Ok(run(&crate::cli_hooks::hook_files(&home, &projects), &data_dir))
        })
        .await?
}

/// The hooks of the agent CLIs (Claude Code, Codex, Cursor, Gemini), on and off (WIT-61).
#[tauri::command]
pub async fn list_cli_hooks(state: State<'_, CoreState>) -> Result<crate::cli_hooks::CliHooksDto, ErrorDto> {
    cli_hooks_call(&state, |files, data_dir| Ok(crate::cli_hooks::list(files, data_dir))).await
}

/// Turns a CLI hook off (Cortex keeps its entry) or back on (the entry returns to its file).
#[tauri::command]
pub async fn set_cli_hook_enabled(
    state: State<'_, CoreState>,
    id: String,
    enabled: bool,
) -> Result<crate::cli_hooks::CliHooksDto, ErrorDto> {
    cli_hooks_call(&state, move |files, data_dir| crate::cli_hooks::set_enabled(files, data_dir, &id, enabled)).await
}

/// Deletes a CLI hook: from its file when on, from Cortex's keeping when off.
#[tauri::command]
pub async fn remove_cli_hook(
    state: State<'_, CoreState>,
    id: String,
) -> Result<crate::cli_hooks::CliHooksDto, ErrorDto> {
    cli_hooks_call(&state, move |files, data_dir| crate::cli_hooks::remove(files, data_dir, &id)).await
}

/// With `fingerprint` (the one the listing showed) enables the skill,
/// approving that version and content, which also settles a `changed` skill;
/// without it disables the skill. The folder is never touched.
/// `skill.changed_since_listed` when the folder changed after the listing,
/// `skill.not_found` for an unknown skill, `skill.invalid_manifest` for one
/// that cannot be read.
#[tauri::command]
pub async fn set_skill_enabled(
    state: State<'_, CoreState>,
    skill_id: String,
    fingerprint: Option<String>,
) -> Result<(), ErrorDto> {
    let skill_id = SkillId::from_string(skill_id);
    let decision = fingerprint.map_or(SkillDecision::Disable, |fingerprint| {
        SkillDecision::Enable { fingerprint }
    });
    state
        .call(move |api| api.set_skill_enabled(&skill_id, decision))
        .await
}

/// The collaboration of a project (WIT-22, ADR 0037): whether it is on, why it
/// cannot work (`problem`), who takes part and how each stands, and the latest
/// delegations and messages. `project.not_found` for an unknown project.
#[tauri::command]
pub async fn get_collaboration(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<CollaborationDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.get_collaboration(&project_id)
                .map(|view| CollaborationDto::from(&view))
        })
        .await
}

/// Turns the collaboration of a project on or off: the one place a person
/// decides it. Turning it on checks that the MCP server runs
/// (`collaboration.mcp_off`) and that the `cortex` command is next to the app
/// (`collaboration.cli_missing`), and puts the skill on disk. Agents already
/// running join after a restart; their `standing` says so.
#[tauri::command]
pub async fn set_collaboration(
    state: State<'_, CoreState>,
    project_id: String,
    enabled: bool,
) -> Result<CollaborationDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.set_collaboration(&project_id, enabled)
                .map(|view| CollaborationDto::from(&view))
        })
        .await
}

/// What each CLI reports about its plan limits (ADR 0042), from the
/// monitor's cache. Never waits for a CLI: one whose cache ran out is read in
/// the background, so poll to see the result. A CLI with no data says why;
/// nothing is estimated.
#[tauri::command]
pub async fn usage_snapshot(state: State<'_, CoreState>) -> Result<UsageDto, ErrorDto> {
    state.usage(false)
}

/// Reads every CLI's usage again, in the background (the Refresh button).
#[tauri::command]
pub async fn refresh_usage(state: State<'_, CoreState>) -> Result<UsageDto, ErrorDto> {
    state.usage(true)
}

/// The Runtimes screen (ADR 0015): each runtime's CLI (found, version,
/// signed in), its install offer and the install job, and whether to offer
/// the first-run setup. A runtime never checked is checked in the
/// background; poll to see the result.
#[tauri::command]
pub async fn runtime_setup(state: State<'_, CoreState>) -> Result<RuntimeSetupDto, ErrorDto> {
    state
        .call(|api| api.runtime_setup().map(|view| RuntimeSetupDto::from(&view)))
        .await
}

/// Checks every runtime's CLI again, in the background.
#[tauri::command]
pub async fn check_runtime_setup(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    state.call(CortexApi::check_runtime_setup).await
}

/// Starts installing the CLIs of `runtime_ids` with their official
/// installers; an installed CLI is kept as it is. `setup.busy` while an
/// install runs, `setup.unknown_runtime` for an id Cortex cannot install,
/// `setup.nothing_selected` for none.
#[tauri::command]
pub async fn install_runtimes(
    state: State<'_, CoreState>,
    runtime_ids: Vec<String>,
) -> Result<(), ErrorDto> {
    state
        .call(move |api| api.install_runtimes(&runtime_ids))
        .await
}

/// Cancels the running install: its installer's process tree ends.
#[tauri::command]
pub async fn cancel_runtime_install(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    state.call(CortexApi::cancel_runtime_install).await
}

/// The user went through the first-run setup; it is not offered on its own again.
#[tauri::command]
pub async fn finish_runtime_setup(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    state.call(CortexApi::finish_runtime_setup).await
}

/// Ponytail on this machine (WIT-59, ADR 0058): per runtime, the ledger and
/// the mode, read from files; the Ponytail page asks every few seconds.
#[tauri::command]
pub async fn ponytail_status(
    state: State<'_, CoreState>,
) -> Result<cortex_application::PonytailView, ErrorDto> {
    state.call(CortexApi::ponytail_status).await
}

/// Installs or updates Ponytail for the runtimes, with their own CLIs, as
/// the install job.
#[tauri::command]
pub async fn install_ponytail(
    state: State<'_, CoreState>,
    runtime_ids: Vec<String>,
) -> Result<(), ErrorDto> {
    state
        .call(move |api| api.install_ponytail(&runtime_ids))
        .await
}

/// The Obscura browser and its sessions (WIT-59, ADR 0058).
#[tauri::command]
pub async fn browser_view(
    state: State<'_, CoreState>,
) -> Result<cortex_application::BrowserView, ErrorDto> {
    state.call(CortexApi::browser_view).await
}

/// Downloads the pinned Obscura archive and installs it, as the install job.
#[tauri::command]
pub async fn install_browser(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    state.call(CortexApi::install_browser).await
}

/// Ends a browser session and its process tree.
#[tauri::command]
pub async fn close_browser_session(
    state: State<'_, CoreState>,
    session_id: String,
) -> Result<(), ErrorDto> {
    state
        .call(move |api| api.close_browser_session(&session_id))
        .await
}

/// The settings the Core reads (S13.1, ADR 0030).
#[tauri::command]
pub async fn get_settings(state: State<'_, CoreState>) -> Result<SettingsDto, ErrorDto> {
    state
        .call(|api| api.settings().map(|view| SettingsDto::from(&view)))
        .await
}

/// Replaces them: the next routing decision and permission request read the
/// change; a request that already waits is left as it is.
#[tauri::command]
pub async fn update_settings(
    state: State<'_, CoreState>,
    automatic_decisions: bool,
    default_model: String,
) -> Result<SettingsDto, ErrorDto> {
    state
        .call(move |api| {
            api.update_settings(CoreSettings {
                automatic_decisions,
                default_model,
            })
            .map(|view| SettingsDto::from(&view))
        })
        .await
}

/// The tool permission requests that wait for the user, then the latest
/// decided ones.
#[tauri::command]
pub async fn list_approvals(state: State<'_, CoreState>) -> Result<Vec<ApprovalDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_approvals()
                .map(|approvals| approvals.iter().map(ApprovalDto::from).collect())
        })
        .await
}

/// The latest snapshot of each project that has one (ADR 0043).
#[tauri::command]
pub async fn list_snapshots(state: State<'_, CoreState>) -> Result<Vec<SnapshotDto>, ErrorDto> {
    state
        .call(|api| {
            api.list_snapshots()
                .map(|views| views.iter().map(SnapshotDto::from).collect())
        })
        .await
}

/// Puts every project back as its latest snapshot had it; the state it had is
/// snapshotted first, so another call undoes it.
#[tauri::command]
pub async fn restore_snapshots(
    state: State<'_, CoreState>,
) -> Result<Vec<RestoredProjectDto>, ErrorDto> {
    state
        .call(|api| {
            api.restore_snapshots()
                .map(|restored| restored.iter().map(RestoredProjectDto::from).collect())
        })
        .await
}

/// Whether YOLO is on (ADR 0043): it is never saved, so it is off after a start.
#[tauri::command]
pub async fn get_yolo(state: State<'_, CoreState>) -> Result<bool, ErrorDto> {
    state.call(|api| Ok(api.yolo())).await
}

/// Turns YOLO on or off: every permission request of a Worker is allowed at
/// once, and what waits is allowed when it is turned on.
#[tauri::command]
pub async fn set_yolo(state: State<'_, CoreState>, enabled: bool) -> Result<bool, ErrorDto> {
    state.call(move |api| api.set_yolo(enabled)).await
}

/// The user allows or denies a waiting request.
#[tauri::command]
pub async fn decide_approval(
    state: State<'_, CoreState>,
    approval_id: String,
    allow: bool,
) -> Result<ApprovalDto, ErrorDto> {
    state
        .call(move |api| {
            api.decide_approval(&approval_id, allow)
                .map(|view| ApprovalDto::from(&view))
        })
        .await
}

/// The beta access token of this install, or none before its activation: the first start asks for the activation code.
#[tauri::command]
pub async fn beta_access_token(state: State<'_, CoreState>) -> Result<Option<String>, ErrorDto> {
    state.beta_access_token()
}

/// Keeps the activation code the person entered, once the beta service has accepted it.
#[tauri::command]
pub async fn store_beta_access_token(
    state: State<'_, CoreState>,
    token: String,
) -> Result<(), ErrorDto> {
    let state = state.inner().clone();
    let token = token.trim().to_owned();
    // The beta service is asked over the network: off the window's thread.
    tauri::async_runtime::spawn_blocking(move || {
        state.activate_beta(&token, cortex_bootstrap::verify_beta_access_token)
    })
    .await
    .map_err(|error| ErrorDto::task_failed(&error))?
}

/// Set by the first question of a launch. Every later question, from a Core switch or a window reload within the same
/// launch, answers no: the reminder is decided once per launch.
static FEEDBACK_ASKED: AtomicBool = AtomicBool::new(false);

/// Whether this launch invites feedback (Phase 4.1), asked once per launch.
#[tauri::command]
pub async fn feedback_invitation_due(state: State<'_, CoreState>) -> Result<bool, ErrorDto> {
    Ok(ask_once(&FEEDBACK_ASKED, || {
        state.feedback_invitation_due()
    }))
}

/// Records a feedback entry the beta backend confirmed, so the reminder never returns.
#[tauri::command]
pub async fn record_feedback_submitted(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    state.record_feedback_submitted()
}

/// `decide` runs on the first call only; every later call answers false without deciding.
fn ask_once(asked: &AtomicBool, decide: impl FnOnce() -> bool) -> bool {
    !asked.swap(true, Ordering::SeqCst) && decide()
}

/// The person's account (WIT-32): signed in or not, renewing the session when due. Signing in is optional.
#[tauri::command]
pub async fn account_status(state: State<'_, CoreState>) -> Result<AccountDto, ErrorDto> {
    state.account_status().await
}

/// The signed-in person's picture as a `data:` URI, or null when signed out, when there is none or when it cannot be
/// fetched. The window never gets the picture's address.
#[tauri::command]
pub async fn account_avatar(state: State<'_, CoreState>) -> Result<Option<String>, ErrorDto> {
    state.account_avatar().await
}

/// Signs in with `provider` (`google` or `github`) in the browser; returns once the person finishes there.
#[tauri::command]
pub async fn sign_in(
    state: State<'_, CoreState>,
    provider: String,
) -> Result<AccountDto, ErrorDto> {
    state.sign_in(known_provider(&provider)?).await
}

/// Cancels the sign-in or link waiting for the browser; `false` when none was.
#[tauri::command]
pub async fn cancel_sign_in(state: State<'_, CoreState>) -> Result<bool, ErrorDto> {
    Ok(state.cancel_sign_in())
}

/// Adds `provider` as another way to sign in to the same account.
#[tauri::command]
pub async fn link_identity(
    state: State<'_, CoreState>,
    provider: String,
) -> Result<AccountDto, ErrorDto> {
    state.link_identity(known_provider(&provider)?).await
}

/// Removes a sign-in method; `identityId` in the window.
#[tauri::command(rename_all = "camelCase")]
pub async fn unlink_identity(
    state: State<'_, CoreState>,
    identity_id: String,
) -> Result<AccountDto, ErrorDto> {
    state.unlink_identity(identity_id).await
}

/// Signs out of the account; projects and Agents are not touched.
#[tauri::command]
pub async fn sign_out(state: State<'_, CoreState>) -> Result<AccountDto, ErrorDto> {
    state.sign_out().await
}

/// The sign-in provider the window named, or a user error for any other name.
fn known_provider(name: &str) -> Result<Provider, ErrorDto> {
    Provider::parse(name).ok_or_else(|| ErrorDto {
        code: "auth.unknown_provider",
        category: ErrorCategoryDto::User,
        message: "Cortex signs in only with Google or GitHub.".to_owned(),
        remediation: Some("Choose Google or GitHub.".to_owned()),
        causes: Vec::new(),
        correlation_id: String::new(),
    })
}

// ------------------------------------------------------------ github --
// Session 06, ADR 0041. The GitHub connection is its own authorization, never given by signing in: nothing here
// asks GitHub anything until the person starts a connection, and nothing writes to GitHub. No command returns a
// token, a device code or a diff to anything but the window.

/// Whether Cortex is connected to GitHub repositories, as whom and with which permission. Asks GitHub nothing.
#[tauri::command]
pub async fn github_status(state: State<'_, CoreState>) -> Result<GitHubDto, ErrorDto> {
    state.github_status().await
}

/// Starts a connection: asks GitHub for a code and opens its page. Returns the code the person types there;
/// nothing is kept until `github_finish_connect` ends. `github.not_configured` in a build without a GitHub App.
#[tauri::command]
pub async fn github_begin_connect(
    state: State<'_, CoreState>,
) -> Result<ConnectPromptDto, ErrorDto> {
    state.github_begin_connect().await
}

/// Waits for the person to enter the code at GitHub (up to the code's life), then keeps the authorization sealed.
#[tauri::command]
pub async fn github_finish_connect(state: State<'_, CoreState>) -> Result<GitHubDto, ErrorDto> {
    state.github_finish_connect().await
}

/// Cancels the connection waiting for the person; `false` when none was.
#[tauri::command]
pub async fn github_cancel(state: State<'_, CoreState>) -> Result<bool, ErrorDto> {
    Ok(state.github_cancel())
}

/// Forgets the authorization here. Checkouts, projects, links and the account are not touched; the person revokes
/// it at GitHub (`revokeUrl` of the answer).
#[tauri::command]
pub async fn github_disconnect(state: State<'_, CoreState>) -> Result<GitHubDto, ErrorDto> {
    state.github_disconnect().await
}

/// Opens a page of GitHub by name (`install`: choose which repositories the App may see; `revoke`: revoke the
/// authorization), never an address the window chose.
#[tauri::command]
pub async fn github_open_page(state: State<'_, CoreState>, page: String) -> Result<(), ErrorDto> {
    let page = match page.as_str() {
        "install" => GitHubPage::Install,
        "revoke" => GitHubPage::Revoke,
        _ => {
            return Err(ErrorDto {
                code: "github.unknown_page",
                category: ErrorCategoryDto::User,
                message: "Cortex opens only the GitHub pages it names.".to_owned(),
                remediation: None,
                causes: Vec::new(),
                correlation_id: String::new(),
            });
        }
    };
    state.github_open_page(page).await
}

/// The repositories the GitHub App can reach for the person, from every installation it holds, bounded.
#[tauri::command]
pub async fn github_repositories(
    state: State<'_, CoreState>,
) -> Result<RepositoryListDto, ErrorDto> {
    state.github_repositories().await
}

/// The branches of `fullName` (`owner/name`) on GitHub, bounded.
#[tauri::command(rename_all = "camelCase")]
pub async fn github_branches(
    state: State<'_, CoreState>,
    full_name: String,
) -> Result<BranchListDto, ErrorDto> {
    state.github_branches(full_name).await
}

/// The repository and branch a project follows on GitHub, with what Git says locally and what GitHub says about
/// the remote branch; each source reports its own failure. Without a link or a connection GitHub is not asked.
#[tauri::command]
pub async fn project_github(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<ProjectGitHubDto, ErrorDto> {
    state
        .project_github(ProjectId::from_string(project_id))
        .await
}

/// Makes the project follow `branch` of `fullName`. Accepted only when a remote of the project's folder points to
/// that repository (`github.remote_mismatch`); nothing is cloned, fetched or changed in the folder.
#[tauri::command(rename_all = "camelCase")]
pub async fn set_project_github_link(
    state: State<'_, CoreState>,
    project_id: String,
    repository_id: u64,
    full_name: String,
    branch: String,
) -> Result<GitHubLinkDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.set_github_link(&project_id, repository_id, &full_name, &branch)
                .map(|link| GitHubLinkDto::from(&link))
        })
        .await
}

/// Stops following a GitHub repository; the folder and the connection are untouched.
#[tauri::command]
pub async fn clear_project_github_link(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<(), ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| api.clear_github_link(&project_id))
        .await
}

/// The working tree of the project's own Git repository: what differs from `HEAD`, staged, unstaged and untracked.
/// From Git only; read-only.
#[tauri::command]
pub async fn repository_changes(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<RepositoryChangesDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.repository_changes(&project_id)
                .map(|changes| RepositoryChangesDto::from(&changes))
        })
        .await
}

/// The latest commits of the project's repository, newest first, bounded.
#[tauri::command]
pub async fn repository_history(
    state: State<'_, CoreState>,
    project_id: String,
) -> Result<Vec<CommitDto>, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.repository_history(&project_id)
                .map(|commits| commits.iter().map(CommitDto::from).collect())
        })
        .await
}

/// The diff of one changed file against `HEAD`, bounded, with secret-shaped values masked. For the window only: it
/// is not stored, logged or sent to an Agent. `repository.path_not_changed` for a path that is not in the changes.
#[tauri::command]
pub async fn repository_diff(
    state: State<'_, CoreState>,
    project_id: String,
    path: String,
) -> Result<FileDiffDto, ErrorDto> {
    let project_id = ProjectId::from_string(project_id);
    state
        .call(move |api| {
            api.repository_diff(&project_id, &path)
                .map(|diff| FileDiffDto::from(&diff))
        })
        .await
}

/// The desktop's per-user preferences (S13.1).
#[tauri::command]
pub async fn get_preferences(state: State<'_, CoreState>) -> Result<PreferencesDto, ErrorDto> {
    state.preferences()
}

#[derive(Debug, Deserialize)]
pub struct PreferencesUpdate {
    notify_task_completed: bool,
    notify_task_failed: bool,
    notify_approval_required: bool,
    /// Blank or absent: the default workspace.
    default_workspace: Option<String>,
    card_width: u32,
    card_height: u32,
    launch_at_sign_in: bool,
}

#[tauri::command]
pub async fn update_preferences(
    state: State<'_, CoreState>,
    preferences: PreferencesUpdate,
) -> Result<PreferencesDto, ErrorDto> {
    let default_workspace = preferences
        .default_workspace
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty())
        .map(PathBuf::from);
    state.update_preferences(
        AppPreferences {
            notify_task_completed: preferences.notify_task_completed,
            notify_task_failed: preferences.notify_task_failed,
            notify_approval_required: preferences.notify_approval_required,
            default_workspace,
            card_width: preferences.card_width,
            card_height: preferences.card_height,
            ..AppPreferences::default()
        }
        .clamp_card_size(),
        preferences.launch_at_sign_in,
    )
}

/// The progress of the getting-started guide and the answers of its interview (WIT-28).
#[tauri::command]
pub async fn get_onboarding(state: State<'_, CoreState>) -> Result<OnboardingView, ErrorDto> {
    state.onboarding()
}

/// One step through the guide: an answer, a skip, a finished part. Returns the progress after it.
#[tauri::command]
pub async fn update_onboarding(
    state: State<'_, CoreState>,
    change: OnboardingChange,
) -> Result<OnboardingView, ErrorDto> {
    state.update_onboarding(&change)
}

/// Opens the logs folder of the workspace that runs in Explorer.
#[tauri::command]
pub async fn open_logs_folder(state: State<'_, CoreState>) -> Result<(), ErrorDto> {
    let not_opened = |reason: String| {
        ErrorDto::system(
            "diagnostics.not_opened",
            format!("The logs folder could not be opened: {reason}"),
            "Open it yourself from the path shown in Settings.",
        )
    };
    let folder = state
        .logs_dir()
        .ok_or_else(|| not_opened("no workspace runs".to_owned()))?;
    std::process::Command::new("explorer.exe")
        .arg(&folder)
        .spawn()
        .map(drop)
        .map_err(|error| not_opened(error.to_string()))
}

/// The links the Apps screen may open: the Cortex-Edit release assets and the signed installer links of the beta bucket.
const DOWNLOAD_PREFIXES: &[&str] = &[
    "https://github.com/C-rtex-ai/Cortex-Edit/releases/",
    "https://eooxtbkemotkrgvalman.supabase.co/storage/v1/object/sign/beta-installers/",
];

fn is_download_link(url: &str) -> bool {
    DOWNLOAD_PREFIXES.iter().any(|prefix| url.starts_with(prefix))
}

/// Opens an app installer link in the default browser, which downloads it. Only the links of DOWNLOAD_PREFIXES open.
#[tauri::command]
pub async fn open_download_url(url: String) -> Result<(), ErrorDto> {
    let not_opened = |reason: String| {
        ErrorDto::system(
            "downloads.not_opened",
            format!("The download could not be opened: {reason}"),
            "Open the link in a browser yourself.",
        )
    };
    if !is_download_link(&url) {
        return Err(not_opened("the link is not an app download".to_owned()));
    }
    // rundll32 takes the link as one argument, so the `&` of a signed link is not read by a shell.
    std::process::Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(&url)
        .spawn()
        .map(drop)
        .map_err(|error| not_opened(error.to_string()))
}

/// The commands that take an Agent id and answer with its new snapshot.
async fn agent_call(
    state: &CoreState,
    agent_id: String,
    call: fn(&CortexApi, &AgentId) -> Result<Agent, CortexError>,
) -> Result<AgentDto, ErrorDto> {
    let agent_id = AgentId::from_string(agent_id);
    state
        .call(move |api| call(api, &agent_id).map(|agent| agent_dto(api, &agent)))
        .await
}

/// The Agent's snapshot with its current work phase and progress.
fn agent_dto(api: &CortexApi, agent: &Agent) -> AgentDto {
    AgentDto::new(
        agent,
        &api.agent_work(agent.agent_id()),
        api.agent_terminal_prompt(agent.agent_id()),
    )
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
        new_agent_in(
            harness,
            project,
            runtime_id,
            config,
            InteractionMode::Structured,
        )
    }

    fn new_agent_in(
        harness: &Harness,
        project: &ProjectDto,
        runtime_id: &str,
        config: &[(&str, &str)],
        interaction: InteractionMode,
    ) -> Result<AgentDto, ErrorDto> {
        let request = NewAgent {
            display_name: "Reviewer".to_owned(),
            project_id: project.project_id.clone(),
            runtime_id: runtime_id.to_owned(),
            config: config
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
            interaction,
            role: Default::default(),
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
            "interaction": "structured",
            // ADR 0035: a Worker unless the user made it an orchestrator.
            "role": "worker",
            "state": "CREATED",
            "current_execution_id": null,
            "created_at": agent.created_at,
            "updated_at": agent.updated_at,
            "last_failure": null,
            // ADR 0018: no turn yet, so no phase and no progress.
            "work": {
                "revision": 0,
                "turn": "idle",
                "phase": null,
                "progress": null,
                "session_id": null,
                "execution_id": null,
                "task_id": null,
                "updated_at": null,
            },
            // QA-001: no terminal, so no question asked in it.
            "terminal_prompt": null,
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

    /// A Harness whose three runtimes are set to paths that do not exist: no
    /// test asks a real CLI anything, and setup never installs over a
    /// configured path.
    fn without_any_cli() -> Harness {
        Harness::start_with_config(|root| {
            let missing = |name: &str| root.join("No Such Dir").join(name);
            Some(json!({
                "schema_version": 1,
                "runtimes": {
                    "antigravity": {"executable": missing("agy.exe")},
                    "claude-code": {"executable": missing("claude.exe")},
                    "codex": {"executable": missing("codex.exe")},
                    "cursor": {"executable": missing("node.exe")},
                    "kilo": {"executable": missing("kilo.exe")},
                    "opencode": {"executable": missing("opencode.exe")}
                }
            }))
        })
    }

    #[test]
    fn runtime_setup_lists_each_cli_with_its_official_install_and_the_first_run() {
        let harness = without_any_cli();

        let first = block_on(runtime_setup(harness.state())).unwrap();
        assert!(first.first_run);
        assert!(!first.installing);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let setup = loop {
            let setup = block_on(runtime_setup(harness.state())).unwrap();
            if setup
                .runtimes
                .iter()
                .all(|item| !item.checking && item.status != "checking")
            {
                break setup;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the checks did not end"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        };

        let json = serde_json::to_value(&setup).unwrap();
        let rows: Vec<_> = json["runtimes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| {
                (
                    item["runtime_id"].as_str().unwrap(),
                    item["status"].as_str().unwrap(),
                    // Cursor declares no setup (ADR 0049): no install, no sign-in check.
                    item["install"]["method"].as_str().unwrap_or("-"),
                    item["sign_in_command"].as_str().unwrap_or("-"),
                    item["can_install"].as_bool().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "antigravity",
                    "unavailable",
                    "vendor_installer",
                    "agy",
                    false
                ),
                (
                    "claude-code",
                    "unavailable",
                    "winget",
                    "claude auth login",
                    false
                ),
                (
                    "codex",
                    "unavailable",
                    "vendor_installer",
                    "codex login",
                    false
                ),
                ("cursor", "not_installed", "-", "-", false),
                ("kilo", "unavailable", "npm", "kilo auth login", false),
                (
                    "opencode",
                    "unavailable",
                    "npm",
                    "opencode auth login",
                    false
                ),
            ]
        );
        // The order is the runtime ids': pick the rows by id.
        let row = |id: &str| {
            json["runtimes"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| item["runtime_id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(
            row("claude-code")["install"]["source"],
            "winget package Anthropic.ClaudeCode"
        );
        assert!(
            row("claude-code")["message"]
                .as_str()
                .unwrap()
                .contains("does not exist")
        );
        assert!(
            row("claude-code")["remediation"]
                .as_str()
                .unwrap()
                .contains("Fix or remove `runtimes.claude-code.executable`")
        );
        assert_eq!(row("opencode")["sign_in_required"], false);
        assert!(row("claude-code")["task"].is_null());

        block_on(finish_runtime_setup(harness.state())).unwrap();
        assert!(!block_on(runtime_setup(harness.state())).unwrap().first_run);
        assert!(harness.data_dir().join("setup.json").is_file());
    }

    #[test]
    fn install_runtimes_refuses_what_it_cannot_install_and_cancel_is_harmless() {
        let harness = without_any_cli();

        for (ids, code) in [
            (vec!["gemini".to_owned()], "setup.unknown_runtime"),
            (Vec::new(), "setup.nothing_selected"),
        ] {
            let error = block_on(install_runtimes(harness.state(), ids)).unwrap_err();
            assert_eq!(error.code, code);
            assert_eq!(error.category, ErrorCategoryDto::User);
        }
        block_on(cancel_runtime_install(harness.state())).unwrap();
        block_on(check_runtime_setup(harness.state())).unwrap();
        assert!(!block_on(runtime_setup(harness.state())).unwrap().installing);
    }

    #[test]
    fn the_accounts_of_a_core_without_a_home_are_empty_and_unknown_ids_are_refused() {
        let harness = Harness::start();

        let accounts = block_on(list_cli_accounts(harness.state())).unwrap();

        assert_eq!(
            serde_json::to_value(&accounts).unwrap(),
            serde_json::json!({
                "settings": {
                    "auto_switch": true,
                    "threshold_pct": 90.0,
                    "hysteresis_pct": 10.0,
                    "cooldown_seconds": 300,
                    "strategy": "best",
                },
                "runtimes": [],
                "accounts": [],
            })
        );
        let error = block_on(select_cli_account(harness.state(), "nope".to_owned())).unwrap_err();
        assert_eq!(error.code, "accounts.not_found");
        let error = block_on(add_cli_account(
            harness.state(),
            "claude-code".to_owned(),
            "Work".to_owned(),
        ))
        .unwrap_err();
        assert_eq!(error.code, "accounts.unsupported_runtime");
    }

    #[test]
    fn list_runtimes_names_every_production_runtime_as_its_adapter_declares() {
        let harness = Harness::start();

        let runtimes = block_on(list_runtimes(harness.state())).unwrap();

        let json = serde_json::to_value(&runtimes).unwrap();
        let names: Vec<_> = runtimes
            .iter()
            .map(|runtime| (runtime.runtime_id.as_str(), runtime.display_name.as_str()))
            .collect();
        assert_eq!(
            names,
            [
                ("antigravity", "Antigravity"),
                ("claude-code", "Claude Code"),
                ("codex", "Codex"),
                ("cursor", "Cursor"),
                ("kilo", "Kilo"),
                ("opencode", "OpenCode")
            ]
        );
        // The order is the runtime ids': pick the entries by id.
        let entry = |id: &str| {
            json.as_array()
                .unwrap()
                .iter()
                .find(|item| item["runtime_id"] == id)
                .unwrap()
                .clone()
        };
        assert_eq!(
            entry("claude-code")["model_hint"],
            "Model name or alias passed to Claude Code, e.g. sonnet"
        );
        assert!(
            ["unknown", "available", "unavailable"]
                .contains(&entry("claude-code")["health"].as_str().unwrap())
        );
        assert!(
            entry("codex")["capabilities"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("interrupt"))
        );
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

    /// `restart_agent` is the Core's restart: on an Agent that is not running it
    /// is a start, and its failure reaches the UI as the Core's own error.
    #[test]
    fn restart_agent_runs_the_core_restart_and_reports_its_error() {
        let harness = without_claude_code();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();

        let error = block_on(restart_agent(harness.state(), agent.agent_id.clone())).unwrap_err();

        assert_eq!(error.code, "runtime.not_installed");
        assert!(error.remediation.is_some());
        let failed = block_on(get_agent(harness.state(), agent.agent_id)).unwrap();
        assert_eq!(failed.state, "FAILED");
        let unknown = block_on(restart_agent(harness.state(), "missing".to_owned()));
        assert_eq!(unknown.unwrap_err().code, "agent.not_found");
    }

    /// A start that could not launch leaves the Agent `FAILED`, which the Core
    /// lets go: after `remove_agent` its id is gone, and removing it again is
    /// `agent.not_found`, not a second success.
    #[test]
    fn remove_agent_drops_a_failed_agent_for_good() {
        let harness = without_claude_code();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        block_on(start_agent(harness.state(), agent.agent_id.clone())).unwrap_err();

        block_on(remove_agent(harness.state(), agent.agent_id.clone())).unwrap();

        let gone = block_on(get_agent(harness.state(), agent.agent_id.clone()));
        assert_eq!(gone.unwrap_err().code, "agent.not_found");
        let again = block_on(remove_agent(harness.state(), agent.agent_id));
        assert_eq!(again.unwrap_err().code, "agent.not_found");
    }

    /// ADR 0035: the role travels in the request and the DTO. An orchestrator is
    /// created where the runtime declares it can host one (Claude Code), is
    /// refused where it cannot (Codex) or in a terminal, can be edited back and
    /// forth while stopped, and a request without a role is a worker.
    #[test]
    fn an_agent_is_created_and_edited_as_an_orchestrator_only_where_it_can_be_kept_to_coordinating()
    {
        let harness = Harness::start();
        let project = new_project(&harness);
        let make = |runtime: &str, interaction: InteractionMode| {
            block_on(create_agent(
                harness.state(),
                NewAgent {
                    display_name: "Conductor".to_owned(),
                    project_id: project.project_id.clone(),
                    runtime_id: runtime.to_owned(),
                    config: BTreeMap::new(),
                    interaction,
                    role: AgentRole::Orchestrator,
                },
            ))
        };

        let conductor = make("claude-code", InteractionMode::Structured).unwrap();
        assert_eq!(conductor.role, "orchestrator");
        assert_eq!(conductor.state, "CREATED");
        let fetched = block_on(get_agent(harness.state(), conductor.agent_id.clone())).unwrap();
        assert_eq!(fetched.role, "orchestrator");
        let listed = block_on(list_agents(harness.state())).unwrap();
        assert_eq!(listed[0].role, "orchestrator");

        let codex = make("codex", InteractionMode::Structured).unwrap_err();
        assert_eq!(codex.code, "runtime.capability_missing");
        let terminal = make("claude-code", InteractionMode::Terminal).unwrap_err();
        assert_eq!(terminal.code, "agent.orchestrator_needs_structured");
        assert_eq!(
            block_on(list_agents(harness.state())).unwrap().len(),
            1,
            "a refused creation stores nothing"
        );

        // A request that names no role is a worker, as before the role existed.
        let request: NewAgent = serde_json::from_value(json!({
            "display_name": "Plain", "project_id": project.project_id,
            "runtime_id": "claude-code", "config": {},
        }))
        .unwrap();
        assert_eq!(request.role, AgentRole::Worker);
        let plain = block_on(create_agent(harness.state(), request)).unwrap();
        assert_eq!(plain.role, "worker");

        let edit = |agent: &AgentDto, role: Option<AgentRole>, mode: InteractionMode| {
            block_on(update_agent_config(
                harness.state(),
                agent.agent_id.clone(),
                AgentUpdate {
                    interaction: mode,
                    model: None,
                    role,
                },
            ))
        };
        let promoted = edit(
            &plain,
            Some(AgentRole::Orchestrator),
            InteractionMode::Structured,
        )
        .unwrap();
        assert_eq!(promoted.role, "orchestrator");
        assert_eq!(
            edit(&promoted, None, InteractionMode::Terminal)
                .unwrap_err()
                .code,
            "agent.orchestrator_needs_structured",
            "an orchestrator never becomes a terminal agent"
        );
        let kept = edit(&promoted, None, InteractionMode::Structured).unwrap();
        assert_eq!(
            kept.role, "orchestrator",
            "an edit that names no role keeps it"
        );
        let demoted = edit(&kept, Some(AgentRole::Worker), InteractionMode::Terminal).unwrap();
        assert_eq!(demoted.role, "worker");
        assert_eq!(demoted.interaction, "terminal");
    }

    /// `pause_agent` and `resume_agent` are the Core's: an Agent that is not
    /// running cannot be paused or resumed, and the refusal reaches the UI as
    /// the Core's own error. (The happy path needs a runnable CLI; the Core
    /// tests drive it over a fake runtime.)
    #[test]
    fn pause_and_resume_report_the_cores_refusal_for_an_agent_that_is_not_running() {
        let harness = without_claude_code();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();

        let paused = block_on(pause_agent(harness.state(), agent.agent_id.clone())).unwrap_err();
        let resumed = block_on(resume_agent(harness.state(), agent.agent_id.clone())).unwrap_err();

        for error in [&paused, &resumed] {
            assert_eq!(error.code, "agent.state_conflict");
            assert!(error.remediation.is_some());
        }
        let terminal = new_agent_in(
            &harness,
            &project,
            "claude-code",
            &[],
            InteractionMode::Terminal,
        )
        .unwrap();
        let unsupported = block_on(pause_agent(harness.state(), terminal.agent_id)).unwrap_err();
        assert_eq!(unsupported.code, "agent.pause_unsupported");
        let unknown = block_on(pause_agent(harness.state(), "missing".to_owned())).unwrap_err();
        assert_eq!(unknown.code, "agent.not_found");
        let unknown = block_on(resume_agent(harness.state(), "missing".to_owned())).unwrap_err();
        assert_eq!(unknown.code, "agent.not_found");
        let still = block_on(get_agent(harness.state(), agent.agent_id)).unwrap();
        assert_eq!(still.state, "CREATED", "nothing changed");
    }

    fn new_task(key: &str) -> NewTask {
        NewTask {
            model: None,
            key: key.to_owned(),
            title: format!("Task {key}"),
            description: format!("Do {key}"),
            task_type: None,
            priority: None,
            depends_on: Vec::new(),
            assigned_agent_id: None,
            requirements: Vec::new(),
            max_retries: None,
        }
    }

    fn seeded_proposals(project_id: &str) -> Value {
        json!({
            "schema_version": 1,
            "proposals": [{
                "proposal_id": "prop-1",
                "project_id": project_id,
                "goal": "Add a login page.",
                "revision": 1,
                "plan": {
                    "title": "Login",
                    "tasks": [
                        {"key": "page", "title": "Page", "description": "A form.",
                         "type": "implementation", "priority": "high", "depends_on": [],
                         "requirements": [], "estimate": "small"},
                        {"key": "tests", "title": "Tests", "description": "",
                         "type": "test", "priority": "normal", "depends_on": ["page"],
                         "requirements": [], "estimate": null},
                    ],
                },
                "source": {"kind": "planner", "runtime": "claude-code", "model": null},
                "created_at": 1_000,
                "correlation_id": "corr-1",
                "state": "pending",
            }],
        })
    }

    /// The proposals the window reads are the contract of ADR 0031 (the MCP
    /// tools answer the same fields); a proposal is data until it is approved.
    #[test]
    fn a_stored_proposal_is_listed_as_the_dto_contract_and_decided_only_by_a_person() {
        let harness = Harness::start_with_config(|root| {
            let data_dir = root.join("Cortex Data");
            std::fs::create_dir_all(&data_dir).unwrap();
            std::fs::write(
                data_dir.join("proposals.json"),
                seeded_proposals("nobody").to_string(),
            )
            .unwrap();
            None
        });

        let listed = block_on(list_proposals(harness.state(), None)).unwrap();

        assert_eq!(
            serde_json::to_value(&listed).unwrap(),
            json!([{
                "proposal_id": "prop-1",
                "project_id": "nobody",
                "goal": "Add a login page.",
                "revision": 1,
                "previous": null,
                "state": "pending",
                "source": {"kind": "planner", "runtime": "claude-code", "model": null},
                "created_at": "1970-01-01T00:00:01.000Z",
                "plan": {
                    "title": "Login",
                    "tasks": [
                        {"key": "page", "title": "Page", "description": "A form.",
                         "type": "implementation", "priority": "high", "depends_on": [],
                         "requirements": [], "estimate": "small"},
                        {"key": "tests", "title": "Tests", "description": "",
                         "type": "test", "priority": "normal", "depends_on": ["page"],
                         "requirements": [], "estimate": null},
                    ],
                },
                "resolution": null,
            }])
        );
        assert!(
            block_on(list_proposals(harness.state(), Some("other".to_owned())))
                .unwrap()
                .is_empty()
        );
        // Its project is gone, so approving it fails and creates nothing.
        let error = block_on(approve_proposal(harness.state(), "prop-1".to_owned())).unwrap_err();
        assert_eq!(error.code, "project.not_found");
        assert_eq!(block_on(list_objectives(harness.state())).unwrap().len(), 0);

        let rejected = block_on(reject_proposal(
            harness.state(),
            "prop-1".to_owned(),
            Some("  no  ".to_owned()),
        ))
        .unwrap();

        assert_eq!(rejected.state, "rejected");
        let resolution = rejected.resolution.unwrap();
        assert_eq!(
            (resolution.by.as_str(), resolution.reason.as_deref()),
            ("user", Some("no"))
        );
        let again = block_on(approve_proposal(harness.state(), "prop-1".to_owned())).unwrap_err();
        assert_eq!(again.code, "proposal.already_decided");
        assert_eq!(block_on(list_objectives(harness.state())).unwrap().len(), 0);
    }

    #[test]
    fn deciding_or_proposing_with_unknown_ids_and_bad_plans_fails_with_the_cores_codes() {
        let harness = Harness::start();
        let plan = |json: Value| serde_json::from_value::<PlanInput>(json).unwrap();

        assert!(
            block_on(list_proposals(harness.state(), None))
                .unwrap()
                .is_empty()
        );
        let unknown = block_on(edit_proposal(
            harness.state(),
            "ghost".to_owned(),
            plan(json!({"title": "T", "tasks": [{"key": "a", "title": "A"}]})),
        ))
        .unwrap_err();
        assert_eq!(unknown.code, "proposal.not_found");
        for error in [
            block_on(approve_proposal(harness.state(), "ghost".to_owned())).unwrap_err(),
            block_on(reject_proposal(harness.state(), "ghost".to_owned(), None)).unwrap_err(),
        ] {
            assert_eq!(error.code, "proposal.not_found");
        }
        let missing_project = block_on(propose_objective(
            harness.state(),
            "nobody".to_owned(),
            "Add a login page.".to_owned(),
        ))
        .unwrap_err();
        assert_eq!(missing_project.code, "project.not_found");
        // A plan that names a field the planner may not choose never reaches the Core.
        assert!(
            serde_json::from_value::<PlanInput>(json!({
                "title": "T",
                "tasks": [{"key": "a", "title": "A", "paths": ["src"]}],
            }))
            .is_err()
        );
    }

    /// The JSON the UI receives is the contract of ADR 0011 (the MCP tools
    /// answer the same shape): ids, the derived status, and no attempts yet.
    #[test]
    fn a_new_conversation_is_listed_after_the_earlier_ones_and_takes_the_next_objective() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let first = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: project.project_id.clone(),
                title: "First".to_owned(),
                tasks: vec![new_task("a")],
            },
        ))
        .unwrap();
        let started = block_on(create_conversation(harness.state())).unwrap();

        let listed = block_on(list_conversations(harness.state())).unwrap();
        let ids: Vec<&str> = listed
            .iter()
            .map(|conversation| conversation.conversation_id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                first.conversation_id.as_deref().unwrap(),
                started.conversation_id.as_str()
            ]
        );
        let next = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: project.project_id.clone(),
                title: "Next".to_owned(),
                tasks: vec![new_task("b")],
            },
        ))
        .unwrap();
        assert_eq!(
            next.conversation_id.as_deref(),
            Some(started.conversation_id.as_str())
        );
    }

    #[test]
    fn an_objective_is_created_listed_and_cancelled_as_the_dto_contract() {
        let harness = Harness::start();
        let project = new_project(&harness);

        assert_eq!(
            serde_json::to_value(block_on(list_objectives(harness.state())).unwrap()).unwrap(),
            json!([])
        );
        let created = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: project.project_id.clone(),
                title: "Ship it".to_owned(),
                tasks: vec![new_task("a")],
            },
        ))
        .unwrap();

        assert!(is_rfc3339(&created.created_at), "{}", created.created_at);
        let task = &created.tasks[0];
        assert_eq!(
            serde_json::to_value(&created).unwrap(),
            json!({
                "objective_id": created.objective_id,
                "project_id": project.project_id,
                "conversation_id": created.conversation_id,
                "title": "Ship it",
                "status": "RUNNING",
                "flow": {
                    "state": "RUNNING",
                    "generation": 0,
                    "policy": null,
                    "reason": null,
                    "decided_by": null,
                    "changed_at": null,
                },
                "created_at": created.created_at,
                "tasks": [{
                    "task_id": task.task_id,
                    "objective_id": created.objective_id,
                    "title": "Task a",
                    "description": "Do a",
                    "type": "implementation",
                    "status": "READY",
                    "priority": "normal",
                    "dependencies": [],
                    "requirements": [],
                    "outputs": [],
                    "paths": [],
                    "timeout_secs": null,
                    "model": null,
                    "assigned_agent_id": null,
                    "max_retries": 1,
                    "attempts": [],
                    "result": null,
                    "waiting": task.waiting.as_ref().map(|waiting| json!({
                        "code": waiting.code,
                        "message": waiting.message,
                        // The project has no agent, so the Router excluded none.
                        "excluded": [],
                    })),
                    "cause": null,
                    "not_before": null,
                    "created_at": task.created_at,
                    "started_at": null,
                    "finished_at": null,
                    "decisions": [],
                    "reassignments": [],
                    "integration": null,
                }],
            })
        );
        // Nobody can run it, and the Core says why.
        let waiting = task
            .waiting
            .as_ref()
            .expect("a READY task with no agent waits");
        assert!(waiting.code.starts_with("waiting."), "{}", waiting.code);

        let listed = block_on(list_objectives(harness.state())).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].objective_id, created.objective_id);

        let cancelled = block_on(cancel_objective(
            harness.state(),
            created.objective_id.clone(),
        ))
        .unwrap();
        assert_eq!(cancelled.status, "CANCELLED");
        assert_eq!(cancelled.tasks[0].status, "CANCELLED");
        assert_eq!(
            cancelled.tasks[0]
                .cause
                .as_ref()
                .map(|cause| cause.code.as_str()),
            Some("task.cancelled")
        );
        // Idempotent on a task that is already cancelled.
        let again = block_on(cancel_task(harness.state(), task.task_id.clone())).unwrap();
        assert_eq!(again.status, "CANCELLED");
    }

    #[test]
    fn a_cancelled_task_ends_only_that_task_and_unknown_ids_are_user_errors() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let created = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: project.project_id,
                title: "Two".to_owned(),
                tasks: vec![new_task("a"), new_task("b")],
            },
        ))
        .unwrap();

        let cancelled = block_on(cancel_task(
            harness.state(),
            created.tasks[0].task_id.clone(),
        ))
        .unwrap();

        assert_eq!(cancelled.status, "CANCELLED");
        let listed = block_on(list_objectives(harness.state())).unwrap();
        assert_eq!(listed[0].status, "RUNNING");
        assert_eq!(listed[0].tasks[1].status, "READY");
        let unknown_task = block_on(cancel_task(harness.state(), "missing".to_owned()));
        assert_eq!(unknown_task.unwrap_err().code, "task.not_found");
        let unknown_objective = block_on(cancel_objective(harness.state(), "missing".to_owned()));
        assert_eq!(unknown_objective.unwrap_err().code, "objective.not_found");
        let no_project = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: "missing".to_owned(),
                title: "Lost".to_owned(),
                tasks: vec![new_task("a")],
            },
        ));
        assert_eq!(no_project.unwrap_err().code, "project.not_found");
    }

    /// One `tools/call` over HTTP as the user: whether it failed, and its
    /// structured result.
    fn mcp_call(port: u16, token: &str, tool: &str, arguments: Value) -> (bool, Value) {
        use std::io::{Read, Write};
        let body = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        })
        .to_string();
        let request = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
             Authorization: Bearer {token}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(20)))
            .unwrap();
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

    fn full_task(key: &str, depends_on: &[&str]) -> CreateTaskRequest {
        CreateTaskRequest {
            key: key.to_owned(),
            title: format!("Task {key}"),
            description: format!("Do {key}"),
            task_type: None,
            priority: None,
            depends_on: depends_on.iter().map(|key| (*key).to_owned()).collect(),
            assigned_agent_id: None,
            requirements: Vec::new(),
            outputs: vec![format!("out/{key}.txt")],
            paths: vec![format!("src/{key}")],
            timeout_secs: Some(600),
            max_retries: Some(2),
            model: None,
        }
    }

    /// What the window lists, as JSON, without the one field only it has: the
    /// conversation an Objective was given in.
    fn window_objectives(harness: &Harness) -> Value {
        let mut listed =
            serde_json::to_value(block_on(list_objectives(harness.state())).unwrap()).unwrap();
        for objective in listed.as_array_mut().unwrap() {
            objective.as_object_mut().unwrap().remove("conversation_id");
        }
        listed
    }

    fn mcp_objectives(port: u16, token: &str) -> Value {
        let (failed, listed) = mcp_call(port, token, "list_tasks", json!({}));
        assert!(!failed, "{listed}");
        listed["objectives"].clone()
    }

    /// S16: the window and the MCP tools are two views of one Core, so the
    /// same Objectives come out of both field for field, whichever of them
    /// decided what the other sees.
    #[test]
    fn the_window_and_the_mcp_tools_show_the_same_objectives_whoever_decided() {
        let harness =
            Harness::start_with_config(|_| Some(json!({"schema_version": 1, "mcp": {"port": 0}})));
        let (port, token) = harness.mcp();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let created = harness
            .api()
            .create_objective(CreateObjectiveRequest {
                project_id: ProjectId::from_string(project.project_id.clone()),
                title: "Parity".to_owned(),
                tasks: vec![full_task("a", &[]), full_task("b", &["a"])],
            })
            .unwrap();
        let objective_id = created.objective.objective_id().to_string();
        let task_a = created.tasks[0].task.task_id().to_string();
        let same = |what: &str| {
            let window = window_objectives(&harness);
            assert_eq!(window, mcp_objectives(port, &token), "{what}");
            window
        };

        let fresh = same("a new objective");
        assert_eq!(fresh[0]["tasks"][0]["outputs"], json!(["out/a.txt"]));
        assert_eq!(fresh[0]["tasks"][0]["paths"], json!(["src/a"]));
        assert_eq!(fresh[0]["tasks"][0]["timeout_secs"], 600);
        assert_eq!(fresh[0]["tasks"][1]["dependencies"], json!([task_a]));
        assert_eq!(fresh[0]["flow"]["generation"], 0);

        // The MCP client pauses it...
        let (failed, paused) = mcp_call(
            port,
            &token,
            "pause_objective",
            json!({"objective_id": objective_id, "policy": "interrupt", "note": "lunch"}),
        );
        assert!(!failed, "{paused}");
        assert_eq!(paused["objective"]["status"], "PAUSED");
        let after_pause = same("paused over MCP");
        assert_eq!(after_pause[0]["flow"]["generation"], 1);
        assert_eq!(after_pause[0]["flow"]["policy"], "interrupt");
        assert_eq!(after_pause[0]["flow"]["reason"], "lunch");
        assert_eq!(after_pause[0]["flow"]["decided_by"]["origin"], "mcp");
        assert_eq!(
            after_pause[0]["tasks"][0]["waiting"]["code"],
            "waiting.objective_paused"
        );

        // ...moves a Task...
        let (failed, moved) = mcp_call(
            port,
            &token,
            "reassign_task",
            json!({"task_id": task_a, "to_agent_id": agent.agent_id, "note": "closer"}),
        );
        assert!(!failed, "{moved}");
        let after_move = same("moved over MCP");
        assert_eq!(
            after_move[0]["tasks"][0]["assigned_agent_id"],
            agent.agent_id
        );
        assert_eq!(
            after_move[0]["tasks"][0]["reassignments"][0]["reason"],
            "closer"
        );
        assert_eq!(
            after_move[0]["tasks"][0]["reassignments"][0]["to"],
            agent.agent_id
        );

        // ...and the window resumes it.
        let resumed = block_on(resume_objective(
            harness.state(),
            objective_id.clone(),
            None,
        ))
        .unwrap();
        assert_eq!(resumed.status, "RUNNING");
        let after_resume = same("resumed in the window");
        assert_eq!(after_resume[0]["flow"]["generation"], 2);
        assert_eq!(after_resume[0]["flow"]["decided_by"]["origin"], "desktop");

        // Both ends of a repeat are the same repeat.
        let (failed, _) = mcp_call(
            port,
            &token,
            "resume_objective",
            json!({"objective_id": objective_id}),
        );
        assert!(!failed);
        assert_eq!(same("a repeated resume")[0]["flow"]["generation"], 2);

        // Cancelled in the window, the MCP client sees the cause, and refuses
        // to pause what has ended with the code the window gets.
        block_on(cancel_objective(harness.state(), objective_id.clone())).unwrap();
        let ended = same("cancelled in the window");
        assert_eq!(ended[0]["status"], "CANCELLED");
        assert_eq!(ended[0]["tasks"][0]["cause"]["code"], "task.cancelled");
        let (failed, refusal) = mcp_call(
            port,
            &token,
            "pause_objective",
            json!({"objective_id": objective_id}),
        );
        assert!(failed);
        let window_refusal =
            block_on(pause_objective(harness.state(), objective_id, None, None)).unwrap_err();
        assert_eq!(refusal["error"]["code"], window_refusal.code);
        assert_eq!(window_refusal.code, "objective.state_conflict");
    }

    #[test]
    fn the_flow_commands_return_the_objective_and_the_task_as_the_dto_contract() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let created = block_on(create_objective(
            harness.state(),
            NewObjective {
                project_id: project.project_id,
                title: "Flow".to_owned(),
                tasks: vec![new_task("a")],
            },
        ))
        .unwrap();

        let paused = block_on(pause_objective(
            harness.state(),
            created.objective_id.clone(),
            None,
            Some("lunch".to_owned()),
        ))
        .unwrap();
        assert_eq!(paused.status, "PAUSED");
        let flow = serde_json::to_value(&paused).unwrap()["flow"].clone();
        assert!(is_rfc3339(flow["changed_at"].as_str().unwrap()));
        assert_eq!(
            flow,
            json!({
                "state": "PAUSED",
                "generation": 1,
                "policy": "drain",
                "reason": "lunch",
                "decided_by": {"origin": "desktop", "caller": "user"},
                "changed_at": flow["changed_at"],
            })
        );
        assert_eq!(
            paused.tasks[0].waiting.as_ref().map(|waiting| waiting.code),
            Some("waiting.objective_paused")
        );
        // The same decision again is a repeat, and `interrupt` tightens it once.
        let again = block_on(pause_objective(
            harness.state(),
            created.objective_id.clone(),
            None,
            None,
        ))
        .unwrap();
        assert_eq!(again.flow["generation"], 1);
        let tightened = block_on(pause_objective(
            harness.state(),
            created.objective_id.clone(),
            Some(PausePolicy::Interrupt),
            None,
        ))
        .unwrap();
        assert_eq!(tightened.flow["generation"], 2);
        assert_eq!(tightened.flow["policy"], "interrupt");

        let resumed = block_on(resume_objective(
            harness.state(),
            created.objective_id.clone(),
            None,
        ))
        .unwrap();
        assert_eq!(resumed.status, "RUNNING");
        assert_eq!(resumed.flow["state"], "RUNNING");
        assert_eq!(resumed.flow["generation"], 3);
        assert_eq!(resumed.flow["policy"], Value::Null);

        let moved = block_on(reassign_task(
            harness.state(),
            created.tasks[0].task_id.clone(),
            Some(agent.agent_id.clone()),
            None,
            Some("closer".to_owned()),
        ))
        .unwrap();
        assert_eq!(
            moved.assigned_agent_id.as_deref(),
            Some(agent.agent_id.as_str())
        );
        assert_eq!(moved.status, "READY");
        let record = &moved.reassignments[0];
        assert_eq!(record["from"], Value::Null);
        assert_eq!(record["to"], agent.agent_id);
        assert_eq!(record["reason"], "closer");
        assert!(is_rfc3339(record["decided_at"].as_str().unwrap()));
        // The same move again changes nothing.
        let same_move = block_on(reassign_task(
            harness.state(),
            created.tasks[0].task_id.clone(),
            Some(agent.agent_id),
            None,
            None,
        ))
        .unwrap();
        assert_eq!(same_move.reassignments.as_array().map(Vec::len), Some(1));

        assert_eq!(
            block_on(pause_objective(
                harness.state(),
                "missing".to_owned(),
                None,
                None
            ))
            .unwrap_err()
            .code,
            "objective.not_found"
        );
        assert_eq!(
            block_on(resume_objective(
                harness.state(),
                "missing".to_owned(),
                None
            ))
            .unwrap_err()
            .code,
            "objective.not_found"
        );
        assert_eq!(
            block_on(reassign_task(
                harness.state(),
                "missing".to_owned(),
                None,
                None,
                None
            ))
            .unwrap_err()
            .code,
            "task.not_found"
        );
        let stranger = block_on(reassign_task(
            harness.state(),
            created.tasks[0].task_id.clone(),
            Some("missing".to_owned()),
            None,
            None,
        ))
        .unwrap_err();
        assert_eq!(stranger.code, "agent.not_found");
    }

    #[test]
    fn a_core_without_runtime_processes_lists_none() {
        let harness = Harness::start();

        let processes = block_on(list_processes(harness.state())).unwrap();

        assert_eq!(serde_json::to_value(&processes).unwrap(), json!([]));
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

    /// The request omits `interaction` for every caller that predates ADR 0006.
    #[test]
    fn create_agent_takes_the_interaction_mode_and_defaults_to_structured() {
        let request = |extra: Value| {
            let mut base = json!({
                "display_name": "Reviewer",
                "project_id": "project-1",
                "runtime_id": "claude-code",
                "config": {},
            });
            base.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<NewAgent>(base)
        };
        assert_eq!(
            request(json!({})).unwrap().interaction,
            InteractionMode::Structured
        );
        assert_eq!(
            request(json!({"interaction": "terminal"}))
                .unwrap()
                .interaction,
            InteractionMode::Terminal
        );
        assert!(request(json!({"interaction": "tty"})).is_err());

        let harness = Harness::start();
        let project = new_project(&harness);
        let agent = new_agent_in(
            &harness,
            &project,
            "claude-code",
            &[],
            InteractionMode::Terminal,
        )
        .unwrap();
        assert_eq!(agent.interaction, "terminal");
        assert_eq!(agent.state, "CREATED");
        let fetched = block_on(get_agent(harness.state(), agent.agent_id)).unwrap();
        assert_eq!(
            serde_json::to_value(&fetched).unwrap()["interaction"],
            "terminal"
        );
    }

    /// The mode is always named, never implied; the model only when it changes.
    #[test]
    fn update_agent_config_switches_the_mode_of_a_created_agent_and_back() {
        let update = |value: Value| serde_json::from_value::<AgentUpdate>(value);
        let mode_only = update(json!({"interaction": "terminal"})).unwrap();
        assert_eq!(mode_only.interaction, InteractionMode::Terminal);
        assert_eq!(mode_only.model, None);
        assert!(update(json!({})).is_err());
        assert!(update(json!({"interaction": "tty"})).is_err());

        let harness = Harness::start();
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[("model", "sonnet")]).unwrap();
        let switch = |mode: InteractionMode| {
            block_on(update_agent_config(
                harness.state(),
                agent.agent_id.clone(),
                AgentUpdate {
                    interaction: mode,
                    model: None,
                    role: None,
                },
            ))
        };

        let terminal = switch(InteractionMode::Terminal).unwrap();
        assert_eq!(terminal.interaction, "terminal");
        assert_eq!(terminal.state, "CREATED");
        assert_eq!(terminal.display_name, "Reviewer");
        assert_eq!(terminal.config, agent.config);
        let fetched = block_on(get_agent(harness.state(), agent.agent_id.clone())).unwrap();
        assert_eq!(fetched.interaction, "terminal");

        let structured = switch(InteractionMode::Structured).unwrap();
        assert_eq!(structured.interaction, "structured");
        let fetched = block_on(get_agent(harness.state(), agent.agent_id.clone())).unwrap();
        assert_eq!(fetched.interaction, "structured");

        // QUAL-004: the model changes with the mode, and "" goes back to the
        // runtime's default.
        let set_model = |model: &str| {
            block_on(update_agent_config(
                harness.state(),
                agent.agent_id.clone(),
                AgentUpdate {
                    interaction: InteractionMode::Structured,
                    model: Some(model.to_owned()),
                    role: None,
                },
            ))
        };
        let haiku = set_model("haiku").unwrap();
        assert_eq!(haiku.config.get("model").map(String::as_str), Some("haiku"));
        let default = set_model("").unwrap();
        assert!(
            !default.config.contains_key("model"),
            "{:?}",
            default.config
        );

        let unknown = block_on(update_agent_config(
            harness.state(),
            "missing".to_owned(),
            AgentUpdate {
                interaction: InteractionMode::Structured,
                model: None,
                role: None,
            },
        ));
        assert_eq!(unknown.unwrap_err().code, "agent.not_found");
    }

    /// Every runtime Cortex ships but Kilo, Cursor and Antigravity (ADR 0048 to 0050) declares the interactive
    /// terminal (ADR 0006), so the host offers the mode for each, at creation
    /// and on update. The
    /// Core's refusal on a runtime without one is tested in the application
    /// crate, where a runtime without the capability can be registered.
    #[test]
    fn every_shipped_runtime_takes_the_terminal_mode_at_creation_and_on_update() {
        for runtime in ["claude-code", "codex", "opencode"] {
            let harness = Harness::start();
            let project = new_project(&harness);

            let created =
                new_agent_in(&harness, &project, runtime, &[], InteractionMode::Terminal).unwrap();
            assert_eq!(created.interaction, "terminal", "{runtime}");

            let other = Harness::start();
            let other_project = new_project(&other);
            let structured = new_agent(&other, &other_project, runtime, &[]).unwrap();
            let switched = block_on(update_agent_config(
                other.state(),
                structured.agent_id.clone(),
                AgentUpdate {
                    interaction: InteractionMode::Terminal,
                    model: None,
                    role: None,
                },
            ))
            .unwrap();
            assert_eq!(switched.interaction, "terminal", "{runtime}");
            let fetched = block_on(get_agent(other.state(), structured.agent_id)).unwrap();
            assert_eq!(fetched.interaction, "terminal", "{runtime}");
        }
    }

    /// Without a live terminal session there is nothing to attach to, and every
    /// operation that names a session fails closed with the Core's own error.
    #[test]
    fn the_terminal_commands_refuse_an_agent_without_a_live_terminal_session() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let structured = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let terminal = new_agent_in(
            &harness,
            &project,
            "claude-code",
            &[],
            InteractionMode::Terminal,
        )
        .unwrap();
        let session = || "session-1".to_owned();
        let read = |id: &str| {
            block_on(read_terminal(
                harness.state(),
                id.to_owned(),
                session(),
                None,
            ))
        };
        let write = |id: &str, data: &str| {
            block_on(write_terminal(
                harness.state(),
                id.to_owned(),
                session(),
                data.to_owned(),
            ))
        };
        let resize = |id: &str, cols: u16| {
            block_on(resize_terminal(
                harness.state(),
                id.to_owned(),
                session(),
                cols,
                24,
            ))
        };

        for agent in [&structured, &terminal] {
            let info = block_on(agent_terminal(harness.state(), agent.agent_id.clone())).unwrap();
            assert_eq!(serde_json::to_value(&info).unwrap(), Value::Null);
        }
        let id = structured.agent_id.as_str();
        assert_eq!(read(id).unwrap_err().code, "terminal.session_mismatch");
        assert_eq!(
            write(id, "ls").unwrap_err().code,
            "terminal.session_mismatch"
        );
        assert_eq!(
            resize(id, 80).unwrap_err().code,
            "terminal.session_mismatch"
        );
        // The terminal Agent is not READY: a read is quietly over, the rest conflict.
        let id = terminal.agent_id.as_str();
        assert_eq!(
            serde_json::to_value(read(id).unwrap()).unwrap(),
            json!({"data": "", "next": 0, "dropped": 0, "ended": true})
        );
        assert_eq!(write(id, "ls").unwrap_err().code, "agent.state_conflict");
        assert_eq!(resize(id, 80).unwrap_err().code, "agent.state_conflict");
        assert_eq!(write(id, "").unwrap_err().code, "validation.invalid_input");
        assert_eq!(
            resize(id, 10).unwrap_err().code,
            "validation.invalid_terminal_size"
        );
        let unknown = block_on(agent_terminal(harness.state(), "missing".to_owned()));
        assert_eq!(unknown.unwrap_err().code, "agent.not_found");
    }

    /// A real terminal session through the commands: `cmd.exe` stands in for
    /// the CLI (the adapter accepts any configured executable), so bytes cross
    /// the ConPTY, the Core and the DTO. Everything it starts, it stops.
    #[cfg(windows)]
    #[test]
    fn a_terminal_agent_takes_input_and_resize_and_stops_without_leftovers() {
        let comspec = std::path::PathBuf::from(std::env::var_os("ComSpec").unwrap());
        let harness = Harness::start_with_config(|_| {
            Some(json!({
                "schema_version": 1,
                "runtimes": {"claude-code": {"executable": comspec}}
            }))
        });
        let project = new_project(&harness);
        let agent = new_agent_in(
            &harness,
            &project,
            "claude-code",
            &[],
            InteractionMode::Terminal,
        )
        .unwrap();
        let id = agent.agent_id.clone();

        let ready = block_on(start_agent(harness.state(), id.clone())).unwrap();
        assert_eq!(ready.state, "READY");
        let info = block_on(agent_terminal(harness.state(), id.clone()))
            .unwrap()
            .unwrap();
        assert_eq!((info.cols, info.rows), (80, 24));

        block_on(write_terminal(
            harness.state(),
            id.clone(),
            info.session_id.clone(),
            "echo cortex-%OS%\r".to_owned(),
        ))
        .unwrap();
        // The typed line shows `%OS%`; only the command's output shows `Windows_NT`.
        let (agent_id, session_id) = (
            AgentId::from_string(id.clone()),
            SessionId::from_string(info.session_id.clone()),
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let (mut shown, mut after) = (Vec::new(), None);
        while !String::from_utf8_lossy(&shown).contains("cortex-Windows_NT") {
            assert!(std::time::Instant::now() < deadline, "no output in 20 s");
            let slice = harness
                .api()
                .read_terminal(&agent_id, &session_id, after)
                .unwrap();
            shown.extend_from_slice(&slice.data);
            after = Some(slice.next);
        }
        let slice = block_on(read_terminal(
            harness.state(),
            id.clone(),
            info.session_id.clone(),
            None,
        ))
        .unwrap();
        assert!(!slice.data.is_empty() && !slice.ended);

        block_on(resize_terminal(
            harness.state(),
            id.clone(),
            info.session_id.clone(),
            100,
            30,
        ))
        .unwrap();
        let resized = block_on(agent_terminal(harness.state(), id.clone()))
            .unwrap()
            .unwrap();
        assert_eq!((resized.cols, resized.rows), (100, 30));

        let stopped = block_on(stop_agent(harness.state(), id.clone())).unwrap();
        assert_eq!(stopped.state, "STOPPED");
        let gone = block_on(agent_terminal(harness.state(), id)).unwrap();
        assert!(gone.is_none());
        assert!(
            block_on(list_processes(harness.state()))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn core_status_reports_the_phase_and_the_data_dir_of_a_running_core() {
        let harness = Harness::start();
        let data_dir = harness.data_dir().to_string_lossy().into_owned();
        let root = harness.data_dir().parent().unwrap().to_owned();

        // With a known home, the display form is fixed.
        let status = harness.state().status_with_home(root.to_str());
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({
                "version": env!("CARGO_PKG_VERSION"),
                "phase": "READY",
                "startup_error": null,
                "data_dir": data_dir,
                "data_dir_display": format!("~{}Cortex Data", std::path::MAIN_SEPARATOR),
                // The Harness turns the MCP server off: nothing to report about it.
                "mcp": null,
                "mcp_notice": null,
            })
        );

        // The command reports the directory the Core resolved, with the real home.
        let status = block_on(core_status(harness.state())).unwrap();
        assert_eq!(status.data_dir.as_deref(), Some(data_dir.as_str()));
        assert!(status.data_dir_display.is_some());
        assert_eq!(status.phase, Some("READY"));
        assert!(status.mcp.is_none());
    }

    /// With the MCP server on, the status carries its local endpoint and, when
    /// configured, its public origin (an ephemeral port: it never competes
    /// with a real Cortex).
    #[test]
    fn core_status_reports_the_mcp_endpoint_and_the_public_url() {
        let local_only = Harness::start_with_config(|_| {
            Some(json!({ "schema_version": 1, "mcp": { "enabled": true, "port": 0 } }))
        });
        let mcp = block_on(core_status(local_only.state()))
            .unwrap()
            .mcp
            .unwrap();
        assert!(
            mcp.endpoint.starts_with("http://127.0.0.1:"),
            "{}",
            mcp.endpoint
        );
        assert!(mcp.endpoint.ends_with("/mcp"), "{}", mcp.endpoint);
        assert_eq!(mcp.public_url, None);

        let public = Harness::start_with_config(|_| {
            Some(json!({
                "schema_version": 1,
                "mcp": { "enabled": true, "port": 0, "public_url": "https://abc123.example.test" },
            }))
        });
        let status = block_on(core_status(public.state())).unwrap();
        assert_eq!(
            serde_json::to_value(status.mcp.as_ref().unwrap()).unwrap()["public_url"],
            "https://abc123.example.test"
        );
    }

    /// The registration and the authorization request of a remote client, the
    /// way the MCP surface hands them to the Core. Returns the client id.
    fn request_authorization(harness: &Harness, client_name: &str) -> String {
        let client = harness
            .api()
            .register_oauth_client(cortex_application::ClientRegistration {
                client_name: Some(client_name.to_owned()),
                redirect_uris: vec!["https://chatgpt.com/connector/oauth/callback".to_owned()],
                token_endpoint_auth_method: None,
            })
            .unwrap();
        harness
            .api()
            .begin_oauth_authorization(cortex_application::AuthorizationRequest {
                client_id: Some(client.client_id.clone()),
                redirect_uri: Some("https://chatgpt.com/connector/oauth/callback".to_owned()),
                response_type: Some("code".to_owned()),
                code_challenge: Some("E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM".to_owned()),
                code_challenge_method: Some("S256".to_owned()),
                state: Some("state-1".to_owned()),
                scope: Some("cortex".to_owned()),
                resource: None,
            })
            .unwrap();
        client.client_id
    }

    /// The code the browser wait page shows for `request_id`: the only place
    /// it exists, since the window never gets it (ADR 0010).
    fn wait_page_code(harness: &Harness, request_id: &str) -> String {
        match harness
            .api()
            .oauth_authorization_outcome(request_id)
            .unwrap()
        {
            cortex_application::AuthorizationOutcome::Waiting(waiting) => waiting.user_code,
            other => panic!("expected a waiting request, got {other:?}"),
        }
    }

    /// The `request_id` of the only pending request, the way the window gets it.
    fn only_pending_request_id(harness: &Harness) -> String {
        let pending = block_on(list_pending_authorizations(harness.state())).unwrap();
        assert_eq!(pending.len(), 1);
        serde_json::to_value(&pending[0]).unwrap()["request_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn a_fresh_core_has_no_pending_authorizations_and_no_mcp_clients() {
        let harness = Harness::start();

        assert!(
            block_on(list_pending_authorizations(harness.state()))
                .unwrap()
                .is_empty()
        );
        assert!(
            block_on(list_mcp_clients(harness.state()))
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn deciding_or_revoking_an_unknown_id_returns_the_structured_error() {
        let harness = Harness::start();

        let decide = block_on(decide_authorization(
            harness.state(),
            "no-such-request".to_owned(),
            true,
            Some("ABCD-2345".to_owned()),
        ))
        .unwrap_err();
        assert_eq!(decide.code, "oauth.request_not_found");
        assert_eq!(decide.category, ErrorCategoryDto::User);
        assert!(decide.remediation.is_some());
        assert!(!decide.correlation_id.is_empty());

        let revoke = block_on(revoke_mcp_client(
            harness.state(),
            "no-such-client".to_owned(),
        ))
        .unwrap_err();
        assert_eq!(revoke.code, "oauth.client_not_found");
        assert_eq!(revoke.category, ErrorCategoryDto::User);
        assert!(revoke.remediation.is_some());
    }

    /// QA-010: a Core that runs is never reset; nothing is set aside.
    #[test]
    fn reset_configuration_is_refused_while_the_core_runs() {
        let harness = Harness::start();

        let refused = block_on(reset_configuration(
            harness.app.handle().clone(),
            harness.state(),
        ))
        .unwrap_err();

        assert_eq!(refused.code, "config.reset_refused");
        assert!(harness.data_dir().join("config.json").exists());
        assert!(!harness.data_dir().join("config.json.invalid").exists());
    }

    /// SEC-002 from the window: the token starts off, turns on, is copied,
    /// and a regenerated one keeps the switch; the status never carries it.
    #[test]
    fn the_local_token_is_off_turns_on_and_regenerates_from_the_window() {
        let off = Harness::start();
        let refused = block_on(local_token_status(off.state())).unwrap_err();
        assert_eq!(refused.code, "mcp.disabled");
        let harness =
            Harness::start_with_config(|_| Some(json!({"schema_version": 1, "mcp": {"port": 0}})));

        let status = block_on(local_token_status(harness.state())).unwrap();
        assert_eq!(
            serde_json::to_value(&status).unwrap(),
            json!({"enabled": false})
        );
        let on = block_on(set_local_token_enabled(harness.state(), true)).unwrap();
        assert!(on.enabled);
        let first = block_on(reveal_local_token(harness.state())).unwrap();
        assert_eq!(first.len(), 64);

        let regenerated = block_on(regenerate_local_token(harness.state())).unwrap();
        assert!(regenerated.enabled);
        let second = block_on(reveal_local_token(harness.state())).unwrap();
        assert_ne!(first, second);
        assert!(
            harness
                .api()
                .authenticate(cortex_application::Origin::Mcp, Some(&first))
                .is_err()
        );
    }

    /// The whole desktop side of ADR 0010 against a real Core: a request shows
    /// up with the fields the window needs, approving it connects the client,
    /// and revoking removes it. The DTOs are snake_case JSON.
    #[test]
    fn an_authorization_request_is_listed_decided_and_its_client_revoked() {
        let harness = Harness::start();
        let client_id = request_authorization(&harness, "ChatGPT");

        let pending = block_on(list_pending_authorizations(harness.state())).unwrap();
        assert_eq!(pending.len(), 1);
        let json = serde_json::to_value(&pending[0]).unwrap();
        let mut keys: Vec<_> = json.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "client_id",
                "client_name",
                "expires_at",
                "redirect_host",
                "request_id",
                "requested_at"
            ]
        );
        assert_eq!(json["client_id"], json!(client_id));
        assert_eq!(json["client_name"], "ChatGPT");
        assert_eq!(json["redirect_host"], "chatgpt.com");
        assert!(is_rfc3339(json["requested_at"].as_str().unwrap()));
        assert!(is_rfc3339(json["expires_at"].as_str().unwrap()));
        // The secret that names the request never shows up in a debug print.
        let request_id = json["request_id"].as_str().unwrap().to_owned();
        assert!(!request_id.is_empty());
        assert!(!format!("{:?}", pending[0]).contains(&request_id));
        // Neither does the code the browser shows: the window never has it, so
        // it cannot be shown or approved with a click alone.
        let code = wait_page_code(&harness, &request_id);
        assert!(!json.to_string().contains(&code));
        assert!(!format!("{:?}", pending[0]).contains(&code));

        // Nobody is connected until the user approves.
        assert!(
            block_on(list_mcp_clients(harness.state()))
                .unwrap()
                .is_empty()
        );
        block_on(decide_authorization(
            harness.state(),
            request_id.clone(),
            true,
            Some(code),
        ))
        .unwrap();
        assert!(
            block_on(list_pending_authorizations(harness.state()))
                .unwrap()
                .is_empty()
        );
        // Decided already: the same request cannot be decided twice.
        let again = block_on(decide_authorization(
            harness.state(),
            request_id,
            false,
            None,
        ));
        assert_eq!(again.unwrap_err().code, "oauth.request_not_found");

        let clients = block_on(list_mcp_clients(harness.state())).unwrap();
        assert_eq!(clients.len(), 1);
        let json = serde_json::to_value(&clients[0]).unwrap();
        assert_eq!(
            json,
            json!({
                "client_id": client_id,
                "client_name": "ChatGPT",
                "redirect_hosts": ["chatgpt.com"],
                "authorized_at": json["authorized_at"],
            })
        );
        assert!(is_rfc3339(json["authorized_at"].as_str().unwrap()));

        block_on(revoke_mcp_client(harness.state(), client_id.clone())).unwrap();
        assert!(
            block_on(list_mcp_clients(harness.state()))
                .unwrap()
                .is_empty()
        );
        let again = block_on(revoke_mcp_client(harness.state(), client_id));
        assert_eq!(again.unwrap_err().code, "oauth.client_not_found");
    }

    /// A wrong code (or none) refuses with `oauth.code_mismatch` and changes
    /// nothing: the request stays pending and nobody is connected. The right
    /// code, typed loosely, then approves it.
    #[test]
    fn approving_with_a_wrong_or_missing_code_changes_nothing() {
        let harness = Harness::start();
        request_authorization(&harness, "ChatGPT");
        let request_id = only_pending_request_id(&harness);
        let code = wait_page_code(&harness, &request_id);
        let wrong = if code.starts_with('A') {
            "BBBB-BBBB"
        } else {
            "AAAA-AAAA"
        };

        for typed in [Some(wrong.to_owned()), Some(String::new()), None] {
            let error = block_on(decide_authorization(
                harness.state(),
                request_id.clone(),
                true,
                typed,
            ))
            .unwrap_err();
            assert_eq!(error.code, "oauth.code_mismatch");
            assert_eq!(error.category, ErrorCategoryDto::User);
            assert!(error.remediation.is_some());
            assert!(!error.message.contains(&code));
            assert_eq!(only_pending_request_id(&harness), request_id);
            assert!(
                block_on(list_mcp_clients(harness.state()))
                    .unwrap()
                    .is_empty()
            );
        }

        // Case, spaces and hyphens do not matter.
        let loose = format!(" {} ", code.replace('-', " ").to_lowercase());
        block_on(decide_authorization(
            harness.state(),
            request_id,
            true,
            Some(loose),
        ))
        .unwrap();
        assert!(
            block_on(list_pending_authorizations(harness.state()))
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            block_on(list_mcp_clients(harness.state())).unwrap().len(),
            1
        );
    }

    #[test]
    fn denying_a_request_connects_nobody() {
        let harness = Harness::start();
        request_authorization(&harness, "ChatGPT");
        let request_id = only_pending_request_id(&harness);

        block_on(decide_authorization(
            harness.state(),
            request_id,
            false,
            None,
        ))
        .unwrap();

        assert!(
            block_on(list_pending_authorizations(harness.state()))
                .unwrap()
                .is_empty()
        );
        assert!(
            block_on(list_mcp_clients(harness.state()))
                .unwrap()
                .is_empty()
        );
    }

    /// The window learns of a request, a decision and a revocation from the
    /// bridge, as the same `CortexEventDto` as every other event.
    #[test]
    fn the_bridge_forwards_the_three_mcp_events() {
        let harness = Harness::start();
        let (sender, receiver) = mpsc::channel();
        harness.app.listen(EVENT_NAME, move |event| {
            sender
                .send(serde_json::from_str::<Value>(event.payload()).unwrap())
                .unwrap();
        });
        harness.state().forward_events(harness.app.handle().clone());

        let client_id = request_authorization(&harness, "ChatGPT");
        let request_id = only_pending_request_id(&harness);
        let code = wait_page_code(&harness, &request_id);
        block_on(decide_authorization(
            harness.state(),
            request_id,
            true,
            Some(code),
        ))
        .unwrap();
        block_on(revoke_mcp_client(harness.state(), client_id.clone())).unwrap();

        let events: Vec<Value> = receiver.try_iter().collect();
        let types: Vec<_> = events
            .iter()
            .map(|event| event["event_type"].as_str().unwrap())
            .collect();
        assert_eq!(
            types,
            [
                "mcp.authorization_requested",
                "mcp.authorization_decided",
                "mcp.client_revoked"
            ]
        );
        assert_eq!(events[1]["payload"]["client_id"], json!(client_id));
        assert_eq!(events[1]["payload"]["approved"], json!(true));
        assert_eq!(events[2]["payload"]["client_id"], json!(client_id));
    }

    #[test]
    fn hooks_and_behaviours_are_listed_with_what_they_decide_for_an_agent() {
        let harness = Harness::start_with_config(|root| {
            let data = root.join("Cortex Data");
            std::fs::create_dir_all(&data).unwrap();
            let hooks = json!({"schema_version": 1, "hooks": [
                {"name": "done", "scope": "global", "trigger": "task.completed",
                 "filter": {"task_type": "test"},
                 "action": {"type": "notify", "message": "A test passed"}},
                {"name": "shell", "scope": "global", "trigger": "task.completed",
                 "action": {"type": "run_command", "command": "x"}}
            ]});
            let behaviors = json!({"schema_version": 1, "behaviors": [
                {"name": "patient", "scope": "global",
                 "retry": {"max_retries": 3, "backoff_ms": 1000, "retry_on": ["crashed"]},
                 "idle": {"release_after_secs": 600},
                 "permissions": {"git.force_push": "allow"}}
            ]});
            std::fs::write(data.join("hooks.json"), hooks.to_string()).unwrap();
            std::fs::write(data.join("behaviors.json"), behaviors.to_string()).unwrap();
            None
        });

        let hooks = serde_json::to_value(block_on(list_hooks(harness.state())).unwrap()).unwrap();
        assert_eq!(
            hooks["hooks"],
            json!([{
                "name": "done", "scope": {"kind": "global", "target": null}, "enabled": true,
                "trigger": "task.completed", "order": 0,
                "filter": [{"field": "task_type", "value": "test"}],
                "action": {"kind": "notify", "text": "A test passed", "agent_id": null,
                           "task_type": null, "priority": null},
                "timeout_ms": 10000
            }])
        );
        assert_eq!(hooks["invalid"][0]["name"], "shell");
        assert_eq!(hooks["runs"], json!([]));

        let project = block_on(create_project(
            harness.state(),
            NewProject {
                name: "Demo".to_owned(),
                root_path: harness.project_dir().display().to_string(),
            },
        ))
        .unwrap();
        let agent = harness
            .api()
            .create_agent(CreateAgentRequest {
                display_name: "Coder".to_owned(),
                project_id: ProjectId::from_string(project.project_id.clone()),
                runtime_id: "claude-code".to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        let behaviors = serde_json::to_value(
            block_on(list_behaviors(
                harness.state(),
                Some(agent.agent_id().as_str().to_owned()),
            ))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(
            behaviors["behaviors"][0]["settings"],
            json!([
                {"field": "retry.max_retries", "value": "3"},
                {"field": "retry.backoff_ms", "value": "1000 ms"},
                {"field": "retry.retry_on", "value": "crashed"},
                {"field": "idle.release_after_secs", "value": "600 s"}
            ])
        );
        assert_eq!(
            behaviors["ignored_permissions"][0]["critical"],
            json!(["git.force_push"])
        );
        let effective = &behaviors["effective"];
        assert_eq!(effective["review_enforced"], false);
        assert_eq!(
            effective["settings"][0],
            json!({"field": "retry.max_retries", "value": "3", "level": "global", "behavior": "patient"})
        );
        assert_eq!(
            effective["settings"][2],
            json!({"field": "retry.max_backoff_ms", "value": "60000 ms", "level": "default", "behavior": null})
        );
        assert!(crate::events::is_forwarded("hook.executed"));
        assert!(crate::events::is_forwarded("hook.failed"));
    }

    /// A skill folder in the global skills directory of the Core's data directory.
    fn write_global_skill(harness: &Harness, folder: &str, manifest: &Value) {
        let dir = harness.data_dir().join("skills").join(folder);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("skill.json"), manifest.to_string()).unwrap();
        std::fs::write(dir.join("SKILL.md"), "Review every change.").unwrap();
    }

    #[test]
    fn skills_are_listed_enabled_and_resolved_for_an_agent() {
        let harness = Harness::start();
        let empty = block_on(list_skills(harness.state(), None)).unwrap();
        assert_eq!(
            serde_json::to_value(&empty).unwrap(),
            json!({"skills": [], "invalid": [], "conflicts": [], "effective": null})
        );

        let manifest = |name: &str| json!({"name": name, "version": "1.0.0", "description": "Guidance", "scope": "global"});
        write_global_skill(&harness, "review", &manifest("review"));
        let mut broken = manifest("broken");
        broken["permissions"] = json!([]);
        write_global_skill(&harness, "broken", &broken);

        let listed = block_on(list_skills(harness.state(), None)).unwrap();
        assert_eq!(listed.skills.len(), 1, "{listed:?}");
        let skill = &listed.skills[0];
        assert_eq!(skill.skill_id, "global/review");
        // Skills are on by default (WIT-61).
        assert_eq!(skill.state, "enabled");
        assert_eq!(skill.approved_version, None);
        assert_eq!(
            (skill.scope.kind, skill.scope.target.as_deref()),
            ("global", None)
        );
        assert_eq!(
            (skill.origin.kind, skill.origin.project_id.as_deref()),
            ("global", None)
        );
        assert_eq!(listed.invalid.len(), 1, "{listed:?}");
        assert_eq!(listed.invalid[0].skill_id, "global/broken");
        assert!(!listed.invalid[0].problem.is_empty());
        assert!(listed.effective.is_none());

        block_on(set_skill_enabled(
            harness.state(),
            "global/review".to_owned(),
            Some(skill.fingerprint.clone()),
        ))
        .unwrap();
        let enabled = block_on(list_skills(harness.state(), None)).unwrap();
        assert_eq!(enabled.skills[0].state, "enabled");

        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let resolved =
            block_on(list_skills(harness.state(), Some(agent.agent_id.clone()))).unwrap();
        let effective = resolved.effective.expect("an Agent was named");
        assert_eq!(effective.agent_id, agent.agent_id);
        assert_eq!(effective.skills.len(), 1);
        assert_eq!(effective.skills[0].skill_id, "global/review");
        assert!(effective.skills[0].related_skill_ids.is_empty());

        block_on(set_skill_enabled(
            harness.state(),
            "global/review".to_owned(),
            None,
        ))
        .unwrap();
        let disabled = block_on(list_skills(harness.state(), None)).unwrap();
        assert_eq!(disabled.skills[0].state, "disabled");
    }

    #[test]
    fn skill_commands_reject_unknown_ids_with_the_core_error() {
        let harness = Harness::start();
        write_global_skill(
            &harness,
            "broken",
            &json!({"name": "broken", "version": "1.0.0", "description": "Guidance", "scope": "global", "permissions": []}),
        );

        let unknown = block_on(set_skill_enabled(
            harness.state(),
            "global/nope".to_owned(),
            Some("any".to_owned()),
        ))
        .unwrap_err();
        assert_eq!(unknown.code, "skill.not_found");
        let invalid = block_on(set_skill_enabled(
            harness.state(),
            "global/broken".to_owned(),
            Some("any".to_owned()),
        ))
        .unwrap_err();
        assert_eq!(invalid.code, "skill.invalid_manifest");
        let no_agent = block_on(list_skills(
            harness.state(),
            Some("no-such-agent".to_owned()),
        ))
        .unwrap_err();
        assert_eq!(no_agent.code, "agent.not_found");
    }

    #[test]
    fn a_project_is_inspected_reviewed_and_removed_through_the_commands() {
        let harness = Harness::start();
        let dir = harness.project_dir();
        std::fs::write(dir.join("AGENTS.md"), "# Rules\n- run the tests\n").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"x\"\n").unwrap();
        std::fs::write(
            dir.join(".env"),
            "TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        )
        .unwrap();
        let project = new_project(&harness);
        let id = || project.project_id.clone();

        let first = block_on(inspect_project(harness.state(), id())).unwrap();

        let shown = serde_json::to_value(&first).unwrap();
        assert_eq!(shown["project"]["project_id"], project.project_id);
        assert_eq!(shown["access"], "readable");
        assert_eq!(shown["access_reason"], Value::Null);
        assert_eq!(shown["stack"][0]["name"], "Rust");
        assert_eq!(shown["stack"][0]["kind"], "language");
        assert_eq!(shown["stack"][0]["evidence"], json!(["Cargo.toml"]));
        let file = &shown["instructions"][0];
        assert_eq!(file["path"], "AGENTS.md");
        assert_eq!(file["state"], "pending");
        assert_eq!(file["folder"], "");
        assert_eq!(file["preview"], "# Rules\n- run the tests\n");
        assert_eq!(file["problem"], Value::Null);
        assert_eq!(shown["instructions"].as_array().unwrap().len(), 1);
        assert_eq!(shown["limits"]["instruction_kib"], 32);
        assert_eq!(shown["agents"], 0);
        assert!(!shown.to_string().contains("ghp_abc"), "{shown}");
        let fingerprint = first.instructions[0].fingerprint.clone();

        block_on(set_project_instruction(
            harness.state(),
            id(),
            "AGENTS.md".to_owned(),
            Some(fingerprint.clone()),
        ))
        .unwrap();
        let included = block_on(inspect_project(harness.state(), id())).unwrap();
        assert_eq!(included.instructions[0].state, "included");
        let stale = block_on(set_project_instruction(
            harness.state(),
            id(),
            "AGENTS.md".to_owned(),
            Some("stale".to_owned()),
        ))
        .unwrap_err();
        assert_eq!(stale.code, "instruction.changed_since_listed");
        block_on(set_project_instruction(
            harness.state(),
            id(),
            "AGENTS.md".to_owned(),
            None,
        ))
        .unwrap();
        let excluded = block_on(inspect_project(harness.state(), id())).unwrap();
        assert_eq!(excluded.instructions[0].state, "excluded");
        let missing = block_on(set_project_instruction(
            harness.state(),
            id(),
            "docs/AGENTS.md".to_owned(),
            None,
        ))
        .unwrap_err();
        assert_eq!(missing.code, "instruction.not_found");

        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let in_use = block_on(remove_project(harness.state(), id())).unwrap_err();
        assert_eq!(in_use.code, "project.in_use");
        assert_eq!(
            block_on(inspect_project(harness.state(), id()))
                .unwrap()
                .agents,
            1
        );
        block_on(remove_agent(harness.state(), agent.agent_id.clone())).unwrap();
        block_on(remove_project(harness.state(), id())).unwrap();

        assert!(block_on(list_projects(harness.state())).unwrap().is_empty());
        assert!(
            dir.join("AGENTS.md").is_file(),
            "the folder is never touched"
        );
        let gone = block_on(inspect_project(harness.state(), id())).unwrap_err();
        assert_eq!(gone.code, "project.not_found");
    }

    #[test]
    fn a_folder_that_vanished_is_an_answer_and_the_repository_has_a_state() {
        let harness = Harness::start();
        let dir = harness.project_dir();
        let project = new_project(&harness);
        std::fs::remove_dir_all(&dir).unwrap();

        let insights =
            block_on(inspect_project(harness.state(), project.project_id.clone())).unwrap();

        let shown = serde_json::to_value(&insights).unwrap();
        assert_eq!(shown["access"], "missing");
        assert_eq!(shown["repository"]["state"], "none");
        assert_eq!(shown["repository"]["changes"], Value::Null);
        assert_eq!(shown["instructions"], json!([]));
        assert_eq!(shown["stack"], json!([]));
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
        app.manage(CoreState::unavailable(&startup_error, None));
        let state = || app.state::<CoreState>();

        let status = block_on(core_status(state())).unwrap();
        assert_eq!(status.phase, None);
        assert_eq!(status.data_dir, None);
        assert_eq!(status.data_dir_display, None);
        assert!(status.mcp.is_none());
        let reported = status.startup_error.unwrap();
        assert_eq!(reported.code, startup_error.code());
        assert_eq!(
            reported.correlation_id,
            startup_error.correlation_id().to_string()
        );

        let rejections = [
            block_on(list_projects(state())).map(drop),
            block_on(get_agent(state(), "a".to_owned())).map(drop),
            block_on(update_agent_config(
                state(),
                "a".to_owned(),
                AgentUpdate {
                    interaction: InteractionMode::Terminal,
                    model: None,
                    role: None,
                },
            ))
            .map(drop),
            block_on(start_agent(state(), "a".to_owned())).map(drop),
            block_on(restart_agent(state(), "a".to_owned())).map(drop),
            block_on(list_processes(state())).map(drop),
            block_on(list_objectives(state())).map(drop),
            block_on(create_objective(
                state(),
                NewObjective {
                    project_id: "p".to_owned(),
                    title: "t".to_owned(),
                    tasks: vec![new_task("a")],
                },
            ))
            .map(drop),
            block_on(cancel_task(state(), "t".to_owned())).map(drop),
            block_on(cancel_objective(state(), "o".to_owned())).map(drop),
            block_on(send_to_agent(state(), "a".to_owned(), "hi".to_owned(), None, None)),
            block_on(agent_output(state(), "a".to_owned(), None)).map(drop),
            block_on(agent_terminal(state(), "a".to_owned())).map(drop),
            block_on(read_terminal(state(), "a".to_owned(), "s".to_owned(), None)).map(drop),
            block_on(write_terminal(
                state(),
                "a".to_owned(),
                "s".to_owned(),
                "x".to_owned(),
            )),
            block_on(resize_terminal(
                state(),
                "a".to_owned(),
                "s".to_owned(),
                80,
                24,
            )),
            block_on(list_pending_authorizations(state())).map(drop),
            block_on(decide_authorization(
                state(),
                "r".to_owned(),
                true,
                Some("ABCD-2345".to_owned()),
            )),
            block_on(list_mcp_clients(state())).map(drop),
            block_on(revoke_mcp_client(state(), "c".to_owned())),
            block_on(local_token_status(state())).map(drop),
            block_on(set_local_token_enabled(state(), true)).map(drop),
            block_on(regenerate_local_token(state())).map(drop),
            block_on(reveal_local_token(state())).map(drop),
            block_on(list_skills(state(), None)).map(drop),
            block_on(set_skill_enabled(state(), "global/s".to_owned(), None)),
            block_on(inspect_project(state(), "p".to_owned())).map(drop),
            block_on(set_project_instruction(
                state(),
                "p".to_owned(),
                "AGENTS.md".to_owned(),
                None,
            )),
            block_on(remove_project(state(), "p".to_owned())),
        ];
        for rejection in rejections {
            let error = rejection.unwrap_err();
            assert_eq!(error.code, startup_error.code());
            assert_eq!(error.message, startup_error.message());
        }
    }

    /// The bridge emits `agent.created` and `agent.state_changed` as
    /// `CortexEventDto` on `cortex://event` and nothing else the Core publishes
    /// (a start that fails before the launch has no process, so no `process.*`).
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

    fn switch(harness: &Harness, path: &Path) -> Result<WorkspaceSwitchDto, ErrorDto> {
        block_on(switch_workspace(
            harness.app.handle().clone(),
            harness.state(),
            path.to_string_lossy().into_owned(),
        ))
    }

    fn agent_ids(harness: &Harness) -> Vec<String> {
        block_on(list_agents(harness.state()))
            .unwrap()
            .into_iter()
            .map(|agent| agent.agent_id)
            .collect()
    }

    #[test]
    fn a_workspace_switch_moves_the_core_and_each_workspace_keeps_its_agents() {
        let harness = Harness::start();
        let (sender, receiver) = mpsc::channel();
        harness.app.listen(EVENT_NAME, move |event| {
            sender
                .send(serde_json::from_str::<Value>(event.payload()).unwrap())
                .unwrap();
        });
        harness.state().forward_events(harness.app.handle().clone());
        let project = new_project(&harness);
        let agent = new_agent(&harness, &project, "claude-code", &[]).unwrap();
        let second = harness.other_workspace("Second");

        // Quoted, as Explorer's "Copy as path" puts it on the clipboard.
        let switched = block_on(switch_workspace(
            harness.app.handle().clone(),
            harness.state(),
            format!(" \"{}\" ", second.display()),
        ))
        .unwrap();
        assert!(switched.error.is_none());
        assert_eq!(switched.status.phase, Some("READY"));
        assert_eq!(
            switched.status.data_dir.as_deref(),
            second.join(".cortex").to_str(),
            "the status names the new workspace"
        );
        assert!(agent_ids(&harness).is_empty());
        let workspaces = block_on(list_workspaces(harness.state())).unwrap();
        assert!(workspaces.remembered);
        let recent: Vec<_> = workspaces.recent.into_iter().map(|w| w.path).collect();
        assert_eq!(recent, [harness.data_dir().to_string_lossy()]);

        // The bridge now forwards the events of the new Core.
        receiver.try_iter().for_each(drop);
        let other = new_agent(&harness, &new_project(&harness), "claude-code", &[]).unwrap();
        let created: Vec<Value> = receiver
            .try_iter()
            .filter(|event| event["event_type"] == "agent.created")
            .collect();
        assert_eq!(created.len(), 1);
        assert_eq!(created[0]["payload"]["agent_id"], json!(other.agent_id));

        let back = switch(&harness, &harness.data_dir()).unwrap();
        assert!(back.error.is_none());
        assert_eq!(agent_ids(&harness), [agent.agent_id]);
    }

    #[test]
    fn a_refused_switch_leaves_the_core_as_it_was() {
        let harness = Harness::start();
        // The `.cortex` folder of a project holds other content: no workspace.
        let project_dir = harness.project_dir();
        let cortex_dir = project_dir.join(".cortex");
        std::fs::create_dir_all(&cortex_dir).unwrap();
        std::fs::write(cortex_dir.join("README.md"), "# Demo").unwrap();

        let error = switch(&harness, &project_dir).unwrap_err();
        assert_eq!(error.code, "workspace.not_a_workspace");
        assert_eq!(error.category, ErrorCategoryDto::User);
        let status = harness.state().status();
        assert_eq!(status.phase, Some("READY"));
        assert_eq!(status.data_dir.as_deref(), harness.data_dir().to_str());
        assert!(!cortex_dir.join("config.json").exists());
    }

    #[test]
    fn the_exit_shuts_down_the_core_a_switch_started_and_no_switch_follows_it() {
        let harness = Harness::start();
        let second = harness.other_workspace("Second");
        switch(&harness, &second).unwrap();

        harness.state().shutdown().unwrap();
        assert_eq!(harness.state().status().phase, Some("STOPPED"));
        for data_dir in [harness.data_dir(), second.join(".cortex")] {
            let core = cortex_bootstrap::start_isolated(BootOptions {
                data_dir: Some(data_dir),
            })
            .expect("the workspace is free");
            core.shutdown().unwrap();
        }
        let error = switch(&harness, &harness.data_dir()).unwrap_err();
        assert_eq!(error.code, "workspace.closing");
    }

    /// The Settings the Core reads (S13.1): defaults, the registry's models,
    /// the router's state, and a change applied and kept.
    #[test]
    fn settings_serialize_as_the_screen_reads_them_and_a_change_is_kept() {
        let harness = Harness::start();

        let settings = block_on(get_settings(harness.state())).unwrap();
        assert_eq!(
            serde_json::to_value(&settings).unwrap(),
            json!({
                "automatic_decisions": false,
                "default_model": "sonnet",
                // Claude Code is the runtime that switches models.
                "models": ["sonnet", "opus", "haiku", "fable"],
                "router": {
                    "name": null,
                    "state": "not_configured",
                    "detail": "No model router is configured in config.json.",
                },
                "problem": null,
            })
        );

        let changed = block_on(update_settings(harness.state(), true, "opus".to_owned())).unwrap();
        assert!(changed.automatic_decisions);
        assert_eq!(changed.default_model, "opus");
        let stored: Value = serde_json::from_str(
            &std::fs::read_to_string(harness.data_dir().join("settings.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(
            stored,
            json!({"schema_version": 1, "automatic_decisions": true, "default_model": "opus"})
        );

        let error =
            block_on(update_settings(harness.state(), false, "gpt-5".to_owned())).unwrap_err();
        assert_eq!(error.code, "settings.invalid");
        assert_eq!(error.category, ErrorCategoryDto::User);
    }

    #[test]
    fn approvals_start_empty_and_an_unknown_one_is_a_user_error() {
        let harness = Harness::start();

        assert!(
            block_on(list_approvals(harness.state()))
                .unwrap()
                .is_empty()
        );
        let error = block_on(decide_approval(
            harness.state(),
            "approval-missing".to_owned(),
            true,
        ))
        .unwrap_err();
        assert_eq!(error.code, "approval.not_found");
    }

    fn preferences(default_workspace: Option<String>) -> PreferencesUpdate {
        PreferencesUpdate {
            notify_task_completed: false,
            notify_task_failed: true,
            notify_approval_required: true,
            default_workspace,
            card_width: 320,
            card_height: 300,
            launch_at_sign_in: false,
        }
    }

    #[test]
    fn the_activation_code_is_kept_for_the_install_and_a_malformed_one_is_refused() {
        let harness = Harness::start();
        assert_eq!(harness.state().beta_access_token().unwrap(), None);

        assert!(
            harness
                .state()
                .store_beta_access_token("too short")
                .is_err()
        );
        assert_eq!(harness.state().beta_access_token().unwrap(), None);

        let code = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";
        // QA S-01: a code the beta service refuses is not kept.
        let refused = harness.state().activate_beta(code, |_| {
            Err(CortexError::new(
                "beta.code_rejected",
                cortex_application::ErrorCategory::User,
                "refused",
                &cortex_bootstrap::new_correlation_id(),
            ))
        });
        assert_eq!(refused.unwrap_err().code, "beta.code_rejected");
        assert_eq!(harness.state().beta_access_token().unwrap(), None);
        harness.state().activate_beta(code, |_| Ok(())).unwrap();
        assert_eq!(
            harness.state().beta_access_token().unwrap().as_deref(),
            Some(code)
        );
    }

    /// Feedback is sent from the WebView, so its content policy must allow the beta API, and no wider host.
    #[test]
    fn the_content_policy_lets_the_page_reach_the_beta_api_and_nothing_wider() {
        let config = include_str!("../tauri.conf.json");
        assert!(config.contains(
            "connect-src ipc: http://ipc.localhost https://eooxtbkemotkrgvalman.supabase.co\""
        ));
        assert!(!config.contains("connect-src *"));
    }

    /// The profile picture reaches the page as a `data:` URI fetched by Rust, so no avatar host is allowed.
    #[test]
    fn the_content_policy_allows_data_images_and_no_avatar_host() {
        let config = include_str!("../tauri.conf.json");
        let img_src = config
            .split("img-src")
            .nth(1)
            .and_then(|rest| rest.split(';').next())
            .unwrap();
        assert!(img_src.split_whitespace().any(|source| source == "data:"));
        for host in ["googleusercontent", "githubusercontent"] {
            assert!(!config.contains(host), "{host}");
        }
    }

    #[test]
    fn the_feedback_reminder_is_asked_once_per_launch() {
        let asked = AtomicBool::new(false);
        let mut decided = 0;
        assert!(ask_once(&asked, || {
            decided += 1;
            true
        }));
        assert!(!ask_once(&asked, || {
            decided += 1;
            true
        }));
        assert_eq!(decided, 1);
    }

    #[test]
    fn a_settings_save_keeps_the_feedback_reminder_state_and_a_submission_stays() {
        let harness = Harness::start();
        assert!(
            !harness.state().feedback_invitation_due(),
            "the first launch invites no one"
        );
        assert!(
            harness.state().feedback_invitation_due(),
            "a later launch invites"
        );

        block_on(update_preferences(harness.state(), preferences(None))).unwrap();
        assert!(
            harness.state().feedback_invitation_due(),
            "saving the form keeps the invitation due"
        );

        harness.state().record_feedback_submitted().unwrap();
        block_on(update_preferences(harness.state(), preferences(None))).unwrap();
        assert!(
            !harness.state().feedback_invitation_due(),
            "a confirmed submission survives a settings save"
        );
    }

    /// The progress of the getting-started guide (WIT-28): a step is kept and read back through the commands, and an
    /// answer outside the closed vocabulary is refused with the Core's code.
    #[test]
    fn the_guide_progress_is_kept_through_the_commands_and_a_foreign_answer_is_refused() {
        let harness = Harness::start();
        let change = |value: serde_json::Value| -> OnboardingChange {
            serde_json::from_value(value).unwrap()
        };

        let fresh = block_on(get_onboarding(harness.state())).unwrap();
        assert!(!fresh.started && fresh.remembered);

        let saved = block_on(update_onboarding(
            harness.state(),
            change(json!({"kind": "answer", "question": "work_style", "values": ["console"]})),
        ))
        .unwrap();
        assert!(saved.started);
        let again = block_on(get_onboarding(harness.state())).unwrap();
        assert_eq!(again, saved, "what was kept is what is read back");

        let error = block_on(update_onboarding(
            harness.state(),
            change(json!({"kind": "answer", "question": "work_style", "values": ["vim"]})),
        ))
        .unwrap_err();
        assert_eq!(error.code, "onboarding.invalid_answer");
    }

    /// The per-user preferences (S13.1): kept beside the workspace history,
    /// a default workspace checked and never opened, and the sign-in entry
    /// read back from the registry (a test key, never the real `Run`).
    #[test]
    fn preferences_are_kept_beside_the_history_and_a_bad_default_workspace_changes_nothing() {
        let harness = Harness::start();

        let initial = block_on(get_preferences(harness.state())).unwrap();
        assert_eq!(
            serde_json::to_value(&initial).unwrap(),
            json!({
                "notify_task_completed": true,
                "notify_task_failed": true,
                "notify_approval_required": true,
                "default_workspace": null,
                "default_workspace_missing": false,
                "card_width": 320,
                "card_height": 300,
                "launch_at_sign_in": false,
                "remembered": true,
                "logs_dir": harness.data_dir().join("logs").to_string_lossy(),
            })
        );

        let next = harness.project_dir().with_file_name("Next Workspace");
        let saved = block_on(update_preferences(
            harness.state(),
            preferences(Some(next.to_string_lossy().into_owned())),
        ))
        .unwrap();
        assert!(!saved.notify_task_completed);
        assert_eq!(saved.default_workspace.as_deref(), next.to_str());
        assert!(!saved.launch_at_sign_in);
        assert!(!next.exists(), "the default workspace is not opened now");
        assert!(
            saved.default_workspace_missing,
            "QUAL-006: Settings says so"
        );
        assert_eq!(
            harness.state().status().data_dir.as_deref(),
            harness.data_dir().to_str(),
            "the workspace that runs stays"
        );
        assert_eq!(
            block_on(get_preferences(harness.state()))
                .unwrap()
                .default_workspace,
            saved.default_workspace
        );

        // A folder with a project in it is not a workspace.
        let project = harness.project_dir();
        std::fs::write(project.join("main.rs"), "").unwrap();
        let error = block_on(update_preferences(
            harness.state(),
            preferences(Some(project.to_string_lossy().into_owned())),
        ))
        .unwrap_err();
        assert_eq!(error.code, "preferences.invalid_workspace");
        assert_eq!(
            block_on(get_preferences(harness.state()))
                .unwrap()
                .default_workspace,
            saved.default_workspace,
            "nothing changed"
        );

        // Blank clears it.
        let cleared = block_on(update_preferences(
            harness.state(),
            preferences(Some("  ".to_owned())),
        ))
        .unwrap();
        assert_eq!(cleared.default_workspace, None);

        // A card size outside the range the Settings page offers is kept inside it.
        let narrow = block_on(update_preferences(
            harness.state(),
            PreferencesUpdate {
                card_width: 10,
                ..preferences(None)
            },
        ))
        .unwrap();
        assert_eq!((narrow.card_width, narrow.card_height), (280, 300));
    }

    /// Without a saved session the account is signed out, found without reaching the account service, and a
    /// provider other than Google or GitHub is refused before any browser opens.
    #[test]
    fn the_account_is_signed_out_without_a_session_and_an_unknown_provider_is_refused() {
        let harness = Harness::start();

        let account = block_on(account_status(harness.state())).unwrap();
        assert_eq!(
            serde_json::to_value(&account).unwrap(),
            json!({
                "state": "signed_out",
                "remembered": false,
                "expired": false,
                "profile": null,
            })
        );

        let error = block_on(sign_in(harness.state(), "gitlab".to_owned())).unwrap_err();
        assert_eq!(error.code, "auth.unknown_provider");
        assert_eq!(error.category, ErrorCategoryDto::User);
        let error = block_on(link_identity(harness.state(), "Google ".to_owned())).unwrap_err();
        assert_eq!(error.code, "auth.unknown_provider");
        assert!(!block_on(cancel_sign_in(harness.state())).unwrap());
    }
}

#[cfg(test)]
mod download_link_tests {
    use super::is_download_link;

    #[test]
    fn only_the_app_download_links_open() {
        assert!(is_download_link("https://github.com/C-rtex-ai/Cortex-Edit/releases/download/Installers/Cortex-Edit.Setup.0.1.0.exe"));
        assert!(is_download_link("https://eooxtbkemotkrgvalman.supabase.co/storage/v1/object/sign/beta-installers/mycortex_0.1.0_x64-setup.exe?token=t&download=x.exe"));
        assert!(!is_download_link("https://github.com/C-rtex-ai/Cortex-Core"));
        assert!(!is_download_link("https://eooxtbkemotkrgvalman.supabase.co/storage/v1/object/public/beta-installers/x.exe"));
        assert!(!is_download_link("file:///C:/Windows/System32/calc.exe"));
    }
}

#[cfg(test)]
mod github_tests {
    use std::process::Command;

    use serde_json::{Value, json};
    use tauri::async_runtime::block_on;

    use super::*;
    use crate::dto::ErrorCategoryDto;
    use crate::test_support::Harness;

    fn json_of<T: serde::Serialize>(value: &T) -> Value {
        serde_json::to_value(value).unwrap()
    }

    fn git(dir: &std::path::Path, args: &[&str]) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(["-c", "commit.gpgsign=false", "-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .is_ok_and(|output| output.status.success())
    }

    fn new_project(harness: &Harness) -> ProjectDto {
        let request = NewProject {
            name: "Demo".to_owned(),
            root_path: harness.project_dir().to_string_lossy().into_owned(),
        };
        block_on(create_project(harness.state(), request)).unwrap()
    }

    /// GitHub is its own authorization, opt-in, with a fixed read-only consent; the account does not carry it.
    #[test]
    fn github_is_off_until_connected_and_a_build_without_an_app_says_so() {
        let harness = Harness::start();

        assert_eq!(
            json_of(&block_on(github_status(harness.state())).unwrap()),
            json!({
                "state": "not_connected",
                "login": null,
                "remembered": false,
                "permissions": [{"name": "metadata", "level": "read"}],
                "writes": false,
                "revoke_url": "https://github.com/settings/apps/authorizations",
            })
        );
        let failure = block_on(github_begin_connect(harness.state())).unwrap_err();
        assert_eq!(failure.code, "github.not_configured");
        assert_eq!(failure.category, ErrorCategoryDto::Integration);
        assert!(!block_on(github_cancel(harness.state())).unwrap());
        // Nothing to list without a connection, and the account says nothing of GitHub repositories.
        for failure in [
            block_on(github_repositories(harness.state()))
                .map(drop)
                .unwrap_err(),
            block_on(github_branches(harness.state(), "acme/widgets".to_owned()))
                .map(drop)
                .unwrap_err(),
        ] {
            assert_eq!(failure.code, "github.not_connected");
            assert_eq!(failure.category, ErrorCategoryDto::User);
        }
        let account = json_of(&block_on(account_status(harness.state())).unwrap());
        assert!(account.get("githubRepositories").is_none(), "{account}");
        assert_eq!(account["state"], "signed_out");
        // Disconnecting when nothing is connected is fine and changes nothing.
        let view = json_of(&block_on(github_disconnect(harness.state())).unwrap());
        assert_eq!(view["state"], "not_connected");
    }

    /// The project's repository is read from Git alone; a link needs a matching remote and is dropped on demand.
    #[test]
    fn the_repository_commands_read_git_and_a_link_needs_a_matching_remote() {
        let harness = Harness::start();
        let project = new_project(&harness);
        let dir = harness.project_dir();
        if !git(&dir, &["init", "-q"]) {
            return;
        }
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/main"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        assert!(git(&dir, &["add", "."]) && git(&dir, &["commit", "-q", "-m", "first"]));
        let id = || project.project_id.clone();

        let clean = json_of(&block_on(repository_changes(harness.state(), id())).unwrap());
        assert_eq!(clean["branch"], "main");
        assert_eq!(clean["clean"], true);
        assert_eq!(clean["files"], json!([]));

        std::fs::write(dir.join("a.txt"), "one\nTWO\n").unwrap();
        let dirty = json_of(&block_on(repository_changes(harness.state(), id())).unwrap());
        assert_eq!(dirty["clean"], false);
        assert_eq!(dirty["files"][0]["path"], "a.txt");
        assert_eq!(dirty["files"][0]["kind"], "modified");
        let diff =
            json_of(&block_on(repository_diff(harness.state(), id(), "a.txt".to_owned())).unwrap());
        assert_eq!(
            diff["lines"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|l| *l == "+TWO")
                .count(),
            1
        );
        let refused = block_on(repository_diff(
            harness.state(),
            id(),
            "elsewhere.txt".to_owned(),
        ))
        .unwrap_err();
        assert_eq!(refused.code, "repository.path_not_changed");
        let history = json_of(&block_on(repository_history(harness.state(), id())).unwrap());
        assert_eq!(history[0]["subject"], "first");

        // Not linked, not connected: the local state is there and GitHub is not asked.
        let status = json_of(&block_on(project_github(harness.state(), id())).unwrap());
        assert_eq!(status["remote"]["state"], "not_linked");
        assert_eq!(status["local_branch"], "main");

        let wrong = block_on(set_project_github_link(
            harness.state(),
            id(),
            7,
            "acme/widgets".to_owned(),
            "main".to_owned(),
        ))
        .unwrap_err();
        assert_eq!(wrong.code, "github.remote_mismatch");
        assert!(git(
            &dir,
            &[
                "remote",
                "add",
                "origin",
                "https://github.com/acme/widgets.git"
            ]
        ));
        let link = json_of(
            &block_on(set_project_github_link(
                harness.state(),
                id(),
                7,
                "acme/widgets".to_owned(),
                "main".to_owned(),
            ))
            .unwrap(),
        );
        assert_eq!(
            link,
            json!({"repository_id": 7, "full_name": "acme/widgets", "branch": "main"})
        );
        let linked = json_of(&block_on(project_github(harness.state(), id())).unwrap());
        assert_eq!(linked["remote"]["state"], "not_connected");
        assert_eq!(linked["link"]["branch"], "main");

        block_on(clear_project_github_link(harness.state(), id())).unwrap();
        let cleared = json_of(&block_on(project_github(harness.state(), id())).unwrap());
        assert_eq!(cleared["link"], Value::Null);
        // The folder was never written: its only change is the edit this test made.
        let after = json_of(&block_on(repository_changes(harness.state(), id())).unwrap());
        assert_eq!(after["files"].as_array().unwrap().len(), 1);
    }
}

/// The main group's posts after `after`, oldest first; without it, the newest
/// ones (WIT-47).
#[tauri::command]
pub async fn read_group(
    state: State<'_, CoreState>,
    after: Option<u64>,
) -> Result<GroupReadDto, ErrorDto> {
    state
        .call(move |api| {
            api.read_group(after)
                .map(|read| GroupReadDto::from(&read))
        })
        .await
}

/// Posts in the main group as the person: every running agent is told and
/// answers only if it has to; the ones it mentions as `@Name` are asked
/// (WIT-47). The files and tasks it points at go with it.
#[tauri::command]
pub async fn post_to_group(
    state: State<'_, CoreState>,
    text: String,
    references: Option<Vec<Reference>>,
    voice: Option<VoiceClip>,
) -> Result<GroupPostDto, ErrorDto> {
    state
        .call(move |api| {
            api.post_to_group(text, references.unwrap_or_default(), voice)
                .map(|post| GroupPostDto::from(&post))
        })
        .await
}

/// The files of the projects whose path holds `query`, for the `@` of a
/// message.
#[tauri::command]
pub async fn search_project_files(
    state: State<'_, CoreState>,
    query: String,
) -> Result<Vec<FileMatchDto>, ErrorDto> {
    state
        .call(move |api| {
            api.search_project_files(&query, None)
                .map(|files| files.iter().map(FileMatchDto::from).collect())
        })
        .await
}
