//! The Core as Tauri-managed state, shared by every command.

use std::sync::{Arc, Mutex, PoisonError};

use cortex_application::{CortexApi, CortexError, Subscription};
use cortex_bootstrap::RunningCore;
use tauri::{AppHandle, Runtime};

use crate::dto::{CoreStatusDto, ErrorDto, McpStatusDto};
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
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"));
        self.status_with_home(home.as_deref().and_then(std::ffi::OsStr::to_str))
    }

    /// `status` with the home directory that `data_dir_display` abbreviates.
    pub fn status_with_home(&self, home: Option<&str>) -> CoreStatusDto {
        let version = env!("CARGO_PKG_VERSION");
        match &self.core {
            Ok(core) => {
                let data_dir = core.data_dir().to_string_lossy().into_owned();
                CoreStatusDto {
                    version,
                    phase: Some(core.api().phase().as_str()),
                    startup_error: None,
                    data_dir_display: Some(abbreviate_home(&data_dir, home)),
                    data_dir: Some(data_dir),
                    mcp: core.mcp_endpoint().map(|endpoint| McpStatusDto {
                        endpoint: endpoint.to_owned(),
                        public_url: core.mcp_public_url().map(str::to_owned),
                    }),
                }
            }
            Err(startup_error) => CoreStatusDto {
                version,
                phase: None,
                startup_error: Some(startup_error.clone()),
                data_dir: None,
                data_dir_display: None,
                mcp: None,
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

/// Writes the leading `home` of `path` as `~` (Windows paths compare without
/// regard to case); a path that merely shares the text, like `C:\Users\artur2`
/// next to `C:\Users\artur`, is left alone.
fn abbreviate_home(path: &str, home: Option<&str>) -> String {
    let home = home
        .map(|home| home.trim_end_matches(['\\', '/']))
        .filter(|home| !home.is_empty());
    let Some(home) = home else {
        return path.to_owned();
    };
    let Some(prefix) = path.get(..home.len()) else {
        return path.to_owned();
    };
    let same = if cfg!(windows) {
        prefix.eq_ignore_ascii_case(home)
    } else {
        prefix == home
    };
    let rest = &path[home.len()..];
    if same && (rest.is_empty() || rest.starts_with(['\\', '/'])) {
        format!("~{rest}")
    } else {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::abbreviate_home;

    #[test]
    fn the_home_directory_becomes_a_tilde() {
        assert_eq!(
            abbreviate_home(
                r"C:\Users\artur\AppData\Local\Cortex",
                Some(r"C:\Users\artur")
            ),
            r"~\AppData\Local\Cortex"
        );
        assert_eq!(
            abbreviate_home("/home/artur/.local/share/Cortex", Some("/home/artur/")),
            "~/.local/share/Cortex"
        );
        assert_eq!(
            abbreviate_home(r"C:\Users\artur", Some(r"C:\Users\artur")),
            "~"
        );
    }

    #[test]
    fn a_path_outside_the_home_or_without_a_home_is_unchanged() {
        let outside = r"D:\Data\Cortex";
        assert_eq!(abbreviate_home(outside, Some(r"C:\Users\artur")), outside);
        assert_eq!(abbreviate_home(outside, None), outside);
        assert_eq!(abbreviate_home(outside, Some("")), outside);
        // Same text, different directory.
        let sibling = r"C:\Users\artur2\Cortex";
        assert_eq!(abbreviate_home(sibling, Some(r"C:\Users\artur")), sibling);
        // A multi-byte character at the cut must not panic.
        assert_eq!(abbreviate_home("é", Some("abc")), "é");
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_match_the_home_without_regard_to_case() {
        assert_eq!(
            abbreviate_home(r"c:\users\ARTUR\Cortex", Some(r"C:\Users\artur")),
            r"~\Cortex"
        );
    }
}
