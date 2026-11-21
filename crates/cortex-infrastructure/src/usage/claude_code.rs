//! Claude Code's usage, from the snapshot its status line leaves.
//!
//! Claude Code hands its plan limits (`rate_limits`: the 5-hour and the weekly
//! window) to the command of its `statusLine` setting, after each message of an
//! interactive session, and offers them nowhere else: a read through the
//! stream of a model request would spend the quota it measures, and the OAuth
//! usage endpoint is not Cortex's to call with Claude Code's token. So Cortex
//! installs a bridge script and connects it to the status line, then reads the
//! file the script keeps.
//!
//! The snapshot is true of the moment it was written: it is shown with that
//! time, marked stale when it is old, and a window of it that started over is
//! dropped. Without a snapshot the usage is unavailable and the reason
//! carries the command that connects the bridge. Cortex installs the bridge in
//! Claude Code's status-line setting and preserves any command it replaces.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{
    UsageReading, UsageSource, UsageUnavailable, UsageWindow, timestamp_from_epoch_seconds,
};
use serde_json::Value;

/// The script Claude Code runs as its status line.
const BRIDGE_SCRIPT: &str = include_str!("claude_statusline_bridge.ps1");
const BRIDGE_FILE: &str = "claude_statusline_bridge.ps1";
/// Where the script keeps what it was given; the script names the same file.
const SNAPSHOT_FILE: &str = "claude-statusline.json";
const SESSION_MINUTES: u32 = 300;
const WEEK_MINUTES: u32 = 10_080;
/// A snapshot dated further ahead than this is not from this machine's clock.
const MAX_CLOCK_SKEW_MS: i64 = 60_000;

pub struct ClaudeCodeUsage {
    runtime_id: String,
    filesystem: Arc<dyn FilesystemPort>,
    /// The folder of the bridge script and of the snapshot.
    dir: PathBuf,
}

impl ClaudeCodeUsage {
    /// `runtime_id` is Claude Code's; `dir` is where the bridge and the
    /// snapshot live (the Core's data directory has its own).
    pub fn new(runtime_id: &str, filesystem: Arc<dyn FilesystemPort>, dir: PathBuf) -> Self {
        Self {
            runtime_id: runtime_id.to_owned(),
            filesystem,
            dir,
        }
    }

    /// Writes the bridge script, unless the file already holds it, so the
    /// command the reason shows exists.
    pub fn install_bridge(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let script = self.dir.join(BRIDGE_FILE);
        if self
            .filesystem
            .read_file(&script, correlation_id)?
            .as_deref()
            == Some(BRIDGE_SCRIPT.as_bytes())
        {
            return Ok(());
        }
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.filesystem
            .write_file_atomic(&script, BRIDGE_SCRIPT.as_bytes(), correlation_id)
    }

    /// What to set as the `statusLine` command of Claude Code.
    fn bridge_command(&self) -> String {
        let script = self.dir.join(BRIDGE_FILE);
        let path = script.to_string_lossy().replace('\\', "/");
        if path.contains(' ') {
            format!(
                "powershell -NoProfile -ExecutionPolicy Bypass -Command \"& '{}'\"",
                path
            )
        } else {
            format!(
                "powershell -NoProfile -ExecutionPolicy Bypass -File {}",
                path
            )
        }
    }

    pub fn configure_status_line(
        &self,
        settings_path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        super::statusline_settings::configure(
            self.filesystem.as_ref(),
            settings_path,
            &self.bridge_command(),
            &self.dir.join("claude-statusline-original.json"),
            None,
            correlation_id,
        )
    }

    fn not_connected(&self) -> UsageUnavailable {
        UsageUnavailable::new(
            "usage.bridge_missing",
            "Claude Code gives its plan limits only to its status line, and Cortex has not received any yet",
        )
        .with_hint("Cortex configures the status line automatically. Limits appear after Claude Code sends its next status update.")
    }
}

impl UsageSource for ClaudeCodeUsage {
    fn runtime_id(&self) -> &str {
        &self.runtime_id
    }

    fn display_name(&self) -> &str {
        "Claude Code"
    }

    /// Reading the file is cheap.
    fn refresh_every(&self) -> Duration {
        Duration::from_secs(10)
    }

    /// The snapshot moves only while an interactive session runs.
    fn fresh_for(&self) -> Duration {
        Duration::from_secs(600)
    }

    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let bytes = self
            .filesystem
            .read_file(&self.dir.join(SNAPSHOT_FILE), correlation_id)
            .map_err(|_| {
                UsageUnavailable::new(
                    "usage.snapshot_unreadable",
                    "The snapshot of Claude Code's limits could not be read",
                )
            })?
            .ok_or_else(|| self.not_connected())?;
        parse_snapshot(&bytes, now).map_err(|problem| match problem.code {
            "usage.no_limits" | "usage.windows_over" => problem
                .with_hint("Claude Code writes them again after its next message in an interactive session.")
                .with_command(self.bridge_command()),
            _ => problem,
        })
    }
}

/// The reading in a snapshot the bridge wrote at some moment before `now`.
fn parse_snapshot(bytes: &[u8], now: Timestamp) -> Result<UsageReading, UsageUnavailable> {
    let unreadable = || {
        UsageUnavailable::new(
            "usage.snapshot_unreadable",
            "The snapshot of Claude Code's limits is not in the form the bridge writes",
        )
    };
    let snapshot: Value = serde_json::from_slice(bytes).map_err(|_| unreadable())?;
    let observed_at = snapshot["observed_at"]
        .as_i64()
        .and_then(timestamp_from_epoch_seconds)
        .filter(|at| at.as_unix_millis() <= now.as_unix_millis() + MAX_CLOCK_SKEW_MS)
        .ok_or_else(unreadable)?;
    let limits = &snapshot["rate_limits"];
    let windows: Vec<UsageWindow> = [("five_hour", SESSION_MINUTES), ("seven_day", WEEK_MINUTES)]
        .into_iter()
        .filter_map(|(name, minutes)| window(&limits[name], minutes))
        .collect();
    if windows.is_empty() {
        return Err(UsageUnavailable::new(
            "usage.no_limits",
            "Claude Code reported no plan limits (they exist for Claude.ai subscriptions)",
        ));
    }
    let reading = UsageReading {
        windows,
        amounts: Vec::new(),
        plan: None,
        consumption: None,
        balance_usd: None,
        policy: None,
        // A snapshot a few seconds ahead of this clock is the same moment.
        observed_at: observed_at.min(now),
    };
    reading.current_at(now).ok_or_else(|| {
        UsageUnavailable::new(
            "usage.windows_over",
            "The last limits Claude Code reported are from before they started over",
        )
    })
}

fn window(value: &Value, minutes: u32) -> Option<UsageWindow> {
    UsageWindow::new(
        value["used_percentage"].as_f64()?,
        Some(minutes),
        value["resets_at"]
            .as_i64()
            .and_then(timestamp_from_epoch_seconds),
    )
}

#[cfg(test)]
mod tests {
    use cortex_domain::testing::{FakeFilesystem, SequentialIds};

    use super::*;

    const NOW_S: i64 = 1_794_935_200;

    fn now() -> Timestamp {
        Timestamp::from_unix_millis(NOW_S * 1000)
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("usage"))
    }

    /// What the bridge script wrote for the status line JSON of the docs, at
    /// 1794935126 (run for real on 2026-11-17).
    const SNAPSHOT: &str = r#"{"observed_at":1794935126,"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1794950400},"seven_day":{"used_percentage":41.2,"resets_at":1795500000}}}"#;

    fn parse(text: &str) -> Result<UsageReading, UsageUnavailable> {
        parse_snapshot(text.as_bytes(), now())
    }

    #[test]
    fn the_snapshot_of_the_bridge_is_a_five_hour_and_a_weekly_window() {
        let reading = parse(SNAPSHOT).unwrap();

        let windows: Vec<_> = reading
            .windows
            .iter()
            .map(|w| (w.label(), w.used_percent(), w.remaining_percent()))
            .collect();
        assert_eq!(
            windows,
            [
                ("5h".to_owned(), 23.5, 76.5),
                ("Weekly".to_owned(), 41.2, 58.8)
            ]
        );
        assert_eq!(
            reading.windows[0].resets_at(),
            Some(Timestamp::from_unix_millis(1_794_950_400_000))
        );
        assert_eq!(
            reading.observed_at,
            Timestamp::from_unix_millis(1_794_935_126_000),
            "true of the moment the bridge wrote it, not of this read"
        );
    }

    #[test]
    fn a_window_that_started_over_since_is_dropped_and_the_other_stays() {
        let later = Timestamp::from_unix_millis(1_794_951_000_000);

        let reading = parse_snapshot(SNAPSHOT.as_bytes(), later).unwrap();

        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].label(), "Weekly");
    }

    #[test]
    fn when_both_windows_started_over_nothing_is_left() {
        let later = Timestamp::from_unix_millis(1_795_600_000_000);

        let error = parse_snapshot(SNAPSHOT.as_bytes(), later).unwrap_err();

        assert_eq!(error.code, "usage.windows_over");
    }

    #[test]
    fn a_window_missing_or_out_of_range_is_not_reported() {
        let one = r#"{"observed_at":1794935126,"rate_limits":{"five_hour":{"used_percentage":180,"resets_at":1794950400},"seven_day":{"used_percentage":5,"resets_at":1795500000}}}"#;
        assert_eq!(parse(one).unwrap().windows.len(), 1);

        let none = r#"{"observed_at":1794935126,"rate_limits":{}}"#;
        assert_eq!(parse(none).unwrap_err().code, "usage.no_limits");
    }

    #[test]
    fn a_snapshot_that_is_not_the_bridges_form_is_unreadable() {
        for bad in [
            "",
            "not json",
            r#"{"rate_limits":{"five_hour":{"used_percentage":1}}}"#,
            r#"{"observed_at":"soon","rate_limits":{}}"#,
            // dated an hour ahead of this clock
            r#"{"observed_at":1794938800,"rate_limits":{"five_hour":{"used_percentage":1}}}"#,
        ] {
            assert_eq!(
                parse(bad).unwrap_err().code,
                "usage.snapshot_unreadable",
                "{bad}"
            );
        }
    }

    #[test]
    fn a_snapshot_a_few_seconds_ahead_counts_as_now() {
        let text = r#"{"observed_at":1794935230,"rate_limits":{"five_hour":{"used_percentage":1,"resets_at":1794950400}}}"#;

        assert_eq!(parse(text).unwrap().observed_at, now());
    }

    fn source(filesystem: Arc<FakeFilesystem>) -> ClaudeCodeUsage {
        ClaudeCodeUsage::new("claude-code", filesystem, PathBuf::from("C:/cortex/usage"))
    }

    #[test]
    fn without_a_snapshot_the_reason_says_the_bridge_is_configured_automatically() {
        let source = source(Arc::new(FakeFilesystem::default()));

        let error = source.read(now(), &cid()).unwrap_err();

        assert_eq!(error.code, "usage.bridge_missing");
        assert!(error.command.is_none());
        assert!(error.hint.unwrap().contains("automatically"));
    }

    #[test]
    fn a_snapshot_on_disk_is_read_through_the_filesystem_port() {
        let filesystem = Arc::new(FakeFilesystem::default());
        filesystem.put(
            PathBuf::from("C:/cortex/usage").join(SNAPSHOT_FILE),
            SNAPSHOT.as_bytes(),
        );

        let reading = source(filesystem).read(now(), &cid()).unwrap();

        assert_eq!(reading.windows.len(), 2);
    }

    #[test]
    fn the_bridge_is_installed_once_and_repaired_when_it_changed() {
        let filesystem = Arc::new(FakeFilesystem::default());
        let source = source(filesystem.clone());
        let script = PathBuf::from("C:/cortex/usage").join(BRIDGE_FILE);

        source.install_bridge(&cid()).unwrap();
        assert_eq!(filesystem.file(&script).unwrap(), BRIDGE_SCRIPT.as_bytes());

        filesystem.put(script.clone(), b"changed by hand");
        source.install_bridge(&cid()).unwrap();
        assert_eq!(filesystem.file(&script).unwrap(), BRIDGE_SCRIPT.as_bytes());
    }

    #[test]
    fn the_bridge_keeps_only_the_limits_and_reaches_nothing_else() {
        // The script is what Claude Code runs with its whole status line input
        // (paths, model, cost): it must keep rate_limits and nothing more.
        assert!(BRIDGE_SCRIPT.contains(".rate_limits"));
        assert!(BRIDGE_SCRIPT.contains(SNAPSHOT_FILE));
        for forbidden in [
            "Invoke-",
            "http",
            "Start-Process",
            "transcript_path",
            "credentials",
        ] {
            assert!(!BRIDGE_SCRIPT.contains(forbidden), "{forbidden}");
        }
        assert!(
            BRIDGE_SCRIPT.is_ascii(),
            "PowerShell 5.1 reads a file without a BOM as ANSI"
        );
    }

    #[test]
    fn bridge_command_formats_with_forward_slashes_and_no_outer_quotes() {
        let filesystem = Arc::new(FakeFilesystem::default());
        let usage = ClaudeCodeUsage::new(
            "claude-code",
            filesystem,
            PathBuf::from(r"C:\Users\artur\AppData\Local\Cortex\usage"),
        );
        let cmd = usage.bridge_command();
        assert_eq!(
            cmd,
            "powershell -NoProfile -ExecutionPolicy Bypass -File C:/Users/artur/AppData/Local/Cortex/usage/claude_statusline_bridge.ps1"
        );
    }

    #[test]
    fn bridge_command_with_spaces_uses_command_flag() {
        let filesystem = Arc::new(FakeFilesystem::default());
        let usage = ClaudeCodeUsage::new(
            "claude-code",
            filesystem,
            PathBuf::from(r"C:\Users\John Doe\usage"),
        );
        let cmd = usage.bridge_command();
        assert_eq!(
            cmd,
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"& 'C:/Users/John Doe/usage/claude_statusline_bridge.ps1'\""
        );
    }
}
