//! The Behaviours screen (ADR 0016): what `behaviors.json` defines and what
//! it decides for an Agent. Read only: the file is edited by hand and read at
//! boot.

use cortex_domain::behavior::{
    BehaviorConflict, BehaviorDefinition, EffectiveBehaviors, IgnoredPermissions, InvalidEntry,
};
use cortex_domain::error::CortexError;
use cortex_domain::ids::AgentId;

use crate::{Access, CortexApi};

/// The behaviors read at boot: the valid ones by name, the invalid entries,
/// the permission requests that were ignored, the conflicts (neither side
/// applies), and, for the Agent asked for, the effective values with their
/// source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorsView {
    pub behaviors: Vec<BehaviorDefinition>,
    pub invalid: Vec<InvalidEntry>,
    pub ignored_permissions: Vec<IgnoredPermissions>,
    pub conflicts: Vec<BehaviorConflict>,
    pub effective: Option<AgentBehaviors>,
}

/// What the behaviors decide for one Agent, from its project and its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentBehaviors {
    pub agent_id: AgentId,
    pub behaviors: EffectiveBehaviors,
}

impl CortexApi {
    /// The behaviors and, for `agent_id`, what they decide for that Agent;
    /// `agent.not_found` when there is no such Agent.
    pub fn list_behaviors(&self, agent_id: Option<&AgentId>) -> Result<BehaviorsView, CortexError> {
        self.run_use_case("list_behaviors", Access::Read, |correlation_id| {
            let effective = agent_id
                .map(|agent_id| {
                    let agent = self.agents.get(agent_id, correlation_id)?;
                    Ok::<_, CortexError>(AgentBehaviors {
                        agent_id: agent_id.clone(),
                        behaviors: self
                            .behaviors
                            .resolve(Some(agent.project_id()), Some(agent.agent_id())),
                    })
                })
                .transpose()?;
            Ok(BehaviorsView {
                behaviors: self.behaviors.behaviors().to_vec(),
                invalid: self.behaviors.invalid().to_vec(),
                ignored_permissions: self.behaviors.ignored_permissions().to_vec(),
                conflicts: self.behaviors.conflicts(),
                effective,
            })
        })
    }
}
