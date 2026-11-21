//! Kilo's usage for the Usage Monitor (ADR 0042, ADR 0051): the gateway
//! balance of its authenticated `kilo profile --json`, and an estimate of the
//! free models' limit (200 requests an hour per IP, as Kilo documents it)
//! from the requests of the last hour in Kilo's local history (`kilo db`).
//! Both are read-only: a query of the local database spends no quota.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::setup::CommandPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{
    UsageReading, UsageSource, UsageUnavailable, UsageWindow, clip, command_for,
};
use serde_json::Value;

const READ_TIMEOUT: Duration = Duration::from_secs(20);
/// Kilo documents 200 requests an hour per IP address for its free models.
const FREE_REQUESTS_PER_HOUR: f64 = 200.0;
const HOUR_MS: i64 = 3_600_000;
const FREE_ESTIMATE: &str = "Estimated: this computer's requests to Kilo's free models in the last hour, against the 200 an hour per IP Kilo documents. Other devices on the same network count too.";

pub struct KiloUsage {
    runtime: Arc<dyn AgentRuntime>,
    commands: Arc<dyn CommandPort>,
}

impl KiloUsage {
    /// `runtime` is Kilo's adapter, which says where its executable is.
    pub fn new(runtime: Arc<dyn AgentRuntime>, commands: Arc<dyn CommandPort>) -> Self {
        Self { runtime, commands }
    }

    /// What a successful run of `kilo` with `args` printed, or why it failed.
    fn run(
        &self,
        args: &[&str],
        what: &str,
        correlation_id: &CorrelationId,
    ) -> Result<String, UsageUnavailable> {
        let spec = command_for(&self.runtime, args, READ_TIMEOUT, correlation_id)?;
        let outcome = self
            .commands
            .run(&spec, &mut |_| {}, &AtomicBool::new(false), correlation_id)
            .map_err(|error| UsageUnavailable::new("usage.launch_failed", clip(error.message())))?;
        if outcome.timed_out {
            return Err(UsageUnavailable::new(
                "usage.timed_out",
                format!("Kilo did not answer its {what} request in time"),
            ));
        }
        if !outcome.succeeded() {
            return Err(UsageUnavailable::new(
                "usage.read_failed",
                outcome
                    .last_line()
                    .map(clip)
                    .unwrap_or_else(|| format!("Kilo's {what} could not be read")),
            ));
        }
        Ok(outcome.stdout)
    }
}

impl UsageSource for KiloUsage {
    fn runtime_id(&self) -> &str {
        self.runtime.runtime_id().as_str()
    }

    fn display_name(&self) -> &str {
        "Kilo"
    }

    fn refresh_every(&self) -> Duration {
        Duration::from_secs(300)
    }

    fn fresh_for(&self) -> Duration {
        Duration::from_secs(900)
    }

    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let balance = self
            .run(&["profile", "--json"], "profile", correlation_id)
            .and_then(|stdout| {
                parse_balance(&stdout).ok_or_else(|| {
                    UsageUnavailable::new(
                        "usage.profile_unreadable",
                        "Kilo did not report a numeric gateway balance",
                    )
                })
            });
        let query = free_requests_since(now.as_unix_millis() - HOUR_MS);
        let estimate = self
            .run(
                &["db", &query, "--format", "json"],
                "local history",
                correlation_id,
            )
            .ok()
            .and_then(|stdout| free_hour_estimate(&stdout));
        let balance_usd = match (balance, &estimate) {
            (Ok(balance), _) => Some(balance),
            (Err(problem), None) => return Err(problem),
            (Err(_), Some(_)) => None,
        };
        Ok(UsageReading {
            policy: estimate.is_some().then(|| FREE_ESTIMATE.to_owned()),
            windows: estimate.into_iter().collect(),
            amounts: Vec::new(),
            plan: None,
            consumption: None,
            balance_usd,
            observed_at: now,
        })
    }
}

fn parse_balance(stdout: &str) -> Option<f64> {
    let json = stdout.get(stdout.find('{')?..=stdout.rfind('}')?)?;
    let value: Value = serde_json::from_str(json).ok()?;
    value["balance"]
        .as_f64()
        .filter(|balance| balance.is_finite() && *balance >= 0.0)
}

/// The model requests to the Kilo gateway's free models since `since_ms`,
/// in Kilo's local history (verified against Kilo 7.8.32): each starts a
/// step of an assistant message. No `%` in it: a `.cmd` shim would expand it.
fn free_requests_since(since_ms: i64) -> String {
    format!(
        "SELECT COUNT(*) AS requests FROM part p JOIN message m ON m.id = p.message_id \
         WHERE p.time_created >= {since_ms} \
         AND json_extract(p.data, '$.type') = 'step-start' \
         AND json_extract(m.data, '$.providerID') = 'kilo' \
         AND instr(json_extract(m.data, '$.modelID'), 'free') > 0"
    )
}

/// The hour's free requests against the documented limit, from the rows
/// `kilo db --format json` prints.
fn free_hour_estimate(stdout: &str) -> Option<UsageWindow> {
    let json = stdout.get(stdout.find('[')?..=stdout.rfind(']')?)?;
    let rows: Value = serde_json::from_str(json).ok()?;
    let requests = rows[0]["requests"].as_u64()? as f64;
    UsageWindow::named(
        "1h (est.)",
        (requests / FREE_REQUESTS_PER_HOUR * 100.0).min(100.0),
        Some(60),
        None,
    )
}

#[cfg(test)]
mod tests {
    use cortex_domain::error::CortexError;
    use cortex_domain::setup::CommandOutcome;
    use cortex_domain::testing::{FakeCommands, FakeRuntime, SequentialIds};

    use super::*;

    const NOW_MS: i64 = 1_795_286_777_028;

    fn printed(stdout: &str, exit: i32) -> (Vec<String>, Result<CommandOutcome, CortexError>) {
        (
            Vec::new(),
            Ok(CommandOutcome {
                exit_code: Some(exit),
                stdout: stdout.to_owned(),
                ..CommandOutcome::default()
            }),
        )
    }

    fn read(commands: Arc<FakeCommands>) -> Result<UsageReading, UsageUnavailable> {
        KiloUsage::new(Arc::new(FakeRuntime::new("kilo")), commands).read(
            Timestamp::from_unix_millis(NOW_MS),
            &CorrelationId::generate(&SequentialIds::new("kilo")),
        )
    }

    #[test]
    fn parses_numeric_gateway_balance() {
        assert_eq!(
            parse_balance(r#"{"name":"Ada","balance":12.5}"#),
            Some(12.5)
        );
        assert_eq!(parse_balance(r#"{"balance":0}"#), Some(0.0));
        assert_eq!(parse_balance(r#"{"balance":-1}"#), None);
        assert_eq!(parse_balance("invalid json"), None);
    }

    #[test]
    fn a_read_has_the_balance_and_the_estimate_of_the_last_hour() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|spec| match spec.args[0].as_str() {
            "profile" => printed(r#"{"balance":12.5}"#, 0),
            // The shape `kilo db --format json` prints.
            _ => printed("[\n  {\n    \"requests\": 40\n  }\n]\n", 0),
        });

        let reading = read(commands.clone()).unwrap();

        assert_eq!(reading.balance_usd, Some(12.5));
        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].label(), "1h (est.)");
        assert_eq!(reading.windows[0].used_percent(), 20.0, "40 of 200");
        assert_eq!(reading.windows[0].duration_minutes(), Some(60));
        assert!(reading.policy.unwrap().starts_with("Estimated"));
        let runs = commands.runs();
        assert_eq!(runs[0].args, ["profile", "--json"]);
        let db = &runs[1].args;
        assert_eq!(
            (db[0].as_str(), &db[2..]),
            ("db", &["--format".to_owned(), "json".to_owned()][..])
        );
        let since = NOW_MS - HOUR_MS;
        for part in [
            format!(">= {since}"),
            "'kilo'".to_owned(),
            "'free'".to_owned(),
        ] {
            assert!(db[1].contains(&part), "{part}");
        }
        assert!(!db[1].contains('%'));
    }

    #[test]
    fn without_a_sign_in_the_estimate_still_shows() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|spec| match spec.args[0].as_str() {
            "profile" => (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(1),
                    stderr: "Error: not logged in\n".to_owned(),
                    ..CommandOutcome::default()
                }),
            ),
            _ => printed(r#"[{"requests":0}]"#, 0),
        });

        let reading = read(commands).unwrap();

        assert_eq!(reading.balance_usd, None);
        assert_eq!(reading.windows[0].used_percent(), 0.0);
    }

    #[test]
    fn nothing_readable_is_unavailable_with_what_kilo_said() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(1),
                    stderr: "Error: not logged in\n".to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });

        let problem = read(commands).unwrap_err();

        assert_eq!(problem.code, "usage.read_failed");
        assert!(problem.reason.contains("not logged in"));
    }

    #[test]
    fn the_estimate_stops_at_the_limit() {
        assert_eq!(
            free_hour_estimate(r#"[{"requests":450}]"#)
                .unwrap()
                .used_percent(),
            100.0
        );
        assert!(free_hour_estimate("[]").is_none());
    }
}
