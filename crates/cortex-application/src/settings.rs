//! The settings the Core reads while it runs (S13.1, ADR 0030): Automatic
//! Decisions and the Default Model. They are read once at build, kept in
//! memory, and replaced whole by `update_settings`, which saves them first:
//! the next routing decision and the next permission request see the change.
//! A change never touches a permission request that already waits.

use std::sync::{Arc, Mutex, PoisonError, RwLock};

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use cortex_domain::model_routing::MODEL_SWITCHING;
use cortex_domain::ports::{
    LogLevel, LogPort, LogRecord, RouterStatus, RuntimeRegistryPort, SettingsRepository,
};
use cortex_domain::runtime::ModelOptions;
use cortex_domain::settings::CoreSettings;
use serde_json::json;

use crate::{Access, CortexApi};

const MODULE: &str = "application.settings";

/// The settings as the Settings screen shows them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SettingsView {
    pub settings: CoreSettings,
    /// The models the Default Model may be: those the registered runtimes
    /// that switch models declare, in order, without repeats.
    pub models: Vec<String>,
    pub router: RouterStatus,
    /// Why the saved settings could not be read; the defaults are in effect
    /// until they are saved again.
    pub problem: Option<String>,
}

pub(crate) struct SettingsBoard {
    repository: Arc<dyn SettingsRepository>,
    current: RwLock<CoreSettings>,
    problem: Mutex<Option<String>>,
    /// Serializes the saves, so the one kept in memory is the one on disk.
    writer: Mutex<()>,
}

impl SettingsBoard {
    /// Reads the saved settings: none saved means the defaults, an unreadable
    /// record means the defaults too, with the reason kept and logged.
    pub(crate) fn load(
        repository: Arc<dyn SettingsRepository>,
        log: &dyn LogPort,
        correlation_id: &CorrelationId,
    ) -> Self {
        let (current, problem) = match repository.load(correlation_id) {
            Ok(saved) => (saved.unwrap_or_default(), None),
            Err(error) => {
                log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        MODULE,
                        "settings.unreadable",
                        correlation_id,
                    )
                    .field("code", error.code())
                    .field("message", error.message().to_owned()),
                );
                (CoreSettings::default(), Some(error.message().to_owned()))
            }
        };
        Self {
            repository,
            current: RwLock::new(current),
            problem: Mutex::new(problem),
            writer: Mutex::new(()),
        }
    }

    /// The settings in effect now.
    pub(crate) fn current(&self) -> CoreSettings {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn problem(&self) -> Option<String> {
        self.problem
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn replace(
        &self,
        settings: CoreSettings,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        self.repository.save(&settings, correlation_id)?;
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = settings;
        *self.problem.lock().unwrap_or_else(PoisonError::into_inner) = None;
        Ok(())
    }
}

pub(crate) fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The model names the registered runtimes that switch models declare.
pub(crate) fn offered_models(runtimes: &dyn RuntimeRegistryPort) -> Vec<String> {
    let mut models: Vec<String> = Vec::new();
    for runtime in runtimes.runtimes() {
        if !runtime.capabilities().declared().contains(&MODEL_SWITCHING) {
            continue;
        }
        if let ModelOptions::Fixed(names) = runtime.models().options {
            for name in names {
                if !models.iter().any(|known| known == name) {
                    models.push((*name).to_owned());
                }
            }
        }
    }
    models
}

impl CortexApi {
    pub fn settings(&self) -> Result<SettingsView, CortexError> {
        self.run_use_case("settings", Access::Read, |_| Ok(self.settings_view()))
    }

    /// Validates and saves `settings`, then applies them. Pending permission
    /// requests stay as they are: a change neither approves nor drops them.
    pub fn update_settings(&self, settings: CoreSettings) -> Result<SettingsView, CortexError> {
        self.run_use_case("update_settings", Access::Write, |correlation_id| {
            settings.validate(&offered_models(self.runtimes.as_ref()), correlation_id)?;
            self.settings.replace(settings.clone(), correlation_id)?;
            if settings.automatic_decisions {
                self.router.warm();
            }
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "settings.changed", correlation_id)
                    .field("automatic_decisions", on_off(settings.automatic_decisions))
                    .field("default_model", settings.default_model.clone()),
            );
            self.publish(
                "settings.changed",
                "Settings",
                correlation_id,
                json!({
                    "automatic_decisions": settings.automatic_decisions,
                    "default_model": settings.default_model,
                }),
            );
            Ok(self.settings_view())
        })
    }

    /// At boot: with Automatic Decisions on, the router starts loading now,
    /// not at the first Task.
    pub fn warm_router(&self) {
        if self.settings.current().automatic_decisions {
            self.router.warm();
        }
    }

    fn settings_view(&self) -> SettingsView {
        SettingsView {
            settings: self.settings.current(),
            models: offered_models(self.runtimes.as_ref()),
            router: self.router.status(),
            problem: self.settings.problem(),
        }
    }
}

#[cfg(test)]
mod tests;
