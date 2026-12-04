//! Antigravity CLI quota, from its documented `statusLine` JSON payload.
//!
//! Antigravity sends its current quota buckets to a user-configured status
//! line command. This bridge keeps only those buckets and their observation
//! time; it never calls the network. Cortex configures the documented status
//! line callback and preserves the user's previous command.

use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{
    UsageAmount, UsageReading, UsageSource, UsageUnavailable, UsageWindow,
    timestamp_from_epoch_seconds,
};
use serde_json::Value;

const BRIDGE_SCRIPT: &str = include_str!("antigravity_statusline_bridge.ps1");
const BRIDGE_FILE: &str = "antigravity_statusline_bridge.ps1";
const SNAPSHOT_FILE: &str = "antigravity-statusline.json";
const MAX_CLOCK_SKEW_MS: i64 = 60_000;

pub struct AntigravityUsage {
    runtime_id: String,
    filesystem: Arc<dyn FilesystemPort>,
    dir: PathBuf,
}

impl AntigravityUsage {
    pub fn new(runtime_id: &str, filesystem: Arc<dyn FilesystemPort>, dir: PathBuf) -> Self {
        Self {
            runtime_id: runtime_id.to_owned(),
            filesystem,
            dir,
        }
    }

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
            &self.dir.join("antigravity-statusline-original.json"),
            Some(true),
            correlation_id,
        )
    }

    /// Gives Antigravity back its own status line (the uninstall, QA B-01).
    pub fn release_status_line(
        &self,
        settings_path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        super::statusline_settings::release(
            self.filesystem.as_ref(),
            settings_path,
            &self.bridge_command(),
            &self.dir.join("antigravity-statusline-original.json"),
            correlation_id,
        )
    }
}

impl UsageSource for AntigravityUsage {
    fn runtime_id(&self) -> &str {
        &self.runtime_id
    }
    fn display_name(&self) -> &str {
        "Antigravity"
    }
    fn refresh_every(&self) -> Duration {
        Duration::from_secs(10)
    }
    fn fresh_for(&self) -> Duration {
        Duration::from_secs(600)
    }

    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let bytes = self.filesystem.read_file(&self.dir.join(SNAPSHOT_FILE), correlation_id)
            .map_err(|_| UsageUnavailable::new("usage.snapshot_unreadable", "Antigravity's quota snapshot could not be read"))?
            .ok_or_else(|| UsageUnavailable::new("usage.bridge_missing", "Antigravity has not sent quota data to Cortex yet")
                .with_hint("Cortex configured the status line automatically. The first quota appears after Antigravity sends a status update."))?;
        parse_snapshot(&bytes, now)
    }
}

fn parse_snapshot(bytes: &[u8], now: Timestamp) -> Result<UsageReading, UsageUnavailable> {
    let unreadable = || {
        UsageUnavailable::new(
            "usage.snapshot_unreadable",
            "Antigravity's quota snapshot is not in the form its status line sends",
        )
    };
    let snapshot: Value = serde_json::from_slice(bytes).map_err(|_| unreadable())?;
    let observed_at = snapshot["observed_at"]
        .as_i64()
        .and_then(timestamp_from_epoch_seconds)
        .filter(|at| at.as_unix_millis() <= now.as_unix_millis() + MAX_CLOCK_SKEW_MS)
        .ok_or_else(unreadable)?;
    let windows: Vec<_> = snapshot["windows"]
        .as_array()
        .ok_or_else(unreadable)?
        .iter()
        .filter_map(|window| {
            let used = window["used_percentage"].as_f64()?;
            let duration = window["duration_minutes"]
                .as_u64()
                .and_then(|minutes| u32::try_from(minutes).ok());
            let resets_at = window["resets_at"]
                .as_i64()
                .and_then(timestamp_from_epoch_seconds);
            // Antigravity has several buckets of one length (`3p-weekly`,
            // `gemini-weekly`): each keeps the name it was reported under.
            match window["label"].as_str() {
                Some(label) => UsageWindow::named(label, used, duration, resets_at),
                None => UsageWindow::new(used, duration, resets_at),
            }
        })
        .collect();
    let amounts: Vec<_> = snapshot["amounts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|amount| {
            UsageAmount::new(
                amount["label"].as_str()?,
                amount["remaining"]
                    .as_f64()
                    .or_else(|| amount["remaining"].as_str()?.parse().ok())?,
                amount["resets_at"]
                    .as_i64()
                    .and_then(timestamp_from_epoch_seconds),
            )
        })
        .collect();
    if windows.is_empty() && amounts.is_empty() {
        return Err(UsageUnavailable::new(
            "usage.no_limits",
            "Antigravity's status line reported no remaining quota that Cortex can display",
        ));
    }
    let reading = UsageReading {
        windows,
        amounts,
        plan: snapshot["plan_tier"].as_str().map(str::to_owned),
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: observed_at.min(now),
    };
    reading.current_at(now).ok_or_else(|| {
        UsageUnavailable::new(
            "usage.windows_over",
            "Antigravity's last quota snapshot is from before its limits reset",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_794_935_200;

    fn now() -> Timestamp {
        Timestamp::from_unix_millis(NOW * 1000)
    }

    #[test]
    fn keeps_each_bucket_under_its_own_name() {
        // The shape the bridge writes from Antigravity 1.x: untouched buckets
        // come without a reset time (null, or the epoch).
        let snapshot = format!(
            r#"{{"observed_at":{NOW},"plan_tier":"Antigravity Starter Quota","windows":[{{"label":"3p-5h","used_percentage":32.5,"duration_minutes":300,"resets_at":null}},{{"label":"3p-weekly","used_percentage":0,"duration_minutes":10080,"resets_at":0}},{{"label":"gemini-weekly","used_percentage":100,"duration_minutes":10080,"resets_at":1795500000}}],"amounts":[{{"label":"model-x","remaining":12.5,"resets_at":1794950400}}]}}"#
        );

        let reading = parse_snapshot(snapshot.as_bytes(), now()).unwrap();

        assert_eq!(reading.plan.as_deref(), Some("Antigravity Starter Quota"));
        let labels: Vec<_> = reading.windows.iter().map(UsageWindow::label).collect();
        assert_eq!(labels, ["3p-5h", "3p-weekly", "gemini-weekly"]);
        assert_eq!(reading.windows[0].remaining_percent(), 67.5);
        assert_eq!(reading.windows[0].duration_minutes(), Some(300));
        assert_eq!(
            reading.windows[1].resets_at(),
            None,
            "the epoch is no reset time"
        );
        assert_eq!(reading.windows[2].remaining_percent(), 0.0);
        assert_eq!(reading.amounts[0].label(), "model-x");
        assert_eq!(reading.amounts[0].remaining(), 12.5);
    }

    #[test]
    fn rejects_missing_or_invented_limits() {
        let empty = format!(r#"{{"observed_at":{NOW},"windows":[],"amounts":[]}}"#);
        assert_eq!(
            parse_snapshot(empty.as_bytes(), now()).unwrap_err().code,
            "usage.no_limits"
        );

        let invalid = format!(
            r#"{{"observed_at":{NOW},"windows":[{{"label":"5h","used_percentage":101}}],"amounts":[]}}"#
        );
        assert_eq!(
            parse_snapshot(invalid.as_bytes(), now()).unwrap_err().code,
            "usage.no_limits"
        );
    }

    #[test]
    fn the_bridge_keeps_only_the_quota_and_reaches_nothing_else() {
        // Antigravity's status line input also holds the account e-mail and
        // the transcript path: the script must keep the quota and nothing more.
        assert!(BRIDGE_SCRIPT.contains(".quota"));
        assert!(BRIDGE_SCRIPT.contains(SNAPSHOT_FILE));
        for forbidden in [
            "email",
            "transcript_path",
            "Invoke-",
            "http",
            "Start-Process",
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
        let filesystem = std::sync::Arc::new(cortex_domain::testing::FakeFilesystem::default());
        let usage = AntigravityUsage::new(
            "antigravity",
            filesystem,
            PathBuf::from(r"C:\Users\artur\AppData\Local\Cortex\usage"),
        );
        let cmd = usage.bridge_command();
        assert_eq!(
            cmd,
            "powershell -NoProfile -ExecutionPolicy Bypass -File C:/Users/artur/AppData/Local/Cortex/usage/antigravity_statusline_bridge.ps1"
        );
    }

    #[test]
    fn bridge_command_with_spaces_uses_command_flag() {
        let filesystem = std::sync::Arc::new(cortex_domain::testing::FakeFilesystem::default());
        let usage = AntigravityUsage::new(
            "antigravity",
            filesystem,
            PathBuf::from(r"C:\Users\John Doe\usage"),
        );
        let cmd = usage.bridge_command();
        assert_eq!(
            cmd,
            "powershell -NoProfile -ExecutionPolicy Bypass -Command \"& 'C:/Users/John Doe/usage/antigravity_statusline_bridge.ps1'\""
        );
    }
}
