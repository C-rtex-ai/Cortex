use std::collections::BTreeMap;

use cortex_domain::agent::{Agent, AgentConfig, AgentDraft, AgentRole, InteractionMode};
use cortex_domain::agent_manager::AgentDefinitionUpdate;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, ProjectId, RuntimeId};
use cortex_domain::name::DisplayName;
use cortex_domain::runtime::{AgentRuntime, ORCHESTRATOR_ROLE, capability_missing};
use cortex_domain::task::TaskState;

use cortex_domain::permission::Action;

use crate::context::{CallContext, Caller};
use crate::terminal::ensure_terminal_capable;
use crate::{Access, CortexApi};

/// Raw input of `create_agent`; every field is validated by the use case.
#[derive(Debug)]
pub struct CreateAgentRequest {
    pub display_name: String,
    pub project_id: ProjectId,
    pub runtime_id: String,
    pub config: BTreeMap<String, String>,
    /// `Terminal` needs a runtime that supports the interactive terminal.
    pub interaction: InteractionMode,
    /// `Orchestrator` needs a runtime that declares `orchestrator_role` and the
    /// structured mode (ADR 0035). An Orchestrator creates Workers only.
    pub role: AgentRole,
}

/// Raw input of `update_agent_config`; `None` keeps the current value. The
/// runtime of an Agent cannot be changed.
#[derive(Debug)]
pub struct UpdateAgentRequest {
    pub display_name: Option<String>,
    pub config: Option<BTreeMap<String, String>>,
    pub interaction: Option<InteractionMode>,
    /// Only the user changes a role.
    pub role: Option<AgentRole>,
}

impl CortexApi {
    /// Plan first (ADR 0055, WIT-58): an Orchestrator creates or starts a
    /// worker only for a Task that waits in a stored plan. The plan is read
    /// back from the store, never from what the caller says, so a plan that
    /// could not be written (or is gone) refuses the agent.
    pub(crate) fn ensure_planned(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let waits =
            self.orchestrator
                .list(correlation_id)?
                .iter()
                .any(|objective| {
                    objective.project_id() == project_id
                        && objective.tasks().iter().any(|task| {
                            matches!(task.status(), TaskState::Created | TaskState::Ready)
                        })
                });
        if waits {
            return Ok(());
        }
        Err(CortexError::new(
            "orchestrator.plan_first",
            ErrorCategory::User,
            "An orchestrator creates or starts a worker only for a task that waits, and no task \
             of this project waits",
            correlation_id,
        )
        .with_remediation(
            "Plan the work first: create_objective with its tasks, then create or start a worker \
             only for the tasks no existing agent can take.",
        ))
    }

    /// Creates the Agent in `CREATED`; nothing is started.
    pub fn create_agent(&self, request: CreateAgentRequest) -> Result<Agent, CortexError> {
        self.create_agent_as(&CallContext::DESKTOP, request)
    }

    /// `create_agent` for `context`, an administrative (write) action. An
    /// Orchestrator creates Workers, in its own project, and nothing else
    /// (ADR 0035): it cannot make another Orchestrator, so the role cannot
    /// spread, nor reach another project's folder.
    pub fn create_agent_as(
        &self,
        context: &CallContext,
        request: CreateAgentRequest,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::CreateAgent, |correlation_id| {
            if context.is_orchestrator() {
                if request.role != AgentRole::Worker {
                    return Err(orchestrators_create_workers_only(correlation_id));
                }
                if self.read_scope(context, correlation_id)?.as_ref() != Some(&request.project_id) {
                    // Another project reads as not found (SEC-001).
                    return Err(project_not_found(&request.project_id, correlation_id));
                }
                self.ensure_planned(&request.project_id, correlation_id)?;
            }
            let display_name =
                DisplayName::parse(&request.display_name, "display_name", correlation_id)?;
            let runtime_id = RuntimeId::parse(&request.runtime_id, correlation_id)?;
            let config = AgentConfig::parse(request.config, correlation_id)?;
            if self
                .projects
                .get(&request.project_id, correlation_id)?
                .is_none()
            {
                return Err(project_not_found(&request.project_id, correlation_id));
            }
            let runtime = self
                .runtimes
                .runtime(&runtime_id)
                .ok_or_else(|| runtime_not_registered(&runtime_id, correlation_id))?;
            if request.role == AgentRole::Orchestrator {
                ensure_orchestrator_capable(runtime.as_ref(), request.interaction, correlation_id)?;
            } else if request.interaction == InteractionMode::Terminal {
                ensure_terminal_capable(runtime.as_ref(), correlation_id)?;
            }
            self.agents.create(
                AgentDraft {
                    display_name,
                    project_id: request.project_id,
                    runtime_id,
                    config,
                    interaction: request.interaction,
                    role: request.role,
                },
                correlation_id,
            )
        })
    }

    pub fn get_agent(&self, agent_id: &AgentId) -> Result<Agent, CortexError> {
        self.get_agent_as(&CallContext::DESKTOP, agent_id)
    }

    pub fn get_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::GetAgent, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let agent = self.agents.get(agent_id, correlation_id)?;
            if scope.is_some_and(|project| agent.project_id() != &project) {
                return Err(Agent::not_found_error(agent_id, correlation_id));
            }
            Ok(agent)
        })
    }

    pub fn list_agents(&self) -> Result<Vec<Agent>, CortexError> {
        self.list_agents_as(&CallContext::DESKTOP)
    }

    pub fn list_agents_as(&self, context: &CallContext) -> Result<Vec<Agent>, CortexError> {
        self.run_use_case_as(context, Action::ListAgents, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let mut agents = self.agents.list(correlation_id)?;
            if let Some(project) = scope {
                agents.retain(|agent| agent.project_id() == &project);
            }
            Ok(agents)
        })
    }

    /// The project an Agent caller reads within (SEC-001): it sees the
    /// Agents, Agent events, Objectives, Tasks and proposals of its own
    /// project only, and something of another project reads as not found.
    /// `None` for the user, a client and a hook, which read everything.
    pub(crate) fn read_scope(
        &self,
        context: &CallContext,
        correlation_id: &CorrelationId,
    ) -> Result<Option<ProjectId>, CortexError> {
        match context.caller() {
            Caller::Agent { agent_id, .. } => Ok(Some(
                self.agents
                    .get(agent_id, correlation_id)?
                    .project_id()
                    .clone(),
            )),
            Caller::User | Caller::Client { .. } | Caller::Hook { .. } => Ok(None),
        }
    }

    /// The whole update is refused with `agent.state_conflict` while the Agent
    /// may have a live Session, and with `runtime.capability_missing` when it
    /// would make the Agent a terminal one on a runtime without a terminal, or
    /// an Orchestrator where that cannot be kept to coordinating (ADR 0035).
    pub fn update_agent_config(
        &self,
        agent_id: &AgentId,
        request: UpdateAgentRequest,
    ) -> Result<Agent, CortexError> {
        self.run_use_case("update_agent_config", Access::Write, |correlation_id| {
            self.apply_agent_update(&CallContext::DESKTOP, agent_id, request, correlation_id)
        })
    }

    /// `update_agent_config` for `context`, an administrative (write) action
    /// (the MCP `update_agent`). An Orchestrator reconfigures the Agents of its
    /// own project, never their role.
    pub fn update_agent_as(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
        request: UpdateAgentRequest,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::UpdateAgent, |correlation_id| {
            self.apply_agent_update(context, agent_id, request, correlation_id)
        })
    }

    fn apply_agent_update(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
        request: UpdateAgentRequest,
        correlation_id: &CorrelationId,
    ) -> Result<Agent, CortexError> {
        if context.is_orchestrator() {
            self.ensure_in_scope(context, agent_id, correlation_id)?;
            if request.role.is_some() {
                return Err(roles_are_the_users(correlation_id));
            }
        }
        let display_name = request
            .display_name
            .as_deref()
            .map(|name| DisplayName::parse(name, "display_name", correlation_id))
            .transpose()?;
        let config = request
            .config
            .map(|entries| AgentConfig::parse(entries, correlation_id))
            .transpose()?;
        if request.interaction.is_some() || request.role.is_some() {
            let agent = self.agents.get(agent_id, correlation_id)?;
            let interaction = request.interaction.unwrap_or_else(|| agent.interaction());
            let role = request.role.unwrap_or_else(|| agent.role());
            let runtime = self
                .runtimes
                .runtime(agent.runtime_id())
                .ok_or_else(|| runtime_not_registered(agent.runtime_id(), correlation_id))?;
            if role == AgentRole::Orchestrator {
                ensure_orchestrator_capable(runtime.as_ref(), interaction, correlation_id)?;
            } else if request.interaction == Some(InteractionMode::Terminal) {
                ensure_terminal_capable(runtime.as_ref(), correlation_id)?;
            }
        }
        self.agents.update_definition(
            agent_id,
            AgentDefinitionUpdate {
                display_name,
                config,
                interaction: request.interaction,
                role: request.role,
            },
            correlation_id,
        )
    }

    /// Refuses, as not found, an Agent outside the project of an Agent caller
    /// (SEC-001); nothing for any other caller.
    pub(crate) fn ensure_in_scope(
        &self,
        context: &CallContext,
        agent_id: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Some(project) = self.read_scope(context, correlation_id)? else {
            return Ok(());
        };
        if self.agents.get(agent_id, correlation_id)?.project_id() == &project {
            Ok(())
        } else {
            Err(Agent::not_found_error(agent_id, correlation_id))
        }
    }

    /// Refused with `agent.state_conflict` while the Agent may have a live
    /// Session.
    pub fn remove_agent(&self, agent_id: &AgentId) -> Result<(), CortexError> {
        self.run_use_case("remove_agent", Access::Write, |correlation_id| {
            self.agents.remove(agent_id, correlation_id)?;
            self.sessions.forget_output(agent_id);
            self.transcripts.remove(agent_id);
            Ok(())
        })
    }
}

/// Refuses an Orchestrator on a runtime or in a mode where it cannot be kept
/// to coordinating (ADR 0035). It is checked when the role is chosen and again
/// when the Agent starts, and it never falls back to a Worker: the runtime
/// must declare `orchestrator_role` and the session must be structured, since
/// a terminal session is the CLI's own interface and cannot be restricted by
/// the Core.
pub(crate) fn ensure_orchestrator_capable(
    runtime: &dyn AgentRuntime,
    interaction: InteractionMode,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if !runtime.capabilities().orchestrator_role {
        return Err(capability_missing(
            runtime.runtime_id().as_str(),
            ORCHESTRATOR_ROLE,
            correlation_id,
        ));
    }
    if interaction != InteractionMode::Structured {
        return Err(CortexError::new(
            "agent.orchestrator_needs_structured",
            ErrorCategory::User,
            "An orchestrator runs in the structured mode only",
            correlation_id,
        )
        .with_remediation(
            "In a terminal session the CLI's own interface takes input and tools that Cortex \
             cannot restrict. Use the structured interaction mode.",
        ));
    }
    Ok(())
}

fn orchestrators_create_workers_only(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "permission.denied",
        ErrorCategory::User,
        "An orchestrator creates worker agents only",
        correlation_id,
    )
    .with_remediation("Create the agent as a worker; only the user makes an orchestrator.")
}

fn roles_are_the_users(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "permission.denied",
        ErrorCategory::User,
        "An orchestrator may not change the role of an agent",
        correlation_id,
    )
    .with_remediation("Only the user changes a role: ask them to do it in Cortex.")
}

pub(crate) fn project_not_found(
    project_id: &ProjectId,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "project.not_found",
        ErrorCategory::User,
        format!("Project {project_id} does not exist"),
        correlation_id,
    )
    .with_remediation("Create the project first or choose an existing one.")
}

pub(crate) fn runtime_not_registered(
    runtime_id: &RuntimeId,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "agent.runtime_not_registered",
        ErrorCategory::User,
        format!("Runtime \"{runtime_id}\" is not registered"),
        correlation_id,
    )
    .with_remediation("Use the id of a registered runtime.")
}

#[cfg(test)]
mod tests {
    use cortex_domain::testing::SequentialIds;

    use super::*;
    use crate::AgentState;
    use crate::fixture::{Fixture, RUNTIME};

    fn request(
        name: &str,
        project_id: &ProjectId,
        runtime_id: &str,
        config: BTreeMap<String, String>,
    ) -> CreateAgentRequest {
        CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project_id.clone(),
            runtime_id: runtime_id.to_owned(),
            config,
            interaction: InteractionMode::Structured,
            role: Default::default(),
        }
    }

    fn valid_request(name: &str, project_id: &ProjectId) -> CreateAgentRequest {
        request(name, project_id, RUNTIME, BTreeMap::new())
    }

    fn config(entries: &[(&str, &str)]) -> BTreeMap<String, String> {
        entries
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect()
    }

    fn fixture_with_project() -> (Fixture, ProjectId) {
        let fixture = Fixture::new();
        let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
        let project_id = project.project_id().clone();
        (fixture, project_id)
    }

    fn move_through(fixture: &Fixture, agent_id: &AgentId, states: &[AgentState]) {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("test"));
        for state in states {
            fixture
                .agents
                .transition(agent_id, *state, "test", &correlation_id)
                .unwrap();
        }
    }

    #[test]
    fn creating_an_agent_stores_it_in_created_and_publishes_only_agent_created() {
        let (fixture, project_id) = fixture_with_project();
        let mut new_agent = valid_request("  Reviewer  ", &project_id);
        new_agent.config = config(&[("model", "fast")]);

        let agent = fixture.api.create_agent(new_agent).unwrap();

        assert_eq!(agent.display_name().as_str(), "Reviewer");
        assert_eq!(agent.project_id(), &project_id);
        assert_eq!(agent.runtime_id().as_str(), RUNTIME);
        assert_eq!(agent.config().get("model"), Some("fast"));
        assert_eq!(agent.state(), AgentState::Created);
        assert_eq!(fixture.api.get_agent(agent.agent_id()).unwrap(), agent);
        let events = fixture.bus.published();
        let types: Vec<_> = events.iter().map(|event| event.event_type).collect();
        assert_eq!(types, ["agent.created"]);
        assert_eq!(events[0].payload["agent_id"], agent.agent_id().as_str());
    }

    #[test]
    fn lists_agents_in_creation_order_each_created_under_its_own_correlation_id() {
        let (fixture, project_id) = fixture_with_project();

        let first = fixture
            .api
            .create_agent(valid_request("First", &project_id))
            .unwrap();
        let second = fixture
            .api
            .create_agent(valid_request("Second", &project_id))
            .unwrap();

        assert_eq!(fixture.api.list_agents().unwrap(), [first, second]);
        let events = fixture.bus.published();
        assert_eq!(events.len(), 2);
        assert_ne!(events[0].correlation_id, events[1].correlation_id);
    }

    #[test]
    fn rejects_a_request_in_validation_order_and_persists_nothing() {
        let (fixture, project_id) = fixture_with_project();
        let missing = ProjectId::from_string("missing-project");
        let bad_config = config(&[("BAD KEY", "x")]);
        let cases = [
            (
                request("", &missing, "Not A Slug", bad_config.clone()),
                "validation.invalid_name",
            ),
            (
                request("Reviewer", &missing, "Not A Slug", bad_config.clone()),
                "validation.invalid_runtime_id",
            ),
            (
                request("Reviewer", &missing, "other-runtime", bad_config),
                "validation.invalid_config",
            ),
            (
                request("Reviewer", &missing, "other-runtime", BTreeMap::new()),
                "project.not_found",
            ),
            (
                request("Reviewer", &project_id, "other-runtime", BTreeMap::new()),
                "agent.runtime_not_registered",
            ),
        ];

        let errors: Vec<_> = cases
            .into_iter()
            .map(|(rejected, expected_code)| {
                let error = fixture.api.create_agent(rejected).unwrap_err();
                assert_eq!(error.code(), expected_code);
                error
            })
            .collect();

        for error in &errors {
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().is_some(), "{}", error.code());
        }
        assert!(errors[3].message().contains("missing-project"));
        assert!(errors[4].message().contains("other-runtime"));
        assert!(fixture.api.list_agents().unwrap().is_empty());
        assert!(fixture.bus.published().is_empty());
    }

    #[test]
    fn updating_keeps_the_agent_id_and_leaves_earlier_snapshots_unchanged() {
        let (fixture, project_id) = fixture_with_project();
        let created = fixture
            .api
            .create_agent(valid_request("Reviewer", &project_id))
            .unwrap();

        let renamed = fixture
            .api
            .update_agent_config(
                created.agent_id(),
                UpdateAgentRequest {
                    display_name: Some("Planner".to_owned()),
                    config: Some(config(&[("model", "slow")])),
                    interaction: None,
                    role: None,
                },
            )
            .unwrap();
        let reconfigured = fixture
            .api
            .update_agent_config(
                created.agent_id(),
                UpdateAgentRequest {
                    display_name: None,
                    config: Some(BTreeMap::new()),
                    interaction: None,
                    role: None,
                },
            )
            .unwrap();

        assert_eq!(renamed.agent_id(), created.agent_id());
        assert_eq!(renamed.display_name().as_str(), "Planner");
        assert_eq!(renamed.config().get("model"), Some("slow"));
        assert_eq!(renamed.runtime_id(), created.runtime_id());
        assert_eq!(created.display_name().as_str(), "Reviewer");
        assert!(created.config().is_empty());
        assert_eq!(reconfigured.display_name().as_str(), "Planner");
        assert!(reconfigured.config().is_empty());
        assert_eq!(
            fixture.api.get_agent(created.agent_id()).unwrap(),
            reconfigured
        );
    }

    #[test]
    fn an_invalid_update_is_rejected_as_a_whole() {
        let (fixture, project_id) = fixture_with_project();
        let created = fixture
            .api
            .create_agent(valid_request("Reviewer", &project_id))
            .unwrap();

        let bad_name = fixture
            .api
            .update_agent_config(
                created.agent_id(),
                UpdateAgentRequest {
                    display_name: Some(String::new()),
                    config: Some(config(&[("model", "slow")])),
                    interaction: None,
                    role: None,
                },
            )
            .unwrap_err();
        let bad_config = fixture
            .api
            .update_agent_config(
                created.agent_id(),
                UpdateAgentRequest {
                    display_name: Some("Planner".to_owned()),
                    config: Some(config(&[("BAD KEY", "x")])),
                    interaction: None,
                    role: None,
                },
            )
            .unwrap_err();

        assert_eq!(bad_name.code(), "validation.invalid_name");
        assert_eq!(bad_config.code(), "validation.invalid_config");
        assert_eq!(fixture.api.get_agent(created.agent_id()).unwrap(), created);
    }

    #[test]
    fn update_and_remove_are_refused_while_a_session_may_be_live_and_allowed_after() {
        let live_then_released = [
            (vec![AgentState::Starting], AgentState::Failed),
            (
                vec![AgentState::Starting, AgentState::Ready],
                AgentState::Crashed,
            ),
            (
                vec![
                    AgentState::Starting,
                    AgentState::Ready,
                    AgentState::Stopping,
                ],
                AgentState::Stopped,
            ),
        ];

        for (live_path, released) in live_then_released {
            let (fixture, project_id) = fixture_with_project();
            let created = fixture
                .api
                .create_agent(valid_request("Reviewer", &project_id))
                .unwrap();
            let id = created.agent_id();
            move_through(&fixture, id, &live_path);
            let live = fixture.api.get_agent(id).unwrap();
            let rename = || UpdateAgentRequest {
                display_name: Some("Planner".to_owned()),
                config: Some(config(&[("model", "slow")])),
                interaction: None,
                role: None,
            };

            let update_error = fixture.api.update_agent_config(id, rename()).unwrap_err();
            let remove_error = fixture.api.remove_agent(id).unwrap_err();

            for error in [&update_error, &remove_error] {
                assert_eq!(error.code(), "agent.state_conflict", "{live_path:?}");
                assert_eq!(error.category(), ErrorCategory::User);
                assert!(error.message().contains(live.state().as_str()));
            }
            assert_eq!(
                fixture.api.get_agent(id).unwrap(),
                live,
                "a refused update changes nothing"
            );

            move_through(&fixture, id, &[released]);
            let updated = fixture.api.update_agent_config(id, rename()).unwrap();
            assert_eq!(updated.display_name().as_str(), "Planner");
            fixture.api.remove_agent(id).unwrap();
            assert!(fixture.api.list_agents().unwrap().is_empty());
        }
    }

    #[test]
    fn every_operation_on_a_removed_agent_reports_agent_not_found() {
        let (fixture, project_id) = fixture_with_project();
        let created = fixture
            .api
            .create_agent(valid_request("Reviewer", &project_id))
            .unwrap();
        let id = created.agent_id();

        fixture.api.remove_agent(id).unwrap();

        let errors = [
            fixture.api.get_agent(id).unwrap_err(),
            fixture
                .api
                .update_agent_config(
                    id,
                    UpdateAgentRequest {
                        display_name: Some("Planner".to_owned()),
                        config: None,
                        interaction: None,
                        role: None,
                    },
                )
                .unwrap_err(),
            fixture.api.remove_agent(id).unwrap_err(),
        ];
        for error in &errors {
            assert_eq!(error.code(), "agent.not_found");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().is_some());
        }
        assert!(fixture.api.list_agents().unwrap().is_empty());
        let events = fixture.bus.published();
        let types: Vec<_> = events.iter().map(|event| event.event_type).collect();
        assert_eq!(types, ["agent.created", "agent.removed"]);
    }

    // --- The Orchestrator role (ADR 0035) -----------------------------------

    use cortex_domain::lifecycle::AgentState as State;

    use crate::fixture::{ORCHESTRATOR_RUNTIME, TERMINAL_RUNTIME};

    fn orchestrator_request(project_id: &ProjectId, runtime_id: &str) -> CreateAgentRequest {
        CreateAgentRequest {
            role: AgentRole::Orchestrator,
            ..request("Conductor", project_id, runtime_id, BTreeMap::new())
        }
    }

    fn unchanged(fixture: &Fixture, agents: usize) {
        assert_eq!(fixture.api.list_agents().unwrap().len(), agents);
    }

    #[test]
    fn an_orchestrator_is_created_only_where_the_runtime_declares_the_role_and_in_the_structured_mode()
     {
        let fixture = Fixture::orchestrating(false);
        let project_id = fixture.project().project_id().clone();

        let no_capability = fixture
            .api
            .create_agent(orchestrator_request(&project_id, RUNTIME))
            .unwrap_err();
        assert_eq!(no_capability.code(), "runtime.capability_missing");
        assert!(no_capability.message().contains("orchestrator_role"));
        assert_eq!(no_capability.category(), ErrorCategory::User);

        let terminal = fixture
            .api
            .create_agent(CreateAgentRequest {
                interaction: InteractionMode::Terminal,
                ..orchestrator_request(&project_id, ORCHESTRATOR_RUNTIME)
            })
            .unwrap_err();
        assert_eq!(terminal.code(), "agent.orchestrator_needs_structured");
        assert!(terminal.remediation().is_some());
        let terminal_with_role = fixture
            .api
            .create_agent(CreateAgentRequest {
                interaction: InteractionMode::Terminal,
                ..orchestrator_request(&project_id, TERMINAL_RUNTIME)
            })
            .unwrap_err();
        assert_eq!(terminal_with_role.code(), "runtime.capability_missing");
        unchanged(&fixture, 0);

        let created = fixture
            .api
            .create_agent(orchestrator_request(&project_id, ORCHESTRATOR_RUNTIME))
            .unwrap();
        assert_eq!(created.role(), AgentRole::Orchestrator);
        assert_eq!(created.state(), State::Created);
        assert_eq!(
            fixture.api.get_agent(created.agent_id()).unwrap().role(),
            AgentRole::Orchestrator
        );

        let worker = fixture
            .api
            .create_agent(valid_request("Worker", &project_id))
            .unwrap();
        assert_eq!(worker.role(), AgentRole::Worker, "the default is unchanged");
    }

    #[test]
    fn the_role_changes_only_while_the_agent_has_no_live_session_and_only_where_it_can_be_kept() {
        let fixture = Fixture::orchestrating(true);
        let project_id = fixture.project().project_id().clone();
        let role = |role| UpdateAgentRequest {
            display_name: None,
            config: None,
            interaction: None,
            role: Some(role),
        };
        let elsewhere = fixture
            .api
            .create_agent(valid_request("Elsewhere", &project_id))
            .unwrap();
        let refused = fixture
            .api
            .update_agent_config(elsewhere.agent_id(), role(AgentRole::Orchestrator))
            .unwrap_err();
        assert_eq!(refused.code(), "runtime.capability_missing");
        assert_eq!(
            fixture.api.get_agent(elsewhere.agent_id()).unwrap().role(),
            AgentRole::Worker
        );

        let at_home = fixture
            .api
            .create_agent(request(
                "Home",
                &project_id,
                ORCHESTRATOR_RUNTIME,
                BTreeMap::new(),
            ))
            .unwrap();
        let promoted = fixture
            .api
            .update_agent_config(at_home.agent_id(), role(AgentRole::Orchestrator))
            .unwrap();
        assert_eq!(promoted.role(), AgentRole::Orchestrator);

        // An Orchestrator never becomes a terminal agent.
        let terminal = fixture
            .api
            .update_agent_config(
                at_home.agent_id(),
                UpdateAgentRequest {
                    display_name: None,
                    config: None,
                    interaction: Some(InteractionMode::Terminal),
                    role: None,
                },
            )
            .unwrap_err();
        assert_eq!(terminal.code(), "agent.orchestrator_needs_structured");

        // Renaming it needs no re-check, and a live one cannot change at all.
        fixture.api.start_agent(at_home.agent_id()).unwrap();
        let live = fixture
            .api
            .update_agent_config(at_home.agent_id(), role(AgentRole::Worker))
            .unwrap_err();
        assert_eq!(live.code(), "agent.state_conflict");
        fixture.api.stop_agent(at_home.agent_id()).unwrap();
        let demoted = fixture
            .api
            .update_agent_config(at_home.agent_id(), role(AgentRole::Worker))
            .unwrap();
        assert_eq!(demoted.role(), AgentRole::Worker);
    }

    #[test]
    fn an_orchestrator_is_started_with_its_role_and_never_without_the_mcp_server_or_the_capability()
    {
        // MCP off: the Orchestrator would reach nothing, so it does not start.
        let off = Fixture::orchestrating(false);
        let stuck = off.orchestrator();
        let error = off.api.start_agent(stuck.agent_id()).unwrap_err();
        assert_eq!(error.code(), "mcp.disabled");
        assert_eq!(
            off.api.get_agent(stuck.agent_id()).unwrap().state(),
            State::Created,
            "a refused start changes nothing"
        );
        assert!(
            off.runtimes.fake(ORCHESTRATOR_RUNTIME).roles().is_empty(),
            "the runtime was never asked"
        );

        let on = Fixture::orchestrating(true);
        let conductor = on.orchestrator();
        let started = on.api.start_agent(conductor.agent_id()).unwrap();
        assert_eq!(started.state(), State::Ready);
        assert_eq!(
            on.runtimes.fake(ORCHESTRATOR_RUNTIME).roles(),
            [AgentRole::Orchestrator],
            "the runtime is told what it hosts"
        );
        assert!(
            on.runtimes.fake(ORCHESTRATOR_RUNTIME).skills()[0].is_empty(),
            "it has no tool to read a skill"
        );

        // A stored Orchestrator whose runtime cannot host one is not run as a
        // Worker instead: the record is forged here, as an older config could be.
        let project_id = on.project().project_id().clone();
        let forged = on
            .agents
            .create(
                AgentDraft {
                    display_name: DisplayName::parse("Forged", "display_name", &cid()).unwrap(),
                    project_id,
                    runtime_id: RuntimeId::parse(RUNTIME, &cid()).unwrap(),
                    config: AgentConfig::default(),
                    interaction: InteractionMode::Structured,
                    role: AgentRole::Orchestrator,
                },
                &cid(),
            )
            .unwrap();
        let refused = on.api.start_agent(forged.agent_id()).unwrap_err();
        assert_eq!(refused.code(), "runtime.capability_missing");
        assert!(on.runtimes.fake(RUNTIME).roles().is_empty());
        assert_eq!(
            on.api.get_agent(forged.agent_id()).unwrap().state(),
            State::Created
        );
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("test"))
    }

    #[test]
    fn an_authenticated_session_credential_carries_the_role_of_its_agent() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let worker = fixture.agent_on(RUNTIME);

        let as_orchestrator = fixture.caller_of(&conductor);
        let as_worker = fixture.caller_of(&worker);

        assert!(as_orchestrator.is_orchestrator());
        assert!(!as_worker.is_orchestrator());
        assert_eq!(
            as_orchestrator.kind(),
            cortex_domain::permission::CallerKind::Orchestrator
        );
        assert_eq!(
            as_worker.kind(),
            cortex_domain::permission::CallerKind::Agent
        );
    }

    #[test]
    fn an_orchestrator_creates_configures_and_starts_workers_of_its_own_project() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let context = fixture.caller_of(&conductor);
        let project_id = conductor.project_id().clone();
        // No worker before a plan (ADR 0055): nothing waits yet.
        let early = fixture
            .api
            .create_agent_as(&context, valid_request("Builder", &project_id))
            .unwrap_err();
        assert_eq!(early.code(), "orchestrator.plan_first");
        // The Orchestrator plans the work as tasks of its own project.
        let task = crate::orchestration::CreateTaskRequest {
            key: "build".to_owned(),
            title: "Build it".to_owned(),
            description: "Build the page.".to_owned(),
            task_type: None,
            priority: None,
            depends_on: Vec::new(),
            assigned_agent_id: None,
            requirements: Vec::new(),
            outputs: Vec::new(),
            paths: vec!["src/page.rs".to_owned()],
            timeout_secs: None,
            max_retries: None,
            model: None,
        };
        let plan = |project_id: &ProjectId| crate::orchestration::CreateObjectiveRequest {
            project_id: project_id.clone(),
            title: "Page".to_owned(),
            tasks: vec![task.clone()],
        };
        let other = fixture.api.create_project("Other", &fixture.root).unwrap();
        assert_eq!(
            fixture
                .api
                .create_objective_as(&context, plan(other.project_id()))
                .unwrap_err()
                .code(),
            "project.not_found",
            "another project reads as absent"
        );
        let planned = fixture
            .api
            .create_objective_as(&context, plan(&project_id))
            .unwrap();
        assert_eq!(planned.tasks.len(), 1);

        let created = fixture
            .api
            .create_agent_as(&context, valid_request("Builder", &project_id))
            .unwrap();
        assert_eq!(created.role(), AgentRole::Worker);
        assert_eq!(created.state(), State::Created);

        let renamed = fixture
            .api
            .update_agent_as(
                &context,
                created.agent_id(),
                UpdateAgentRequest {
                    display_name: Some("Builder 2".to_owned()),
                    config: Some(config(&[("model", "fast")])),
                    interaction: None,
                    role: None,
                },
            )
            .unwrap();
        assert_eq!(renamed.display_name().as_str(), "Builder 2");
        assert_eq!(renamed.config().get("model"), Some("fast"));

        let started = fixture
            .api
            .start_agent_as(&context, created.agent_id())
            .unwrap();
        assert_eq!(started.state(), State::Ready);
        // The log names the Agent that did it, like any external write.
        let caller = format!("agent:{}", conductor.agent_id());
        assert!(
            fixture.log.records().iter().any(|record| {
                record.event == "permission.granted"
                    && record.fields.contains(&(
                        "operation",
                        cortex_domain::ports::LogValue::from("create_agent"),
                    ))
                    && record.fields.contains(&(
                        "caller",
                        cortex_domain::ports::LogValue::from(caller.clone()),
                    ))
            }),
            "the grant is recorded"
        );
    }

    #[test]
    fn an_orchestrator_starts_no_worker_before_a_stored_plan() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let context = fixture.caller_of(&conductor);
        // A worker the person made: still not the Orchestrator's to start
        // before a plan with a waiting task is stored (WIT-58).
        let worker = fixture.agent_on(RUNTIME);
        let early = fixture
            .api
            .start_agent_as(&context, worker.agent_id())
            .unwrap_err();
        assert_eq!(early.code(), "orchestrator.plan_first");
        assert_eq!(
            fixture.api.get_agent(worker.agent_id()).unwrap().state(),
            State::Created
        );
        let planned = fixture
            .api
            .create_objective_as(
                &context,
                crate::orchestration::CreateObjectiveRequest {
                    project_id: conductor.project_id().clone(),
                    title: "Page".to_owned(),
                    tasks: vec![crate::orchestration::CreateTaskRequest {
                        key: "build".to_owned(),
                        title: "Build it".to_owned(),
                        description: "Build the page.".to_owned(),
                        task_type: None,
                        priority: None,
                        depends_on: Vec::new(),
                        assigned_agent_id: None,
                        requirements: Vec::new(),
                        outputs: Vec::new(),
                        paths: Vec::new(),
                        timeout_secs: None,
                        max_retries: None,
                        model: None,
                    }],
                },
            )
            .unwrap();
        // What the gate reads is the stored plan, not the answer above.
        let stored = fixture
            .api
            .get_task(planned.tasks[0].task.task_id())
            .unwrap();
        assert_eq!(stored.task.title(), "Build it");
        let started = fixture
            .api
            .start_agent_as(&context, worker.agent_id())
            .unwrap();
        assert_eq!(started.state(), State::Ready);
    }

    /// The 2026-12-01 run: the orchestrator planned "inspect the project and
    /// read the skills" as a task. Research is its own job (WIT-58).
    #[test]
    fn an_orchestrator_may_not_hand_research_to_a_worker() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let context = fixture.caller_of(&conductor);
        let error = fixture
            .api
            .create_objective_as(
                &context,
                crate::orchestration::CreateObjectiveRequest {
                    project_id: conductor.project_id().clone(),
                    title: "Landing".to_owned(),
                    tasks: vec![crate::orchestration::CreateTaskRequest {
                        key: "inspect".to_owned(),
                        title: "Inspect the project and read the skills".to_owned(),
                        description: "Read everything.".to_owned(),
                        task_type: Some("analysis".to_owned()),
                        priority: None,
                        depends_on: Vec::new(),
                        assigned_agent_id: None,
                        requirements: Vec::new(),
                        outputs: Vec::new(),
                        paths: Vec::new(),
                        timeout_secs: None,
                        max_retries: None,
                        model: None,
                    }],
                },
            )
            .unwrap_err();
        assert_eq!(error.code(), "orchestrator.research_yourself");
        assert!(fixture.api.list_objectives().unwrap().is_empty());
    }

    #[test]
    fn an_orchestrator_cannot_make_an_orchestrator_change_a_role_or_leave_its_project() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let context = fixture.caller_of(&conductor);
        let own = conductor.project_id().clone();
        let other = fixture.api.create_project("Other", &fixture.root).unwrap();
        let foreign = fixture
            .api
            .create_agent(valid_request("Foreign", other.project_id()))
            .unwrap();
        let own_worker = fixture
            .api
            .create_agent(valid_request("Own", &own))
            .unwrap();
        let before = fixture.api.list_agents().unwrap().len();

        let spread = fixture
            .api
            .create_agent_as(&context, orchestrator_request(&own, ORCHESTRATOR_RUNTIME))
            .unwrap_err();
        assert_eq!(spread.code(), "permission.denied");
        assert!(spread.message().contains("worker agents only"));

        let abroad = fixture
            .api
            .create_agent_as(&context, valid_request("Abroad", other.project_id()))
            .unwrap_err();
        assert_eq!(
            abroad.code(),
            "project.not_found",
            "another project reads as absent"
        );

        let promote = fixture
            .api
            .update_agent_as(
                &context,
                own_worker.agent_id(),
                UpdateAgentRequest {
                    display_name: None,
                    config: None,
                    interaction: None,
                    role: Some(AgentRole::Orchestrator),
                },
            )
            .unwrap_err();
        assert_eq!(promote.code(), "permission.denied");

        let rename = |name: &str| UpdateAgentRequest {
            display_name: Some(name.to_owned()),
            config: None,
            interaction: None,
            role: None,
        };
        assert_eq!(
            fixture
                .api
                .update_agent_as(&context, foreign.agent_id(), rename("Hijacked"))
                .unwrap_err()
                .code(),
            "agent.not_found"
        );
        assert_eq!(
            fixture
                .api
                .start_agent_as(&context, foreign.agent_id())
                .unwrap_err()
                .code(),
            "agent.not_found"
        );

        assert_eq!(
            fixture.api.list_agents().unwrap().len(),
            before,
            "nothing was created"
        );
        assert_eq!(
            fixture
                .api
                .get_agent(foreign.agent_id())
                .unwrap()
                .display_name()
                .as_str(),
            "Foreign"
        );
        assert_eq!(
            fixture.api.get_agent(own_worker.agent_id()).unwrap().role(),
            AgentRole::Worker
        );
    }

    #[test]
    fn an_orchestrator_may_not_stop_interrupt_or_feed_an_agent_even_in_its_own_project() {
        let fixture = Fixture::orchestrating(true);
        let conductor = fixture.orchestrator();
        let context = fixture.caller_of(&conductor);
        let worker = fixture.agent_on(RUNTIME);
        fixture.api.start_agent(worker.agent_id()).unwrap();

        let stop = fixture
            .api
            .stop_agent_as(&context, worker.agent_id())
            .unwrap_err();
        let interrupt = fixture
            .api
            .interrupt_agent_as(&context, worker.agent_id())
            .unwrap_err();
        let feed = fixture
            .api
            .send_to_agent_as(
                &context,
                worker.agent_id(),
                "Implement the feature yourself",
            )
            .unwrap_err();

        for error in [&stop, &interrupt, &feed] {
            assert_eq!(error.code(), "permission.denied");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(
                error.message().starts_with("Orchestrator "),
                "{}",
                error.message()
            );
        }
        assert_eq!(
            fixture.api.get_agent(worker.agent_id()).unwrap().state(),
            State::Ready,
            "nothing reached the worker"
        );
    }

    #[test]
    fn a_worker_agent_still_cannot_create_configure_or_start_agents() {
        let fixture = Fixture::orchestrating(true);
        let worker = fixture.agent_on(RUNTIME);
        let context = fixture.caller_of(&worker);
        let target = fixture
            .api
            .create_agent(valid_request("Target", worker.project_id()))
            .unwrap();

        let errors = [
            fixture
                .api
                .create_agent_as(&context, valid_request("New", worker.project_id()))
                .unwrap_err(),
            fixture
                .api
                .update_agent_as(
                    &context,
                    target.agent_id(),
                    UpdateAgentRequest {
                        display_name: Some("Renamed".to_owned()),
                        config: None,
                        interaction: None,
                        role: None,
                    },
                )
                .unwrap_err(),
            fixture
                .api
                .start_agent_as(&context, target.agent_id())
                .unwrap_err(),
        ];
        for error in &errors {
            assert_eq!(error.code(), "permission.denied");
            assert!(error.message().starts_with("Agent "), "{}", error.message());
        }
    }
}
