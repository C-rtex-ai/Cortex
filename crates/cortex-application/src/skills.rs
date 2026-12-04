//! Skills use cases (TODO S10, ADR 0014): the skills found with their state,
//! the name conflicts, the effective set of an Agent, enabling and disabling,
//! and the references a session starts with. The folders are read on every
//! call, off every lock: what is on disk is the definition, and the only
//! state Cortex keeps is the user's approvals.

use cortex_domain::agent::Agent;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::event_types;
use cortex_domain::ids::{AgentId, CorrelationId};
use cortex_domain::permission::Action;
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::project::Project;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::skill::{
    EffectiveSkills, InvalidSkill, SkillApproval, SkillConflict, SkillDefinition, SkillId,
    SkillRef, SkillState, SkillTarget, conflicts, resolve,
};
use serde_json::json;

use crate::context::CallContext;
use crate::{Access, CortexApi};

const MODULE: &str = "application.skills";
/// Source of the `skill.*` events.
const SKILLS_SOURCE: &str = "Skills";

/// What the user decided about a skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillDecision {
    /// Use it, approving the content whose fingerprint the user was shown
    /// (`SkillDefinition::fingerprint`): an update is always explicit.
    Enable {
        fingerprint: String,
    },
    Disable,
}

/// A valid skill and whether it is in use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillView {
    pub definition: SkillDefinition,
    pub state: SkillState,
}

/// The effective set of one Agent and whether its runtime takes skills.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentSkills {
    pub agent_id: AgentId,
    pub runtime_takes_skills: bool,
    pub skills: EffectiveSkills,
}

/// Everything the Skills screen and `list_skills` show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillsView {
    pub skills: Vec<SkillView>,
    pub invalid: Vec<InvalidSkill>,
    /// Name conflicts in the effective set of some Agent.
    pub conflicts: Vec<SkillConflict>,
    /// The effective set of the Agent asked for.
    pub effective: Option<AgentSkills>,
}

impl CortexApi {
    /// The skills of the global folder and of every Project, valid or not,
    /// each with its state; the name conflicts across the Agents; and, for
    /// `agent_id`, its effective set with the reason of each exclusion.
    pub fn list_skills(&self, agent_id: Option<&AgentId>) -> Result<SkillsView, CortexError> {
        self.list_skills_as(&CallContext::DESKTOP, agent_id)
    }

    /// `list_skills` for `context`, a read action.
    pub fn list_skills_as(
        &self,
        context: &CallContext,
        agent_id: Option<&AgentId>,
    ) -> Result<SkillsView, CortexError> {
        self.run_use_case_as(context, Action::ListSkills, |correlation_id| {
            self.skills_view(agent_id, correlation_id)
        })
    }

    /// Enables a skill, approving the version and content the user was shown,
    /// or disables it; its folder is never touched. Refused with
    /// `skill.changed_since_listed` when the folder no longer has the
    /// fingerprint the user was shown, `skill.invalid_manifest` for a skill
    /// whose folder is not valid and `skill.not_found` for an unknown one.
    /// Publishes `skill.changed` when the decision changes. Only the desktop
    /// decides: a skill guides every Agent it applies to, so no MCP tool
    /// changes one.
    pub fn set_skill_enabled(
        &self,
        skill_id: &SkillId,
        decision: SkillDecision,
    ) -> Result<(), CortexError> {
        let enabled = matches!(decision, SkillDecision::Enable { .. });
        self.run_use_case("set_skill_enabled", Access::Write, |correlation_id| {
            let projects = self.projects.list(correlation_id)?;
            let catalog = self.skill_source.discover(&projects);
            let approvals = self.skill_approvals.list(correlation_id)?;
            let current = approvals
                .iter()
                .find(|approval| &approval.skill_id == skill_id);
            let definition = catalog
                .skills
                .iter()
                .find(|definition| definition.skill_id() == skill_id);
            let approval = match (definition, enabled) {
                (Some(definition), true) => {
                    if let SkillDecision::Enable { fingerprint } = &decision
                        && fingerprint != definition.fingerprint()
                    {
                        return Err(changed_since_listed(skill_id, correlation_id));
                    }
                    SkillApproval {
                        skill_id: skill_id.clone(),
                        enabled: true,
                        version: definition.version().to_owned(),
                        fingerprint: definition.fingerprint().to_owned(),
                        changed_at: self.clock.now(),
                    }
                }
                (None, true) => {
                    return Err(
                        match catalog
                            .invalid
                            .iter()
                            .find(|invalid| &invalid.skill_id == skill_id)
                        {
                            Some(invalid) => invalid_manifest(invalid, correlation_id),
                            None => skill_not_found(skill_id, correlation_id),
                        },
                    );
                }
                // Disabling keeps the version that was approved, if any.
                (_, false) => match (current, definition) {
                    (Some(current), _) => SkillApproval {
                        enabled: false,
                        changed_at: self.clock.now(),
                        ..current.clone()
                    },
                    // Skills are on by default (WIT-61), so turning one off is recorded.
                    (None, Some(definition)) => SkillApproval {
                        skill_id: skill_id.clone(),
                        enabled: false,
                        version: definition.version().to_owned(),
                        fingerprint: definition.fingerprint().to_owned(),
                        changed_at: self.clock.now(),
                    },
                    (None, None) => return Err(skill_not_found(skill_id, correlation_id)),
                },
            };
            let unchanged = current.is_some_and(|current| {
                current.enabled == approval.enabled
                    && (!enabled || current.fingerprint == approval.fingerprint)
            });
            if unchanged {
                return Ok(());
            }
            self.skill_approvals.save(&approval, correlation_id)?;
            self.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    if enabled {
                        "skill.enabled"
                    } else {
                        "skill.disabled"
                    },
                    correlation_id,
                )
                .field("skill_id", skill_id.as_str())
                .field("version", approval.version.as_str()),
            );
            self.publish(
                event_types::SKILL_CHANGED,
                SKILLS_SOURCE,
                correlation_id,
                json!({
                    "skill_id": skill_id.as_str(),
                    "name": definition.map(SkillDefinition::name),
                    "version": approval.version,
                    "scope": definition.map(|definition| definition.scope().as_str()),
                    "enabled": enabled,
                }),
            );
            Ok(())
        })
    }

    /// The references of the skills `agent` starts with on `runtime`: the
    /// active ones, and none for a runtime that does not declare `skills`.
    pub(crate) fn session_skills(
        &self,
        agent: &Agent,
        project: &Project,
        runtime: &dyn AgentRuntime,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<SkillRef>, CortexError> {
        let catalog = self.skill_source.discover(std::slice::from_ref(project));
        let approvals = self.skill_approvals.list(correlation_id)?;
        let effective = resolve(
            &target(agent),
            &catalog.skills,
            &approvals,
            runtime.capabilities().skills,
        );
        if !effective.entries.is_empty() {
            let delivered: Vec<String> = effective
                .delivered
                .iter()
                .map(|skill| format!("{}@{}", skill.name, skill.version))
                .collect();
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "skills.resolved", correlation_id)
                    .field("agent_id", agent.agent_id().as_str())
                    .field("delivered", delivered.join(","))
                    .field(
                        "not_delivered",
                        (effective.entries.len() - effective.delivered.len()) as u32,
                    ),
            );
        }
        Ok(effective.delivered)
    }

    fn skills_view(
        &self,
        agent_id: Option<&AgentId>,
        correlation_id: &CorrelationId,
    ) -> Result<SkillsView, CortexError> {
        let projects = self.projects.list(correlation_id)?;
        let catalog = self.skill_source.discover(&projects);
        let approvals = self.skill_approvals.list(correlation_id)?;
        let agents = self.agents.list(correlation_id)?;
        if let Some(agent_id) = agent_id
            && !agents.iter().any(|agent| agent.agent_id() == agent_id)
        {
            return Err(Agent::not_found_error(agent_id, correlation_id));
        }
        let sets: Vec<AgentSkills> = agents
            .iter()
            .map(|agent| {
                let runtime_takes_skills = self
                    .runtimes
                    .runtime(agent.runtime_id())
                    .is_some_and(|runtime| runtime.capabilities().skills);
                AgentSkills {
                    agent_id: agent.agent_id().clone(),
                    runtime_takes_skills,
                    skills: resolve(
                        &target(agent),
                        &catalog.skills,
                        &approvals,
                        runtime_takes_skills,
                    ),
                }
            })
            .collect();
        let conflicts = conflicts(sets.iter().map(|set| (&set.agent_id, &set.skills)));
        let effective =
            agent_id.and_then(|agent_id| sets.into_iter().find(|set| &set.agent_id == agent_id));
        let skills = catalog
            .skills
            .into_iter()
            .map(|definition| {
                let approval = approvals
                    .iter()
                    .find(|approval| &approval.skill_id == definition.skill_id());
                SkillView {
                    state: SkillState::of(&definition, approval),
                    definition,
                }
            })
            .collect();
        Ok(SkillsView {
            skills,
            invalid: catalog.invalid,
            conflicts,
            effective,
        })
    }
}

fn target(agent: &Agent) -> SkillTarget<'_> {
    SkillTarget {
        agent_id: agent.agent_id(),
        project_id: agent.project_id(),
        runtime_id: agent.runtime_id(),
    }
}

fn changed_since_listed(skill_id: &SkillId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "skill.changed_since_listed",
        ErrorCategory::User,
        format!("Skill {skill_id} changed on disk since it was listed"),
        correlation_id,
    )
    .with_remediation("List the skills again, check the new version, and enable it then.")
}

fn skill_not_found(skill_id: &SkillId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "skill.not_found",
        ErrorCategory::User,
        format!("No skill {skill_id} was found"),
        correlation_id,
    )
    .with_remediation("List the skills again: its folder may have been moved or renamed.")
}

fn invalid_manifest(invalid: &InvalidSkill, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "skill.invalid_manifest",
        ErrorCategory::User,
        format!(
            "Skill {} cannot be enabled: {}",
            invalid.skill_id, invalid.problem
        ),
        correlation_id,
    )
    .with_remediation(format!(
        "Fix {} in {} and enable it again.",
        cortex_domain::skill::MANIFEST_FILE,
        invalid.folder_path.display()
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cortex_domain::event::event_types;
    use cortex_domain::skill::{
        ConflictKind, EffectiveStatus, SkillCatalog, SkillManifest, SkillSource,
    };
    use cortex_domain::testing::{FakeRuntime, FakeRuntimeRegistry};
    use serde_json::{Value, json};

    use super::*;
    use crate::fixture::{Fixture, RUNTIME};

    const SKILLS_RUNTIME: &str = "skills-runtime";

    fn fixture() -> Fixture {
        Fixture::with_runtimes(
            FakeRuntimeRegistry::with([RUNTIME])
                .with_runtime(FakeRuntime::taking_skills(SKILLS_RUNTIME)),
        )
    }

    fn skill(source: SkillSource, name: &str, scope: Value, fingerprint: &str) -> SkillDefinition {
        let root = match &source {
            SkillSource::Global => PathBuf::from("C:/data/skills"),
            SkillSource::Project(_) => PathBuf::from("C:/project/.cortex/skills"),
        };
        let manifest: SkillManifest = serde_json::from_value(json!({
            "name": name,
            "version": "1.0.0",
            "description": format!("About {name}"),
            "scope": scope,
        }))
        .unwrap();
        SkillDefinition::new(source, root.join(name), manifest, fingerprint.to_owned()).unwrap()
    }

    fn global(name: &str, fingerprint: &str) -> SkillDefinition {
        skill(SkillSource::Global, name, json!("global"), fingerprint)
    }

    fn found(fixture: &Fixture, skills: Vec<SkillDefinition>) {
        fixture.skill_source.set(SkillCatalog {
            skills,
            invalid: Vec::new(),
        });
    }

    fn id(raw: &str) -> SkillId {
        SkillId::from_string(raw)
    }

    /// Enables `raw` with the fingerprint the listing shows, as the screen does.
    fn enable(fixture: &Fixture, raw: &str) -> Result<(), CortexError> {
        let fingerprint = fixture
            .api
            .list_skills(None)
            .unwrap()
            .skills
            .iter()
            .find(|skill| skill.definition.skill_id().as_str() == raw)
            .map(|skill| skill.definition.fingerprint().to_owned())
            .unwrap_or_default();
        fixture
            .api
            .set_skill_enabled(&id(raw), SkillDecision::Enable { fingerprint })
    }

    fn disable(fixture: &Fixture, raw: &str) -> Result<(), CortexError> {
        fixture
            .api
            .set_skill_enabled(&id(raw), SkillDecision::Disable)
    }

    fn decide(fixture: &Fixture, raw: &str, enabled: bool) -> Result<(), CortexError> {
        if enabled {
            enable(fixture, raw)
        } else {
            disable(fixture, raw)
        }
    }

    fn delivered_names(fixture: &Fixture, runtime: &str) -> Vec<Vec<String>> {
        fixture
            .runtimes
            .fake(runtime)
            .skills()
            .into_iter()
            .map(|skills| skills.into_iter().map(|skill| skill.name).collect())
            .collect()
    }

    #[test]
    fn only_enabled_skills_reach_the_adapter_and_disabling_keeps_the_definition() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "r"), global("style", "s")]);
        let agent = fixture.agent_on(SKILLS_RUNTIME);
        // Skills are on by default (WIT-61): the person turns `style` off.
        disable(&fixture, "global/style").unwrap();
        enable(&fixture, "global/review").unwrap();

        fixture.api.start_agent(agent.agent_id()).unwrap();
        disable(&fixture, "global/review").unwrap();
        fixture.api.restart_agent(agent.agent_id()).unwrap();

        assert_eq!(
            delivered_names(&fixture, SKILLS_RUNTIME),
            [vec!["review".to_owned()], vec![]]
        );
        assert_eq!(
            fixture.runtimes.fake(SKILLS_RUNTIME).skills()[0][0].content_path,
            PathBuf::from("C:/data/skills/review/SKILL.md")
        );
        let view = fixture.api.list_skills(None).unwrap();
        assert_eq!(view.skills.len(), 2, "disabling deletes nothing");
        assert!(
            view.skills
                .iter()
                .all(|skill| skill.state == SkillState::Disabled)
        );
    }

    #[test]
    fn a_changed_skill_is_held_back_until_it_is_enabled_again() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "v1")]);
        let agent = fixture.agent_on(SKILLS_RUNTIME);
        enable(&fixture, "global/review").unwrap();
        found(&fixture, vec![global("review", "v2")]);

        let view = fixture.api.list_skills(Some(agent.agent_id())).unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();
        fixture.api.stop_agent(agent.agent_id()).unwrap();
        enable(&fixture, "global/review").unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();

        assert_eq!(
            view.skills[0].state,
            SkillState::Changed {
                approved_version: "1.0.0".to_owned()
            }
        );
        assert_eq!(
            view.effective.unwrap().skills.entries[0].status,
            EffectiveStatus::Changed
        );
        assert_eq!(
            delivered_names(&fixture, SKILLS_RUNTIME),
            [vec![], vec!["review".to_owned()]]
        );
    }

    #[test]
    fn each_decision_publishes_one_skill_changed_event() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "r")]);

        // The skill starts on (WIT-61): repeating a decision publishes nothing.
        for enabled in [false, false, true, true] {
            decide(&fixture, "global/review", enabled).unwrap();
        }

        let changes: Vec<Value> = fixture
            .bus
            .published()
            .into_iter()
            .filter(|event| event.event_type == event_types::SKILL_CHANGED)
            .map(|event| event.payload)
            .collect();
        assert_eq!(changes.len(), 2);
        assert_eq!(changes[0]["enabled"], false);
        assert_eq!(changes[0]["name"], "review");
        assert_eq!(changes[0]["scope"], "global");
        assert_eq!(changes[0]["version"], "1.0.0");
        assert_eq!(changes[1]["enabled"], true);
    }

    #[test]
    fn enabling_content_other_than_the_one_listed_is_refused() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "v1")]);

        let error = fixture
            .api
            .set_skill_enabled(
                &id("global/review"),
                SkillDecision::Enable {
                    fingerprint: "v0".to_owned(),
                },
            )
            .unwrap_err();

        assert_eq!(error.code(), "skill.changed_since_listed");
        // Untouched: still on, as every skill nobody decided about (WIT-61).
        assert_eq!(
            fixture.api.list_skills(None).unwrap().skills[0].state,
            SkillState::Enabled
        );
        assert!(
            fixture
                .bus
                .published()
                .iter()
                .all(|event| event.event_type != event_types::SKILL_CHANGED)
        );
    }

    #[test]
    fn an_invalid_or_unknown_skill_cannot_be_enabled() {
        let fixture = fixture();
        fixture.skill_source.set(SkillCatalog {
            skills: Vec::new(),
            invalid: vec![InvalidSkill {
                skill_id: id("global/broken"),
                source: SkillSource::Global,
                folder_path: PathBuf::from("C:/data/skills/broken"),
                problem: "skill.json is missing".to_owned(),
            }],
        });

        let invalid = enable(&fixture, "global/broken").unwrap_err();
        let unknown = enable(&fixture, "global/nowhere").unwrap_err();

        assert_eq!(invalid.code(), "skill.invalid_manifest");
        assert!(invalid.message().contains("skill.json is missing"));
        assert_eq!(unknown.code(), "skill.not_found");
        assert!(
            fixture
                .bus
                .published()
                .iter()
                .all(|event| event.event_type != event_types::SKILL_CHANGED)
        );
    }

    #[test]
    fn the_same_name_in_two_scopes_is_listed_as_a_conflict_with_the_effective_set() {
        let fixture = fixture();
        let agent = fixture.agent_on(SKILLS_RUNTIME);
        let project = SkillSource::Project(agent.project_id().clone());
        found(
            &fixture,
            vec![
                global("review", "g"),
                skill(project, "review", json!("project"), "p"),
            ],
        );
        let project_skill = format!("project/{}/review", agent.project_id());
        enable(&fixture, "global/review").unwrap();
        enable(&fixture, &project_skill).unwrap();

        let view = fixture.api.list_skills(Some(agent.agent_id())).unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();

        assert_eq!(view.conflicts.len(), 1);
        assert_eq!(view.conflicts[0].kind, ConflictKind::Override);
        assert_eq!(view.conflicts[0].agents, [agent.agent_id().clone()]);
        let effective = view.effective.unwrap();
        assert!(effective.runtime_takes_skills);
        let statuses: Vec<(&str, &str)> = effective
            .skills
            .entries
            .iter()
            .map(|entry| (entry.skill_id.as_str(), entry.status.as_str()))
            .collect();
        assert_eq!(
            statuses,
            [
                (project_skill.as_str(), "delivered"),
                ("global/review", "overridden")
            ]
        );
        assert_eq!(
            fixture.runtimes.fake(SKILLS_RUNTIME).skills()[0][0].content_path,
            PathBuf::from("C:/project/.cortex/skills/review/SKILL.md")
        );
    }

    #[test]
    fn a_runtime_without_skills_starts_without_them_and_says_why() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "r")]);
        let agent = fixture.agent_on(RUNTIME);
        enable(&fixture, "global/review").unwrap();

        fixture.api.start_agent(agent.agent_id()).unwrap();
        let view = fixture.api.list_skills(Some(agent.agent_id())).unwrap();

        assert_eq!(delivered_names(&fixture, RUNTIME), [Vec::<String>::new()]);
        let effective = view.effective.unwrap();
        assert!(!effective.runtime_takes_skills);
        assert_eq!(
            effective.skills.entries[0].status,
            EffectiveStatus::RuntimeUnsupported
        );
    }

    #[test]
    fn skills_leave_the_session_environment_as_it_was() {
        let fixture = fixture();
        found(&fixture, vec![global("review", "r")]);
        let agent = fixture.agent_on(SKILLS_RUNTIME);

        fixture.api.start_agent(agent.agent_id()).unwrap();
        fixture.api.stop_agent(agent.agent_id()).unwrap();
        enable(&fixture, "global/review").unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();

        let environments = fixture.runtimes.fake(SKILLS_RUNTIME).environments();
        let names = |environment: &[(String, String)]| -> Vec<String> {
            environment.iter().map(|(name, _)| name.clone()).collect()
        };
        assert_eq!(names(&environments[0]), names(&environments[1]));
        assert_eq!(delivered_names(&fixture, SKILLS_RUNTIME)[1], ["review"]);
    }

    #[test]
    fn listing_the_skills_of_an_unknown_agent_is_refused() {
        let fixture = fixture();

        let error = fixture
            .api
            .list_skills(Some(&AgentId::from_string("nobody")))
            .unwrap_err();

        assert_eq!(error.code(), "agent.not_found");
    }
}
