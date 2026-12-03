//! The Behaviours screen (ADR 0016): what `behaviors.json` defines and what
//! it decides for an Agent. The screen also turns a behavior on or off,
//! adds, replaces and removes one: the file is written and what it says
//! applies at once.

use std::sync::{Arc, Mutex, PoisonError, RwLock};

use cortex_domain::behavior::{
    BehaviorCatalog, BehaviorConflict, BehaviorDefinition, EffectiveBehaviors,
    IgnoredPermissions, InvalidEntry, SCHEMA_VERSION,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId};
use serde_json::{Value, json};

use crate::{Access, CortexApi};

/// The storage key of `behaviors.json`, the one `cortex-infrastructure` reads
/// at boot.
const BEHAVIORS_RECORD: &str = "behaviors";

/// The behaviors in force. Replaced whole when the Behaviours screen edits
/// them; a reader keeps the catalog it took until it is done.
#[derive(Default)]
pub struct LiveBehaviors {
    catalog: RwLock<Arc<BehaviorCatalog>>,
    /// One edit of the file at a time: each reads it, changes it and writes it.
    editing: Mutex<()>,
}

impl LiveBehaviors {
    pub fn new(catalog: BehaviorCatalog) -> Self {
        Self {
            catalog: RwLock::new(Arc::new(catalog)),
            editing: Mutex::new(()),
        }
    }

    pub fn current(&self) -> Arc<BehaviorCatalog> {
        Arc::clone(&self.catalog.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn replace(&self, catalog: BehaviorCatalog) {
        *self.catalog.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(catalog);
    }
}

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
            let catalog = self.behaviors.current();
            let effective = agent_id
                .map(|agent_id| {
                    let agent = self.agents.get(agent_id, correlation_id)?;
                    Ok::<_, CortexError>(AgentBehaviors {
                        agent_id: agent_id.clone(),
                        behaviors: catalog.resolve(Some(agent.project_id()), Some(agent.agent_id())),
                    })
                })
                .transpose()?;
            Ok(BehaviorsView {
                behaviors: catalog.behaviors().to_vec(),
                invalid: catalog.invalid().to_vec(),
                ignored_permissions: catalog.ignored_permissions().to_vec(),
                conflicts: catalog.conflicts(),
                effective,
            })
        })
    }
}

impl CortexApi {
    /// Turns the behavior `name` on or off; `behavior.not_found` when the
    /// file has none of that name.
    pub fn set_behavior_enabled(&self, name: &str, enabled: bool) -> Result<BehaviorsView, CortexError> {
        self.edit_behaviors("set_behavior_enabled", |entries, correlation_id| {
            let entry = entries
                .iter_mut()
                .find(|entry| entry_name(entry) == Some(name))
                .ok_or_else(|| not_found(name, correlation_id))?;
            let Value::Object(fields) = entry else {
                return Err(not_found(name, correlation_id));
            };
            fields.insert("enabled".to_owned(), Value::Bool(enabled));
            Ok(())
        })
    }

    /// Removes the behavior `name` from the file.
    pub fn remove_behavior(&self, name: &str) -> Result<BehaviorsView, CortexError> {
        self.edit_behaviors("remove_behavior", |entries, correlation_id| {
            let before = entries.len();
            entries.retain(|entry| entry_name(entry) != Some(name));
            if entries.len() == before {
                return Err(not_found(name, correlation_id));
            }
            Ok(())
        })
    }

    /// Adds `entry`, an object shaped like an entry of `behaviors.json`, or
    /// replaces the behavior of the same name. An entry the Domain does not
    /// accept is refused with its problem (`behavior.invalid`) and nothing is
    /// written.
    pub fn save_behavior(&self, entry: Value) -> Result<BehaviorsView, CortexError> {
        self.edit_behaviors("save_behavior", |entries, correlation_id| {
            let checked = BehaviorCatalog::parse(&json!({ "behaviors": [entry.clone()] }));
            if let Some(problem) = checked.invalid().first() {
                return Err(invalid(problem.problem.clone(), correlation_id));
            }
            let Some(name) = entry_name(&entry).map(str::to_owned) else {
                return Err(invalid("A behavior needs a name.".to_owned(), correlation_id));
            };
            match entries.iter_mut().find(|held| entry_name(held) == Some(name.as_str())) {
                Some(held) => *held = entry,
                None => entries.push(entry),
            }
            Ok(())
        })
    }

    /// Reads `behaviors.json`, lets `edit` change its entries, writes it and
    /// puts what it now says in force. A file that cannot be read is left as
    /// it is: the person fixes it by hand first.
    fn edit_behaviors(
        &self,
        operation: &'static str,
        edit: impl FnOnce(&mut Vec<Value>, &CorrelationId) -> Result<(), CortexError>,
    ) -> Result<BehaviorsView, CortexError> {
        self.run_use_case(operation, Access::Write, |correlation_id| {
            let _one_at_a_time = self
                .behaviors
                .editing
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let fields = self
                .policy_storage
                .read_record(BEHAVIORS_RECORD, SCHEMA_VERSION, correlation_id)?
                .unwrap_or_else(|| json!({ "behaviors": [] }));
            let mut entries = match fields.get("behaviors") {
                None => Vec::new(),
                Some(Value::Array(entries)) => entries.clone(),
                Some(_) => {
                    return Err(invalid(
                        "behaviors.json does not hold a list of behaviors; fix it by hand first.".to_owned(),
                        correlation_id,
                    ));
                }
            };
            edit(&mut entries, correlation_id)?;
            let fields = json!({ "behaviors": entries });
            self.policy_storage
                .write_record(BEHAVIORS_RECORD, SCHEMA_VERSION, &fields, correlation_id)?;
            self.behaviors.replace(BehaviorCatalog::parse(&fields));
            Ok(())
        })?;
        self.list_behaviors(None)
    }
}

fn entry_name(entry: &Value) -> Option<&str> {
    entry.get("name").and_then(Value::as_str)
}

fn not_found(name: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "behavior.not_found",
        ErrorCategory::User,
        format!("There is no behavior named {name}."),
        correlation_id,
    )
}

fn invalid(problem: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new("behavior.invalid", ErrorCategory::User, problem, correlation_id)
}
