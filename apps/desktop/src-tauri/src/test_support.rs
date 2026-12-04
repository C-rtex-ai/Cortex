//! A real Core on a temporary data directory behind Tauri's mock runtime, so
//! the tests call the real commands and mock nothing of the Core.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_application::CortexApi;
use cortex_bootstrap::{BootOptions, LaunchAtSignIn, RunningCore};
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

    /// Writes `config.json` (the one `config` returns, or the defaults) before
    /// the Core starts. `config` receives the temporary root. Unless it says
    /// otherwise, the MCP server is off: these Cores must not compete for the
    /// port of a real Cortex.
    pub fn start_with_config(config: impl FnOnce(&Path) -> Option<Value>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let data_dir = root.path().join("Cortex Data");
        let mut config =
            config(root.path()).unwrap_or_else(|| serde_json::json!({ "schema_version": 1 }));
        if let Some(fields) = config.as_object_mut() {
            fields
                .entry("mcp")
                .or_insert_with(|| serde_json::json!({ "enabled": false }));
        }
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(data_dir.join("config.json"), config.to_string()).unwrap();
        let core = Arc::new(
            cortex_bootstrap::start_isolated(BootOptions {
                data_dir: Some(data_dir),
            })
            .unwrap(),
        );
        let app = tauri::test::mock_app();
        let history = cortex_bootstrap::workspace_history_in(root.path().join("History"));
        // Never the real `Run` key: no test may make Windows start Cortex.
        let startup = LaunchAtSignIn::at(r"Software\Cortex-tests\never-written", "Cortex");
        app.manage(CoreState::running_with(
            Arc::clone(&core),
            Some(history),
            startup,
        ));
        Self { app, core, root }
    }

    pub fn state(&self) -> State<'_, CoreState> {
        self.app.state()
    }

    pub fn api(&self) -> &CortexApi {
        self.core.api()
    }

    /// The loopback port and the user's token of the MCP server, for a Core
    /// started with `{"mcp": {"port": 0}}` in its config.
    pub fn mcp(&self) -> (u16, String) {
        let port = self
            .core
            .mcp_endpoint()
            .expect("the MCP server is up")
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.strip_suffix("/mcp"))
            .and_then(|port| port.parse().ok())
            .expect("a loopback endpoint");
        // Off until the user turns it on (SEC-002).
        self.api().set_local_token_enabled(true).unwrap();
        let token = self.api().reveal_local_token().unwrap();
        (port, token.expose().to_owned())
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

    /// A folder next to the Harness's, whose `.cortex` folder is a workspace
    /// with the MCP server off.
    pub fn other_workspace(&self, name: &str) -> PathBuf {
        let dir = self.root.path().join(name);
        let data_dir = dir.join(".cortex");
        fs::create_dir_all(&data_dir).unwrap();
        fs::write(
            data_dir.join("config.json"),
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
        dir
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.state().release_events();
        // Teardown only: the shutdown itself is covered by the Core's tests.
        // The state's Core is another one after a workspace switch.
        let _ = self.state().shutdown();
        let _ = self.core.shutdown();
    }
}
