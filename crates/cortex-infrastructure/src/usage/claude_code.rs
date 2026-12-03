//! Claude Code's usage: the plan limits of the default login (the 5-hour and
//! the weekly window).
//!
//! They are asked of Anthropic with the access token Claude Code keeps, the
//! same read as the accounts' quota (ADR 0059), which never renews that
//! sign-in. Without that reader, or while it gives nothing, what counts is the
//! snapshot Claude Code's status line leaves: Claude Code hands `rate_limits`
//! to the command of its `statusLine` setting after each message of an
//! interactive session, so Cortex installs a bridge script, connects it to the
//! status line, preserving any command it replaces, and reads the file the
//! script keeps. A snapshot is true only of the moment it was written: beside
//! the live read, an old one is never shown in its place.

use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cortex_domain::accounts::AccountDriver;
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
/// How often Anthropic is asked while a page shows the usage.
const LIVE_EVERY: Duration = Duration::from_secs(120);
/// A snapshot older than this is not shown for current.
const SNAPSHOT_FRESH: Duration = Duration::from_secs(600);

pub struct ClaudeCodeUsage {
    runtime_id: String,
    filesystem: Arc<dyn FilesystemPort>,
    /// The folder of the bridge script and of the snapshot.
    dir: PathBuf,
    /// Reads the default login's quota from Anthropic; `None` where there is
    /// no login of the machine to read.
    live: Option<Arc<dyn AccountDriver>>,
    /// When `live` last answered.
    answered_at: Mutex<Option<Timestamp>>,
}

impl ClaudeCodeUsage {
    /// `runtime_id` is Claude Code's; `dir` is where the bridge and the
    /// snapshot live (the Core's data directory has its own).
    pub fn new(runtime_id: &str, filesystem: Arc<dyn FilesystemPort>, dir: PathBuf) -> Self {
        Self {
            runtime_id: runtime_id.to_owned(),
            filesystem,
            dir,
            live: None,
            answered_at: Mutex::new(None),
        }
    }

    /// Asks `live` for the default login's quota before looking at the
    /// snapshot.
    pub fn with_live(mut self, live: Arc<dyn AccountDriver>) -> Self {
        self.live = Some(live);
        self
    }

    fn snapshot(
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
    ) -> Result<super::Attachment, CortexError> {
        super::statusline_settings::configure(
            self.filesystem.as_ref(),
            settings_path,
            &self.bridge_command(),
            &self.dir.join("claude-statusline-original.json"),
            None,
            correlation_id,
        )
    }

    /// Gives Claude Code back its own status line (the uninstall, QA B-01).
    pub fn release_status_line(
        &self,
        settings_path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        super::statusline_settings::release(
            self.filesystem.as_ref(),
            settings_path,
            &self.bridge_command(),
            &self.dir.join("claude-statusline-original.json"),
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

    fn refresh_every(&self) -> Duration {
        if self.live.is_some() {
            LIVE_EVERY
        } else {
            // Reading the file is cheap.
            Duration::from_secs(10)
        }
    }

    fn fresh_for(&self) -> Duration {
        SNAPSHOT_FRESH
    }

    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let Some(live) = &self.live else {
            return self.snapshot(now, correlation_id);
        };
        let answered_at = || {
            self.answered_at
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        };
        // Never renews: the default login is Claude Code's.
        match live.quota(None, false, now, correlation_id) {
            Ok(reading) => {
                *answered_at() = Some(now);
                Ok(reading)
            }
            Err(failure) => {
                let answered = *answered_at();
                // The status line stands in only while it is recent and newer
                // than the last answer: failing keeps the better number.
                let recent = self.snapshot(now, correlation_id).ok().filter(|reading| {
                    let age = now.as_unix_millis() - reading.observed_at.as_unix_millis();
                    age <= SNAPSHOT_FRESH.as_millis() as i64
                        && answered.is_none_or(|at| reading.observed_at > at)
                });
                recent.ok_or_else(|| UsageUnavailable::new("usage.live_unread", failure.message))
            }
        }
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
    use cortex_domain::accounts::{AccountProbe, QuotaFailure, QuotaFailureKind};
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

    /// A login whose quota answers what it was last told to.
    #[derive(Default)]
    struct Login(Mutex<Option<Result<UsageReading, QuotaFailure>>>);

    impl Login {
        fn answers(&self, answer: Result<UsageReading, QuotaFailure>) {
            *self.0.lock().unwrap() = Some(answer);
        }
    }

    impl AccountDriver for Login {
        fn runtime_id(&self) -> &str {
            "claude-code"
        }
        fn prepare_home(&self, _: &Path, _: &CorrelationId) -> Result<(), CortexError> {
            unreachable!("reading the usage prepares no home")
        }
        fn launch_environment(&self, _: &Path) -> Vec<(String, String)> {
            unreachable!("reading the usage starts no session")
        }
        fn probe(&self, _: Option<&Path>, _: Timestamp, _: &CorrelationId) -> AccountProbe {
            unreachable!("reading the usage needs no probe")
        }
        fn quota(
            &self,
            home: Option<&Path>,
            may_refresh: bool,
            _: Timestamp,
            _: &CorrelationId,
        ) -> Result<UsageReading, QuotaFailure> {
            assert!(
                home.is_none() && !may_refresh,
                "the default login is never renewed"
            );
            self.0.lock().unwrap().clone().expect("an answer")
        }
        fn login(&self, _: &Path, _: &CorrelationId) -> Result<(), CortexError> {
            unreachable!("reading the usage signs nobody in")
        }
        fn remove_home(&self, _: &Path, _: &CorrelationId) -> Result<(), CortexError> {
            unreachable!("reading the usage removes nothing")
        }
    }

    fn live(snapshot_at: Option<i64>) -> (ClaudeCodeUsage, Arc<Login>, Arc<FakeFilesystem>) {
        let filesystem = Arc::new(FakeFilesystem::default());
        if let Some(at) = snapshot_at {
            put_snapshot(&filesystem, at);
        }
        let login = Arc::new(Login::default());
        (
            source(filesystem.clone()).with_live(login.clone()),
            login,
            filesystem,
        )
    }

    fn put_snapshot(filesystem: &FakeFilesystem, at: i64) {
        filesystem.put(
            PathBuf::from("C:/cortex/usage").join(SNAPSHOT_FILE),
            SNAPSHOT.replace("1794935126", &at.to_string()).as_bytes(),
        );
    }

    fn answer() -> UsageReading {
        let mut reading = parse(SNAPSHOT).unwrap();
        reading.windows.truncate(1);
        reading.observed_at = now();
        reading
    }

    fn refused() -> QuotaFailure {
        QuotaFailure::new(QuotaFailureKind::Expired, "The access token ran out")
    }

    #[test]
    fn the_live_quota_is_the_reading_whatever_the_snapshot_says() {
        let (source, login, _) = live(Some(NOW_S - 86_400));
        login.answers(Ok(answer()));

        assert_eq!(source.read(now(), &cid()).unwrap(), answer());
    }

    #[test]
    fn a_day_old_snapshot_never_stands_in_for_a_failed_live_read() {
        let (source, login, _) = live(Some(NOW_S - 86_400));
        login.answers(Err(refused()));

        let error = source.read(now(), &cid()).unwrap_err();

        assert_eq!(error.code, "usage.live_unread");
        assert_eq!(error.reason, "The access token ran out");
    }

    #[test]
    fn a_recent_snapshot_stands_in_only_when_newer_than_the_last_answer() {
        let (source, login, filesystem) = live(Some(NOW_S - 74));
        login.answers(Err(refused()));
        assert_eq!(source.read(now(), &cid()).unwrap().windows.len(), 2);

        login.answers(Ok(answer()));
        source.read(now(), &cid()).unwrap();
        login.answers(Err(refused()));
        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.live_unread"
        );

        put_snapshot(&filesystem, NOW_S + 30);
        let later = Timestamp::from_unix_millis((NOW_S + 40) * 1000);
        assert_eq!(source.read(later, &cid()).unwrap().windows.len(), 2);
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
