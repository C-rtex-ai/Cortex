//! A real Core on a temporary data directory behind Tauri's mock runtime, so
//! the tests call the real commands and mock nothing of the Core.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_application::CortexApi;
use cortex_bootstrap::{BootOptions, RunningCore};
use serde_json::Value;
use tauri::test::MockRuntime;
use tauri::{App, Manager, State};

use crate::state::CoreState;

pub struct Harness {
    // Dropped in this order: the state's share of the Core, then ours (which
    // closes the log file), then the directory that holds it.
    pub app: App<MockRuntime>,
    core: Arc<RunningCore>,
    root: tempfile::TempDir,
}

impl Harness {
    pub fn start() -> Self {
        Self::start_with_config(|_| None)
    }

    /// Writes `config.json` (when `config` returns one) before the Core starts.
    /// `config` receives the temporary root.
    pub fn start_with_config(config: impl FnOnce(&Path) -> Option<Value>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("Cortex Data");
        if let Some(config) = config(root.path()) {
            fs::create_dir_all(&data_dir).unwrap();
            fs::write(data_dir.join("config.json"), config.to_string()).unwrap();
        }
        let core = Arc::new(
            cortex_bootstrap::start(BootOptions {
                data_dir: Some(data_dir),
            })
            .unwrap(),
        );
        let app = tauri::test::mock_app();
        app.manage(CoreState::running(Arc::clone(&core)));
        Self { app, core, root }
    }

    pub fn state(&self) -> State<'_, CoreState> {
        self.app.state()
    }

    pub fn api(&self) -> &CortexApi {
        self.core.api()
    }

    /// An existing directory a Project can point at.
    pub fn project_dir(&self) -> PathBuf {
        let dir = self.root.path().join("My Project");
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    pub fn missing_dir(&self) -> PathBuf {
        self.root.path().join("No Such Dir")
    }

    pub fn data_dir(&self) -> PathBuf {
        self.root.path().join("Cortex Data")
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.state().release_events();
        // Teardown only: the shutdown itself is covered by the Core's tests.
        let _ = self.core.shutdown();
    }
}
