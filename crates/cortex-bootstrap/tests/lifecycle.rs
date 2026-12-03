//! Starts and stops the real Core (real filesystem, lock, config and log) in
//! temporary data directories.

use std::fs;
use std::path::{Path, PathBuf};
use std::thread;

use cortex_bootstrap::{BootOptions, RunningCore, WindowStep, start_isolated};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::lifecycle::CorePhase;
use serde_json::Value;

fn data_dir(root: &tempfile::TempDir) -> PathBuf {
    // Spaces in paths are the norm on Windows (Plan §47.3).
    root.path().join("Cortex Data")
}

/// Starts the Core without the MCP server unless the test wrote a
/// configuration of its own: its port (47821) belongs to whoever has it first,
/// and these tests are about the lifecycle, not about the socket.
fn boot(data_dir: &Path) -> Result<RunningCore, CortexError> {
    let config_file = data_dir.join("config.json");
    if !config_file.exists() {
        fs::create_dir_all(data_dir).unwrap();
        fs::write(
            &config_file,
            r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
        )
        .unwrap();
    }
    start_isolated(BootOptions {
        data_dir: Some(data_dir.to_path_buf()),
    })
}

/// The log records, without the health checks the boot starts in the
/// background (`runtime.health_changed`, ADR 0009): they land at any moment.
fn logged(data_dir: &Path) -> Vec<Value> {
    fs::read_to_string(data_dir.join("logs").join("cortex.log"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["event"] != "runtime.health_changed")
        .collect()
}

fn events(records: &[Value]) -> Vec<&str> {
    records
        .iter()
        .map(|record| record["event"].as_str().unwrap())
        .collect()
}

#[test]
fn starts_ready_then_drains_and_stops_in_order() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);

    let core = boot(&data_dir).expect("core starts");
    assert_eq!(core.api().phase(), CorePhase::Ready);
    assert!(data_dir.join("config.json").is_file());
    // The UI shows this as the workspace: it is the directory the Core resolved.
    assert_eq!(core.data_dir(), data_dir.as_path());

    core.shutdown().unwrap();
    assert_eq!(core.api().phase(), CorePhase::Stopped);

    let records = logged(&data_dir);
    assert_eq!(
        events(&records),
        [
            "core.starting",
            "config.loaded",
            "recovery.completed",
            "core.ready",
            "core.draining",
            "core.stopped"
        ]
    );
    let startup_id = &records[0]["correlation_id"];
    let shutdown_id = &records[4]["correlation_id"];
    assert!(
        records[..4]
            .iter()
            .all(|record| &record["correlation_id"] == startup_id),
        "the recovery runs under the startup's correlation id"
    );
    assert!(
        records[4..]
            .iter()
            .all(|record| &record["correlation_id"] == shutdown_id)
    );
    assert_ne!(startup_id, shutdown_id);
    assert_eq!(records[1]["fields"]["source"], "file");
}

#[test]
fn a_window_that_cannot_open_is_logged_as_an_error_before_the_drain() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let core = boot(&data_dir).expect("core starts");

    core.record_window_unavailable();
    core.shutdown().unwrap();

    let records = logged(&data_dir);
    assert_eq!(
        events(&records)[4..],
        ["window.unavailable", "core.draining", "core.stopped"]
    );
    assert_eq!(records[4]["level"], "error");
    assert!(records[4]["fields"]["remediation"].is_string());
}

#[test]
fn the_steps_of_a_window_closing_are_logged_in_order_before_the_drain() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let core = boot(&data_dir).expect("core starts");

    core.record_window_step(WindowStep::CloseRequested, Some("main"));
    core.record_window_step(WindowStep::Destroyed, Some("main"));
    core.record_window_step(WindowStep::ExitRequested, None);
    core.shutdown().unwrap();

    let records = logged(&data_dir);
    assert_eq!(
        events(&records)[4..],
        [
            "window.close_requested",
            "window.destroyed",
            "window.exit_requested",
            "core.draining",
            "core.stopped"
        ]
    );
    assert_eq!(records[4]["fields"]["window"], "main");
    assert_eq!(records[5]["fields"]["window"], "main");
    assert!(records[6]["fields"].get("window").is_none());
    assert!(records[4..7].iter().all(|record| record["level"] == "info"));
}

#[test]
fn a_close_that_stalls_is_logged_as_an_error_before_the_drain() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let core = boot(&data_dir).expect("core starts");

    core.record_window_step(WindowStep::CloseRequested, Some("main"));
    core.record_window_close_stalled(10);
    core.shutdown().unwrap();

    let records = logged(&data_dir);
    assert_eq!(
        events(&records)[4..],
        [
            "window.close_requested",
            "window.close_stalled",
            "core.draining",
            "core.stopped"
        ]
    );
    assert_eq!(records[5]["level"], "error");
    assert_eq!(records[5]["fields"]["waited_secs"], 10);
}

#[test]
fn shutdown_is_idempotent_even_when_called_concurrently() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let core = boot(&data_dir).unwrap();

    thread::scope(|scope| {
        let first = scope.spawn(|| core.shutdown());
        let second = scope.spawn(|| core.shutdown());
        first.join().unwrap().unwrap();
        second.join().unwrap().unwrap();
    });
    core.shutdown().unwrap();

    assert_eq!(core.api().phase(), CorePhase::Stopped);
    let stopped = events(&logged(&data_dir))
        .into_iter()
        .filter(|event| *event == "core.stopped")
        .count();
    assert_eq!(stopped, 1);
}

#[test]
fn second_instance_on_the_same_data_dir_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    let first = boot(&data_dir).unwrap();

    let error = boot(&data_dir).err().expect("second instance is refused");

    assert_eq!(error.code(), "instance.already_running");
    assert_eq!(error.category(), ErrorCategory::User);
    assert!(error.message().contains(&data_dir.display().to_string()));
    assert_eq!(first.api().phase(), CorePhase::Ready);

    first.shutdown().unwrap();
    let restarted = boot(&data_dir).expect("data dir is free after shutdown");
    restarted.shutdown().unwrap();
}

#[test]
fn invalid_config_fails_startup_with_an_actionable_error_and_releases_the_lock() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    fs::create_dir_all(&data_dir).unwrap();
    let config_file = data_dir.join("config.json");
    fs::write(
        &config_file,
        r#"{"schema_version": 1, "logging": {"level": "verbose"}}"#,
    )
    .unwrap();

    let error = boot(&data_dir).err().expect("invalid config is rejected");

    assert_eq!(error.code(), "config.invalid");
    assert_eq!(error.category(), ErrorCategory::User);
    assert!(error.message().contains("`logging.level`"));
    assert!(error.message().contains(&config_file.display().to_string()));
    assert!(error.remediation().unwrap().contains("`logging.level`"));

    fs::write(
        &config_file,
        r#"{"schema_version": 1, "logging": {"level": "debug"}, "mcp": {"enabled": false}}"#,
    )
    .unwrap();
    let core = boot(&data_dir).expect("starts once the config is fixed");
    assert_eq!(logged(&data_dir)[1]["fields"]["source"], "file");
    core.shutdown().unwrap();
}

/// QA-010: Reset keeps the file that kept Cortex from starting as
/// `config.json.invalid`, so the next start writes the defaults anew.
#[test]
fn a_config_set_aside_keeps_what_the_user_wrote_and_frees_its_place() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("config.json"), "{ not json").unwrap();
    assert_eq!(boot(&data_dir).err().unwrap().code(), "config.invalid");

    let aside = cortex_bootstrap::set_aside_config(&BootOptions {
        data_dir: Some(data_dir.clone()),
    })
    .unwrap();

    assert_eq!(aside, data_dir.join("config.json.invalid"));
    assert_eq!(fs::read_to_string(&aside).unwrap(), "{ not json");
    assert!(!data_dir.join("config.json").exists());
    let core = boot(&data_dir).expect("starts with the defaults");
    core.shutdown().unwrap();
}

/// QA B-06: one damaged record stopped the whole Core with no way out but a
/// hand edit. It can be moved aside, as `<name>.json.corrupt`, like the config.
#[test]
fn a_damaged_record_set_aside_lets_the_core_start_without_it() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = data_dir(&root);
    boot(&data_dir).unwrap().shutdown().unwrap();
    let damaged = r#"{"schema_version": 1, "agents": [ {"id": broken"#;
    fs::write(data_dir.join("agents.json"), damaged).unwrap();
    assert_eq!(boot(&data_dir).err().unwrap().code(), "storage.corrupt_record");

    let moved = cortex_bootstrap::set_aside_corrupt_records(&BootOptions {
        data_dir: Some(data_dir.clone()),
    })
    .unwrap();

    assert_eq!(moved, [data_dir.join("agents.json.corrupt")]);
    assert_eq!(fs::read_to_string(&moved[0]).unwrap(), damaged);
    assert!(data_dir.join("config.json").exists(), "the valid config stays");
    let core = boot(&data_dir).expect("starts without the damaged record");
    assert!(core.api().list_agents().unwrap().is_empty());
    core.shutdown().unwrap();
    let nothing = cortex_bootstrap::set_aside_corrupt_records(&BootOptions {
        data_dir: Some(data_dir.clone()),
    });
    assert_eq!(nothing.unwrap_err().code(), "storage.nothing_to_set_aside");
}
