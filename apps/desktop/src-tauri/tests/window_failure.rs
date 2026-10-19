//! The real binary with a window its runtime cannot create (QA F-02): it ran on
//! with no window, holding the data directory, and nothing could close it. It
//! must leave by itself, through the Core's shutdown.
// Debug builds only: a release build without the WebView2 runtime shows Tauri's
// "runtime not found" dialog and waits for the user, which no test can click.
#![cfg(all(windows, debug_assertions))]

use std::fs;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

/// A fast failure leaves in well under a second; this is slack for a loaded
/// machine, and still far below the guard's 30 s.
const LEAVES_WITHIN: Duration = Duration::from_secs(20);

/// Ends the child it holds if the test fails before the child is gone.
struct Running(Child);

impl Running {
    fn wait_for_exit(&mut self, within: Duration) -> Option<ExitStatus> {
        let deadline = Instant::now() + within;
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return Some(status);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}

#[test]
fn a_window_the_runtime_cannot_create_ends_the_app_through_the_shutdown() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    fs::create_dir_all(&data_dir).unwrap();
    // Off, so this Core does not compete for the port of a real Cortex.
    fs::write(
        data_dir.join("config.json"),
        r#"{ "schema_version": 1, "mcp": { "enabled": false } }"#,
    )
    .unwrap();

    let mut app = Running(
        Command::new(env!("CARGO_BIN_EXE_cortex-desktop"))
            .env("CORTEX_DATA_DIR", &data_dir)
            .env("WEBVIEW2_USER_DATA_FOLDER", root.path().join("WebView2"))
            // A folder with no browser in it: WebView2 cannot start, so the
            // runtime cannot create the window.
            .env(
                "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER",
                root.path().join("None"),
            )
            .env_remove("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );

    let status = app
        .wait_for_exit(LEAVES_WITHIN)
        .expect("the app has no window and stays alive");
    assert!(!status.success(), "leaving without a window is a failure");

    let log = fs::read_to_string(data_dir.join("logs").join("cortex.log")).unwrap();
    let events: Vec<String> = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| record["event"].as_str().map(str::to_owned))
        .collect();
    let position = |event: &str| {
        events
            .iter()
            .position(|logged| logged == event)
            .unwrap_or_else(|| panic!("`{event}` was not logged: {events:?}"))
    };
    assert!(position("window.unavailable") < position("core.draining"));
    assert!(position("core.draining") < position("core.stopped"));
}
