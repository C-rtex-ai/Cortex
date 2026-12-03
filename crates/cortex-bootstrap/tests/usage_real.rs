//! The real reads of every CLI's usage (ADR 0042, ADR 0051): each installed
//! CLI of this machine shows at least one limit. Ignored: it needs the six
//! CLIs signed in, and the snapshots that an interactive session of Claude
//! Code and of Antigravity leaves through their status lines in
//! `%LOCALAPPDATA%\Cortex\usage`. No model request is made: every reader asks
//! a read-only interface (app-server, stats, profile, local history, the
//! usage service, a snapshot file).
//!
//! `cargo test -p cortex-bootstrap --test usage_real -- --ignored --nocapture`

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use cortex_application::UsageState;
use cortex_bootstrap::{BootOptions, start_isolated};

/// ADR 0053: starting Cortex asks the status lines of Claude Code and
/// Antigravity for a snapshot when the one on disk is old. It starts the real
/// CLIs hidden and spends a little quota. The Core runs on a data directory of
/// its own: only the bridges and snapshots are the per-user ones of
/// `%LOCALAPPDATA%\Cortex\usage`, which every workspace shares (QA B-01).
#[test]
#[ignore = "starts the real Claude Code and Antigravity and spends quota"]
fn the_start_asks_the_status_lines_for_a_snapshot() {
    let usage = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Cortex/usage");
    let snapshots = ["claude-statusline.json", "antigravity-statusline.json"];
    let before: Vec<_> = snapshots
        .iter()
        .map(|name| fs::read(usage.join(name)).ok())
        .collect();
    let data = tempfile::tempdir().unwrap();
    let _core = cortex_bootstrap::start(BootOptions {
        data_dir: Some(data.path().join("Cortex Data")),
    })
    .unwrap();

    let deadline = std::time::Instant::now() + Duration::from_secs(180);
    let mut updated = vec![false; snapshots.len()];
    while std::time::Instant::now() < deadline && !updated.iter().all(|done| *done) {
        std::thread::sleep(Duration::from_secs(2));
        for (index, name) in snapshots.iter().enumerate() {
            let now = fs::read(usage.join(name)).ok();
            updated[index] = now.is_some() && now != before[index];
        }
    }
    println!("updated: {:?}", snapshots.iter().zip(&updated).collect::<Vec<_>>());
    assert!(updated.iter().all(|done| *done), "not updated: {updated:?}");
}

#[test]
#[ignore = "reads the real CLIs of this machine"]
fn every_installed_cli_reports_a_limit() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    let usage = data_dir.join("usage");
    fs::create_dir_all(&usage).unwrap();
    fs::write(
        data_dir.join("config.json"),
        r#"{"schema_version": 1, "mcp": {"enabled": false}}"#,
    )
    .unwrap();
    // What the real status lines left: limits and a plan name, no secret.
    let real = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap()).join("Cortex/usage");
    for snapshot in ["claude-statusline.json", "antigravity-statusline.json"] {
        fs::copy(real.join(snapshot), usage.join(snapshot)).unwrap();
    }
    let core = start_isolated(BootOptions {
        data_dir: Some(data_dir),
    })
    .unwrap();

    core.usage().refresh();
    assert!(core.usage().wait_until_idle(Duration::from_secs(180)));
    let snapshot = core.usage().snapshot();

    let mut without_limit = Vec::new();
    for runtime in &snapshot.runtimes {
        match &runtime.state {
            UsageState::Available { reading, stale, .. } => {
                println!(
                    "{} (plan {:?}, stale {stale})",
                    runtime.display_name, reading.plan
                );
                for window in &reading.windows {
                    println!(
                        "  {}: {:.1}% left, resets {}",
                        window.label(),
                        window.remaining_percent(),
                        window
                            .resets_at()
                            .map_or("not reported".to_owned(), |at| at.to_rfc3339())
                    );
                }
                if let Some(balance) = reading.balance_usd {
                    println!("  balance ${balance:.2}");
                }
                if reading.windows.is_empty() {
                    without_limit.push(runtime.display_name.clone());
                }
            }
            other => {
                println!("{}: {other:?}", runtime.display_name);
                without_limit.push(runtime.display_name.clone());
            }
        }
    }
    assert_eq!(
        snapshot.runtimes.len(),
        6,
        "Claude Code, Codex, OpenCode, Kilo, Antigravity, Cursor"
    );
    assert!(without_limit.is_empty(), "no limit from {without_limit:?}");
}
