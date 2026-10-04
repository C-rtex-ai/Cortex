//! The Core as Tauri-managed state, shared by every command.

use std::sync::{Arc, Mutex, PoisonError};

use cortex_application::{CortexApi, CortexError, Subscription};
use cortex_bootstrap::RunningCore;
use tauri::{AppHandle, Runtime};

use crate::dto::{CoreStatusDto, ErrorDto};
use crate::events;

/// Either the running Core or why it did not start: the window opens in both
/// cases so the UI can show the startup error (ADR 0004).
pub struct CoreState {
    core: Result<Arc<RunningCore>, ErrorDto>,
    /// Keeps the event bridge subscribed until [`CoreState::release_events`].
    events: Mutex<Option<Subscription>>,
}

impl CoreState {
    pub fn running(core: Arc<RunningCore>) -> Self {
        Self {
            core: Ok(core),
            events: Mutex::new(None),
        }
    }

    pub fn unavailable(startup_error: &CortexError) -> Self {
        Self {
            core: Err(ErrorDto::from(startup_error)),
            events: Mutex::new(None),
        }
    }

    pub fn status(&self) -> CoreStatusDto {
        let version = env!("CARGO_PKG_VERSION");
        match &self.core {
            Ok(core) => CoreStatusDto {
                version,
                phase: Some(core.api().phase().as_str()),
                startup_error: None,
            },
            Err(startup_error) => CoreStatusDto {
                version,
                phase: None,
                startup_error: Some(startup_error.clone()),
            },
        }
    }

    /// Runs one Cortex API call on a blocking thread: `start_agent` waits up
    /// to 60 s and nothing may stall the window's thread. With the Core
    /// unavailable it rejects with the startup error instead.
    pub async fn call<T, F>(&self, call: F) -> Result<T, ErrorDto>
    where
        T: Send + 'static,
        F: FnOnce(&CortexApi) -> Result<T, CortexError> + Send + 'static,
    {
        let core = Arc::clone(self.core.as_ref().map_err(Clone::clone)?);
        tauri::async_runtime::spawn_blocking(move || {
            call(core.api()).map_err(|error| ErrorDto::from(&error))
        })
        .await
        .map_err(|error| ErrorDto::task_failed(&error))?
    }

    /// Forwards the Core's events to the window; does nothing without a Core.
    pub fn forward_events<R: Runtime>(&self, app: AppHandle<R>) {
        if let Ok(core) = &self.core {
            *self.subscription() = Some(events::subscribe(core.api(), app));
        }
    }

    /// Stops forwarding. The shutdown stops the Agents and so publishes events
    /// the closing window can no longer receive; call this before it.
    pub fn release_events(&self) {
        drop(self.subscription().take());
    }

    fn subscription(&self) -> std::sync::MutexGuard<'_, Option<Subscription>> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
