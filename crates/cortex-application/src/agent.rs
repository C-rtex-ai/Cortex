use std::collections::BTreeMap;

use cortex_domain::agent::{Agent, AgentConfig, AgentDraft, InteractionMode};
use cortex_domain::agent_manager::AgentDefinitionUpdate;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, ProjectId, RuntimeId};
use cortex_domain::name::DisplayName;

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
}

/// Raw input of `update_agent_config`; `None` keeps the current value. The
/// runtime of an Agent cannot be changed.
#[derive(Debug)]
pub struct UpdateAgentRequest {
    pub display_name: Option<String>,
    pub config: Option<BTreeMap<String, String>>,
    pub interaction: Option<InteractionMode>,
}

impl CortexApi {
    /// Creates the Agent in `CREATED`; nothing is started.
    pub fn create_agent(&self, request: CreateAgentRequest) -> Result<Agent, CortexError> {
        self.create_agent_as(&CallContext::DESKTOP, request)
    }

    /// `create_agent` for `context`, an administrative (write) action.
    pub fn create_agent_as(
        &self,
        context: &CallContext,
        request: CreateAgentRequest,
    ) -> Result<Agent, CortexError> {
        self.run_use_case_as(context, Action::CreateAgent, |correlation_id| {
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
            if request.interaction == InteractionMode::Terminal {
                ensure_terminal_capable(runtime.as_ref(), correlation_id)?;
            }
            self.agents.create(
                AgentDraft {
                    display_name,
                    project_id: request.project_id,
                    runtime_id,
                    config,
                    interaction: request.interaction,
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
    /// would make the Agent a terminal one on a runtime without a terminal.
    pub fn update_agent_config(
        &self,
        agent_id: &AgentId,
        request: UpdateAgentRequest,
    ) -> Result<Agent, CortexError> {
        self.run_use_case("update_agent_config", Access::Write, |correlation_id| {
            let display_name = request
                .display_name
                .as_deref()
                .map(|name| DisplayName::parse(name, "display_name", correlation_id))
                .transpose()?;
            let config = request
                .config
                .map(|entries| AgentConfig::parse(entries, correlation_id))
                .transpose()?;
            if request.interaction == Some(InteractionMode::Terminal) {
                let agent = self.agents.get(agent_id, correlation_id)?;
                let runtime = self
                    .runtimes
                    .runtime(agent.runtime_id())
                    .ok_or_else(|| runtime_not_registered(agent.runtime_id(), correlation_id))?;
                ensure_terminal_capable(runtime.as_ref(), correlation_id)?;
            }
            self.agents.update_definition(
                agent_id,
                AgentDefinitionUpdate {
                    display_name,
                    config,
                    interaction: request.interaction,
                },
                correlation_id,
            )
        })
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
}
