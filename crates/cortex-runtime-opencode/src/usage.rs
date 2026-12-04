//! OpenCode's usage for the Usage Monitor (ADR 0042): the Go plan limits of
//! its experimental usage endpoint, local consumption from `opencode stats
//! --json`, and, without a Go plan, an estimate of the free models' daily
//! limit from today's requests (ADR 0051).
//!
//! `--standalone` keeps the command from starting OpenCode's background
//! service, which would outlive it.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::setup::CommandPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{
    UsageConsumption, UsageReading, UsageSource, UsageUnavailable, UsageWindow, clip, command_for,
};
use serde_json::Value;

const PERIOD_DAYS: u32 = 7;
/// OpenCode starts a private server for the command, which takes a few seconds.
const READ_TIMEOUT: Duration = Duration::from_secs(60);
const LIMITS_PATH: &str = "/api/experimental/usage/limits";
/// The daily limit OpenCode documents for a free model (LongCat 2.5 Free,
/// 100 requests a day). Each step of `opencode stats` is one model request.
const FREE_REQUESTS_PER_DAY: f64 = 100.0;
const FREE_ESTIMATE: &str = "Estimated: today's requests on this computer against the 100 a day OpenCode documents for a free model. Other models and devices count differently.";

pub struct OpenCodeUsage {
    runtime: Arc<dyn AgentRuntime>,
    commands: Arc<dyn CommandPort>,
}

impl OpenCodeUsage {
    /// `runtime` is OpenCode's adapter, which says where its executable is.
    pub fn new(runtime: Arc<dyn AgentRuntime>, commands: Arc<dyn CommandPort>) -> Self {
        Self { runtime, commands }
    }
}

impl UsageSource for OpenCodeUsage {
    fn runtime_id(&self) -> &str {
        self.runtime.runtime_id().as_str()
    }

    fn display_name(&self) -> &str {
        "OpenCode"
    }

    fn refresh_every(&self) -> Duration {
        Duration::from_secs(900)
    }

    fn fresh_for(&self) -> Duration {
        Duration::from_secs(1800)
    }

    fn read(
        &self,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let week = self.run(
            &[
                "stats",
                "--json",
                "--days",
                &PERIOD_DAYS.to_string(),
                "--standalone",
            ],
            "OpenCode stats",
            correlation_id,
        );
        let consumption = week
            .as_ref()
            .ok()
            .and_then(|stdout| parse_stats(stdout, PERIOD_DAYS));
        // A failed limits read only means there is no Go plan to show.
        let mut windows = self
            .run(
                &["--standalone", "api", "get", LIMITS_PATH],
                "OpenCode limits",
                correlation_id,
            )
            .ok()
            .and_then(|stdout| parse_limits(&stdout))
            .unwrap_or_default();
        let plan = (!windows.is_empty()).then(|| "Go".to_owned());
        let mut policy = None;
        if windows.is_empty() {
            let today = self.run(
                &["stats", "--json", "--days", "1", "--standalone"],
                "OpenCode stats",
                correlation_id,
            );
            if let Some(estimate) = today.ok().and_then(|stdout| free_day_estimate(&stdout)) {
                windows.push(estimate);
                policy = Some(FREE_ESTIMATE.to_owned());
            }
        }
        if windows.is_empty() && consumption.is_none() {
            return Err(week.err().unwrap_or_else(|| {
                UsageUnavailable::new(
                    "usage.stats_unreadable",
                    "OpenCode did not report readable usage",
                )
            }));
        }
        Ok(UsageReading {
            windows,
            amounts: Vec::new(),
            plan,
            consumption,
            balance_usd: None,
            policy,
            observed_at: now,
        })
    }
}

impl OpenCodeUsage {
    /// What a successful run of the CLI with `args` printed, or why it failed.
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
                format!("{what} did not answer in time"),
            ));
        }
        if !outcome.succeeded() {
            return Err(UsageUnavailable::new(
                "usage.stats_failed",
                outcome
                    .last_line()
                    .map(clip)
                    .unwrap_or_else(|| format!("{what} could not be read")),
            ));
        }
        Ok(outcome.stdout)
    }
}

/// Today's requests against the documented daily limit of a free model, from
/// `opencode stats --json --days 1` (today since local midnight).
fn free_day_estimate(stdout: &str) -> Option<UsageWindow> {
    let json = stdout.get(stdout.find('{')?..=stdout.rfind('}')?)?;
    let stats: Value = serde_json::from_str(json).ok()?;
    let steps = stats["steps"].as_u64()? as f64;
    UsageWindow::named(
        "Today (est.)",
        (steps / FREE_REQUESTS_PER_DAY * 100.0).min(100.0),
        Some(1_440),
        None,
    )
}

/// The Go plan windows and budgets of OpenCode's usage endpoint; none for an
/// account without them.
fn parse_limits(stdout: &str) -> Option<Vec<UsageWindow>> {
    let json = stdout.get(stdout.find('{')?..=stdout.rfind('}')?)?;
    let value: Value = serde_json::from_str(json).ok()?;
    let data = &value["data"];
    let mut windows = Vec::new();
    for (key, label, minutes) in [
        ("rolling", "5h", 300),
        ("weekly", "Weekly", 10_080),
        ("monthly", "Monthly", 43_200),
    ] {
        let meter = &data["go"][key];
        if meter["limited"].as_bool() != Some(true) {
            continue;
        }
        if let Some(window) = UsageWindow::named(
            label,
            meter["percent"].as_f64()?,
            Some(minutes),
            timestamp_from_millis(meter["resetsAt"].as_i64()?),
        ) {
            windows.push(window);
        }
    }
    for budget in data["budgets"].as_array().into_iter().flatten() {
        let limit = budget["limit"]
            .as_f64()
            .filter(|amount| amount.is_finite() && *amount > 0.0)?;
        let spent = budget["spent"]
            .as_f64()
            .filter(|amount| amount.is_finite() && *amount >= 0.0)?;
        if let Some(window) = UsageWindow::named(
            format!("Budget {}", budget["id"].as_str().unwrap_or("")),
            spent / limit * 100.0,
            Some(43_200),
            timestamp_from_millis(budget["resetsAt"].as_i64()?),
        ) {
            windows.push(window);
        }
    }
    Some(windows)
}

fn timestamp_from_millis(value: i64) -> Option<cortex_domain::time::Timestamp> {
    (value > 0).then(|| cortex_domain::time::Timestamp::from_unix_millis(value))
}

/// The tallies in the JSON of `opencode stats --json`. The JSON may follow
/// other output, so it is taken from its first `{` to its last `}`.
fn parse_stats(stdout: &str, period_days: u32) -> Option<UsageConsumption> {
    // `get`: a `}` before the first `{` is no range, and must not panic.
    let json = stdout.get(stdout.find('{')?..=stdout.rfind('}')?)?;
    let stats: Value = serde_json::from_str(json).ok()?;
    let tokens = &stats["tokens"];
    Some(UsageConsumption {
        period_days,
        input_tokens: tokens["input"].as_u64()?,
        output_tokens: tokens["output"]
            .as_u64()?
            .checked_add(tokens["reasoning"].as_u64().unwrap_or(0))?,
        cost_usd: stats["cost"]
            .as_f64()
            .filter(|cost| cost.is_finite() && *cost >= 0.0),
    })
}

#[cfg(test)]
mod tests {
    use cortex_domain::error::CortexError;
    use cortex_domain::setup::CommandOutcome;
    use cortex_domain::testing::{FakeCommands, FakeRuntime, SequentialIds};

    use super::*;

    fn now() -> Timestamp {
        Timestamp::from_unix_millis(1_794_900_000_000)
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("usage"))
    }

    /// The head of what `opencode stats --json --days 7` printed on
    /// 2026-11-17 (OpenCode 2.2.7).
    const STATS: &str = r#"{
  "range": { "from": 1794366000000, "to": 1794934346913 },
  "sessions": 6,
  "prompts": 20,
  "steps": 54,
  "tokens": { "input": 109923, "output": 5502, "reasoning": 5142, "cache": { "read": 594382, "write": 0 } },
  "cost": 0.07741835999999999,
  "tools": { "mode": "detail", "totals": { "calls": 34 } }
}"#;

    #[test]
    fn the_real_stats_are_the_tokens_and_the_cost_of_the_period() {
        let consumption = parse_stats(STATS, 7).unwrap();

        assert_eq!(consumption.period_days, 7);
        assert_eq!(consumption.input_tokens, 109_923);
        assert_eq!(
            consumption.output_tokens,
            5_502 + 5_142,
            "output and reasoning"
        );
        assert_eq!(consumption.cost_usd, Some(0.07741835999999999));
    }

    #[test]
    fn json_after_other_lines_is_still_found_and_a_missing_cost_is_not_zero() {
        let text = "warning: something\n{\"tokens\":{\"input\":1,\"output\":2}}\n";

        let consumption = parse_stats(text, 7).unwrap();

        assert_eq!(consumption.output_tokens, 2);
        assert_eq!(consumption.cost_usd, None);
    }

    #[test]
    fn output_that_is_not_the_stats_is_refused() {
        for bad in [
            "",
            "no json here",
            "{}",
            r#"{"tokens":{"input":"many"}}"#,
            "} {",
        ] {
            assert!(parse_stats(bad, 7).is_none(), "{bad}");
        }
    }

    fn source(commands: Arc<FakeCommands>, runtime: Arc<FakeRuntime>) -> OpenCodeUsage {
        OpenCodeUsage::new(runtime, commands)
    }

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

    /// What `opencode --standalone api get /api/experimental/usage/limits`
    /// printed on 2026-11-21 for an account without a Go plan (ids cut).
    const NO_GO: &str = r#"{"location":{"directory":"C:\\work"},"data":{"workspace":{"id":"org_x","name":"Personal","usageURL":"https://opencode.ai/console"},"budgets":[]}}"#;

    #[test]
    fn without_a_go_plan_a_read_estimates_today_from_its_own_server_stats() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|spec| match spec.args.iter().any(|arg| arg == "api") {
            true => printed(NO_GO, 0),
            false => printed(STATS, 0),
        });
        let source = source(commands.clone(), Arc::new(FakeRuntime::new("opencode")));

        let reading = source.read(now(), &cid()).unwrap();

        assert_eq!(reading.consumption.unwrap().input_tokens, 109_923);
        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].label(), "Today (est.)");
        assert_eq!(reading.windows[0].used_percent(), 54.0, "54 steps of 100");
        assert_eq!(reading.windows[0].resets_at(), None);
        assert_eq!(reading.plan, None);
        assert!(reading.policy.unwrap().starts_with("Estimated"));
        assert_eq!(reading.observed_at, now());
        let runs = commands.runs();
        let lines: Vec<_> = runs.iter().map(|run| run.args.join(" ")).collect();
        assert_eq!(
            lines,
            [
                "stats --json --days 7 --standalone",
                "--standalone api get /api/experimental/usage/limits",
                "stats --json --days 1 --standalone",
            ]
        );
        assert_eq!(runs[0].executable.to_string_lossy(), "opencode.exe");
        assert!(runs[0].stdin.is_empty());
    }

    #[test]
    fn a_go_plan_shows_its_windows_and_needs_no_estimate() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|spec| match spec.args.iter().any(|arg| arg == "api") {
            true => printed(
                r#"{"data":{"go":{"rolling":{"limited":true,"percent":40,"resetsAt":1794910000000},"weekly":{"limited":false}},"budgets":[]}}"#,
                0,
            ),
            false => printed(STATS, 0),
        });
        let source = source(commands.clone(), Arc::new(FakeRuntime::new("opencode")));

        let reading = source.read(now(), &cid()).unwrap();

        assert_eq!(reading.plan.as_deref(), Some("Go"));
        assert_eq!(reading.windows.len(), 1);
        assert_eq!(reading.windows[0].label(), "5h");
        assert_eq!(reading.windows[0].used_percent(), 40.0);
        assert_eq!(reading.policy, None);
        assert_eq!(commands.runs().len(), 2, "no stats of today");
    }

    #[test]
    fn the_estimate_stops_at_the_limit() {
        let window = free_day_estimate(r#"{"steps":250}"#).unwrap();
        assert_eq!(window.used_percent(), 100.0);
        assert!(free_day_estimate(r#"{"steps":"many"}"#).is_none());
    }

    #[test]
    fn a_failed_stats_command_is_unavailable_with_what_it_printed() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(1),
                    stderr: "Error: unknown flag --standalone\n".to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });
        let source = source(commands, Arc::new(FakeRuntime::new("opencode")));

        let error = source.read(now(), &cid()).unwrap_err();

        assert_eq!(error.code, "usage.stats_failed");
        assert!(error.reason.contains("unknown flag"));
    }

    #[test]
    fn a_stats_command_that_hangs_is_a_timeout() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    timed_out: true,
                    ..CommandOutcome::default()
                }),
            )
        });
        let source = source(commands, Arc::new(FakeRuntime::new("opencode")));

        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.timed_out"
        );
    }

    #[test]
    fn output_nobody_can_read_is_unavailable_not_zero() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| printed("hello", 0));
        let source = source(commands, Arc::new(FakeRuntime::new("opencode")));

        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.stats_unreadable"
        );
    }

    #[test]
    fn without_the_cli_nothing_is_run() {
        let commands = Arc::new(FakeCommands::default());
        let runtime = Arc::new(FakeRuntime::new("opencode"));
        runtime.set_unavailable(Some("OpenCode is not installed"));
        let source = source(commands.clone(), runtime);

        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.not_installed"
        );
        assert!(commands.runs().is_empty());
    }
}
