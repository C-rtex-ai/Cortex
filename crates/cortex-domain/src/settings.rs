//! The settings the Core reads while it runs (S13.1, ADR 0030), changed from
//! the Settings screen and applied at once: the next routing decision and the
//! next permission request read them. They are kept as the `settings` record
//! of the data dir, typed and versioned; `config.json` stays boot-time only.

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::CorrelationId;
use crate::model_routing;

pub const SETTINGS_RECORD: &str = "settings";
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
/// The Default Model until the user picks another.
pub const DEFAULT_MODEL: &str = "sonnet";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CoreSettings {
    /// Automatic Decisions: the router picks the model of a Task's turns, and
    /// a low-risk permission request is allowed without a person. Off by
    /// default: every request waits for the user and Tasks run on the
    /// Default Model.
    pub automatic_decisions: bool,
    /// The model a Task runs on when Automatic Decisions is off, and when the
    /// router cannot decide.
    pub default_model: String,
}

impl Default for CoreSettings {
    fn default() -> Self {
        Self {
            automatic_decisions: false,
            default_model: DEFAULT_MODEL.to_owned(),
        }
    }
}

impl CoreSettings {
    /// Checks the settings against `offered`, the models the registered
    /// runtimes that switch models declare: the Default Model must be one.
    /// With none registered it only has to be a model name: no Task uses it.
    pub fn validate(
        &self,
        offered: &[String],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if !model_routing::is_model_name(&self.default_model)
            || !(offered.is_empty() || offered.contains(&self.default_model))
        {
            return Err(CortexError::new(
                "settings.invalid",
                ErrorCategory::User,
                format!(
                    "The default model {:?} is not one the runtimes offer ({})",
                    self.default_model,
                    offered.join(", ")
                ),
                correlation_id,
            )
            .with_remediation("Pick one of the models listed in Settings."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SequentialIds;

    fn offered() -> Vec<String> {
        ["sonnet", "opus", "haiku"].map(str::to_owned).to_vec()
    }

    #[test]
    fn the_defaults_are_off_and_sonnet_and_valid() {
        let cid = CorrelationId::generate(&SequentialIds::new("c"));
        let settings = CoreSettings::default();
        assert!(!settings.automatic_decisions);
        assert_eq!(settings.default_model, "sonnet");
        settings.validate(&offered(), &cid).unwrap();
    }

    #[test]
    fn a_default_model_outside_the_registry_is_refused() {
        let cid = CorrelationId::generate(&SequentialIds::new("c"));
        for model in ["gpt-5", "", "Opus"] {
            let settings = CoreSettings {
                automatic_decisions: true,
                default_model: model.to_owned(),
            };
            let error = settings.validate(&offered(), &cid).unwrap_err();
            assert_eq!(error.code(), "settings.invalid", "{model:?}");
        }
    }

    #[test]
    fn unknown_fields_are_refused_when_read() {
        let read = serde_json::from_value::<CoreSettings>(serde_json::json!({
            "automatic_decisions": true, "default_model": "opus", "theme": "light"
        }));
        assert!(read.is_err());
    }
}
