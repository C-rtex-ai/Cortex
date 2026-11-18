//! OpenCode's usage, from `opencode stats --json`.
//!
//! OpenCode has no plan limits and no reset times to read: its models belong to
//! the providers the user signed in to, and OpenCode does not ask them how
//! much is left. What it does have is its own count of what was used, so that
//! is what Cortex shows: the tokens and the cost of the last days, as OpenCode
//! tallies them from its local sessions. The limits stay unavailable.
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
use cortex_domain::usage::{UsageConsumption, UsageReading, UsageSource, UsageUnavailable};
use serde_json::Value;

use super::{clip, command_for};

const PERIOD_DAYS: u32 = 7;
/// OpenCode starts a private server for the command, which takes a few seconds.
const READ_TIMEOUT: Duration = Duration::from_secs(60);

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
        let days = PERIOD_DAYS.to_string();
        let spec = command_for(
            &self.runtime,
            &["stats", "--json", "--days", &days, "--standalone"],
            READ_TIMEOUT,
            correlation_id,
        )?;
        let outcome = self
            .commands
            .run(&spec, &mut |_| {}, &AtomicBool::new(false), correlation_id)
            .map_err(|error| UsageUnavailable::new("usage.launch_failed", clip(error.message())))?;
        if outcome.timed_out {
            return Err(UsageUnavailable::new(
                "usage.timed_out",
                "OpenCode did not answer in time",
            ));
        }
        if !outcome.succeeded() {
            return Err(UsageUnavailable::new(
                "usage.stats_failed",
                match outcome.last_line() {
                    Some(line) => format!("`opencode stats` failed: {}", clip(line)),
                    None => "`opencode stats` failed".to_owned(),
                },
            ));
        }
        let consumption = parse_stats(&outcome.stdout, PERIOD_DAYS).ok_or_else(|| {
            UsageUnavailable::new(
                "usage.stats_unreadable",
                "`opencode stats` printed something Cortex does not read",
            )
        })?;
        Ok(UsageReading {
            windows: Vec::new(),
            plan: None,
            consumption: Some(consumption),
            observed_at: now,
        })
    }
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

    #[test]
    fn a_read_runs_stats_in_its_own_server_and_has_consumption_but_no_limits() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| printed(STATS, 0));
        let source = source(commands.clone(), Arc::new(FakeRuntime::new("opencode")));

        let reading = source.read(now(), &cid()).unwrap();

        assert!(
            reading.windows.is_empty(),
            "OpenCode has no limits to report"
        );
        assert_eq!(reading.consumption.unwrap().input_tokens, 109_923);
        assert_eq!(reading.observed_at, now());
        let runs = commands.runs();
        assert_eq!(runs[0].executable.to_string_lossy(), "opencode.exe");
        assert_eq!(
            runs[0].args,
            ["stats", "--json", "--days", "7", "--standalone"]
        );
        assert!(runs[0].stdin.is_empty());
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
