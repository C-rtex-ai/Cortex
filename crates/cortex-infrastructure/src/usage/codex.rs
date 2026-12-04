//! Codex's usage, from its app-server (`account/rateLimits/read`).
//!
//! `codex app-server` is Codex's own protocol server over stdio. Cortex starts
//! it for one read, asks, and ends it with its tree as soon as the answer
//! arrives. The server reads the usage from OpenAI with the sign-in Codex
//! already holds: Cortex never opens Codex's credentials and a read spends no
//! quota (no model request). Without a ChatGPT sign-in the server refuses and
//! Cortex shows why.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::setup::CommandPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{
    UsageReading, UsageSource, UsageUnavailable, UsageWindow, timestamp_from_epoch_seconds,
};
use serde_json::{Value, json};

use cortex_domain::usage::{clip, command_for};

/// The `id` of the usage request; the server's other messages are ignored.
const USAGE_REQUEST_ID: u64 = 2;
/// A healthy read takes about a second; this only ends a stuck one.
const READ_TIMEOUT: Duration = Duration::from_secs(30);
const LOGIN_HINT: &str =
    "Codex reports usage for a ChatGPT sign-in. Run `codex login` in a terminal.";

pub struct CodexUsage {
    runtime: Arc<dyn AgentRuntime>,
    commands: Arc<dyn CommandPort>,
}

impl CodexUsage {
    /// `runtime` is Codex's adapter, which says where its executable is.
    pub fn new(runtime: Arc<dyn AgentRuntime>, commands: Arc<dyn CommandPort>) -> Self {
        Self { runtime, commands }
    }
}

impl UsageSource for CodexUsage {
    fn runtime_id(&self) -> &str {
        self.runtime.runtime_id().as_str()
    }

    fn display_name(&self) -> &str {
        "Codex"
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
        self.read_in(&[], now, correlation_id)
    }
}

impl CodexUsage {
    /// One read with `environment` added: an account's `CODEX_HOME` (ADR 0059).
    pub(crate) fn read_in(
        &self,
        environment: &[(String, String)],
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        let mut spec = command_for(&self.runtime, &["app-server"], READ_TIMEOUT, correlation_id)?;
        spec.environment.extend_from_slice(environment);
        spec.stdin = requests();

        let cancel = AtomicBool::new(false);
        let start = answer_start();
        let outcome = self
            .commands
            .run(
                &spec,
                &mut |line| {
                    // The server also sends notifications; once the answer to
                    // the usage request has started, it has nothing more to do.
                    // `on_line` gets the line clipped for display, so only its
                    // start is read here: the whole answer is in the outcome.
                    if line.starts_with(&start) {
                        cancel.store(true, Ordering::SeqCst);
                    }
                },
                &cancel,
                correlation_id,
            )
            .map_err(|error| UsageUnavailable::new("usage.launch_failed", clip(error.message())))?;
        match answer(&outcome.stdout) {
            Some(answer) => parse_rate_limits(&answer, now),
            None if outcome.timed_out => Err(UsageUnavailable::new(
                "usage.timed_out",
                "Codex did not answer in time",
            )),
            None => Err(UsageUnavailable::new(
                "usage.no_answer",
                match outcome.last_line() {
                    Some(line) => format!("Codex ended without an answer: {}", clip(line)),
                    None => "Codex ended without an answer".to_owned(),
                },
            )),
        }
    }
}

/// The start of the usage answer as the server writes it (compact JSON, `id` first).
fn answer_start() -> String {
    format!("{{\"id\":{USAGE_REQUEST_ID},")
}

/// The answer to the usage request among the lines the server wrote.
fn answer(stdout: &str) -> Option<Value> {
    stdout
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|message| message["id"].as_u64() == Some(USAGE_REQUEST_ID))
}

/// What the app-server is told, in order: the handshake and the question.
fn requests() -> Vec<String> {
    [
        json!({
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": {
                    "name": "cortex-usage-monitor",
                    "title": "Cortex Usage Monitor",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": null,
            },
        }),
        json!({ "method": "initialized" }),
        json!({ "id": USAGE_REQUEST_ID, "method": "account/rateLimits/read", "params": null }),
    ]
    .iter()
    .map(Value::to_string)
    .collect()
}

/// The reading in the answer to `account/rateLimits/read`.
fn parse_rate_limits(answer: &Value, now: Timestamp) -> Result<UsageReading, UsageUnavailable> {
    if let Some(error) = answer.get("error") {
        let message = error["message"]
            .as_str()
            .unwrap_or("Codex refused the request");
        let lower = message.to_lowercase();
        let refusal = UsageUnavailable::new("usage.refused", clip(message));
        return Err(
            if ["auth", "login", "sign", "token"]
                .iter()
                .any(|word| lower.contains(word))
            {
                refusal.with_hint(LOGIN_HINT).with_command("codex login")
            } else {
                refusal
            },
        );
    }
    let result = &answer["result"];
    // The multi-bucket view names the plan's own bucket; the single one
    // mirrors it for older servers.
    let snapshot = match &result["rateLimitsByLimitId"]["codex"] {
        Value::Null => &result["rateLimits"],
        bucket => bucket,
    };
    let windows: Vec<UsageWindow> = ["primary", "secondary"]
        .iter()
        .filter_map(|name| window(&snapshot[*name]))
        .collect();
    if windows.is_empty() {
        return Err(UsageUnavailable::new(
            "usage.no_limits",
            "Codex reports no usage limits for this account",
        ));
    }
    Ok(UsageReading {
        windows,
        amounts: Vec::new(),
        plan: snapshot["planType"].as_str().map(str::to_owned),
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: now,
    })
}

fn window(value: &Value) -> Option<UsageWindow> {
    if value.is_null() {
        return None;
    }
    UsageWindow::new(
        value["usedPercent"].as_f64()?,
        value["windowDurationMins"]
            .as_u64()
            .and_then(|minutes| u32::try_from(minutes).ok()),
        value["resetsAt"]
            .as_i64()
            .and_then(timestamp_from_epoch_seconds),
    )
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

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

    /// What `codex app-server` 0.166 answered on 2026-11-17 for a free plan
    /// (the account id removed).
    const FREE_PLAN: &str = r#"{"id":2,"result":{"ordinaryUsageAllowed":true,"rateLimits":{"limitId":"codex","limitName":null,"normalModelSlug":null,"primary":{"usedPercent":0,"windowDurationMins":43200,"resetsAt":1797526142},"secondary":null,"credits":{"hasCredits":false,"unlimited":false,"balance":null},"individualLimit":null,"spendControlReached":false,"planType":"free","rateLimitReachedType":null},"rateLimitsByLimitId":{"codex":{"limitId":"codex","limitName":null,"normalModelSlug":null,"primary":{"usedPercent":0,"windowDurationMins":43200,"resetsAt":1797526142},"secondary":null,"credits":{"hasCredits":false,"unlimited":false,"balance":null},"individualLimit":null,"spendControlReached":false,"planType":"free","rateLimitReachedType":null}},"rateLimitResetCredits":{"availableCount":0,"credits":[]},"accountId":"ACCOUNT","rateLimitUpsell":null}}"#;

    fn parse(text: &str) -> Result<UsageReading, UsageUnavailable> {
        parse_rate_limits(&serde_json::from_str(text).unwrap(), now())
    }

    #[test]
    fn the_real_answer_of_a_free_plan_is_one_monthly_window() {
        let reading = parse(FREE_PLAN).unwrap();

        assert_eq!(reading.windows.len(), 1);
        let window = &reading.windows[0];
        assert_eq!(window.label(), "Monthly");
        assert_eq!(window.used_percent(), 0.0);
        assert_eq!(window.remaining_percent(), 100.0);
        assert_eq!(
            window.resets_at(),
            Some(Timestamp::from_unix_millis(1_797_526_142_000))
        );
        assert_eq!(reading.plan.as_deref(), Some("free"));
        assert_eq!(reading.observed_at, now());
    }

    #[test]
    fn a_paid_plan_has_a_five_hour_and_a_weekly_window() {
        let text = r#"{"id":2,"result":{"rateLimits":{"limitId":"codex","primary":{"usedPercent":37,"windowDurationMins":300,"resetsAt":1794910000},"secondary":{"usedPercent":12,"windowDurationMins":10080,"resetsAt":1795400000},"planType":"plus"}}}"#;

        let reading = parse(text).unwrap();

        let labels: Vec<_> = reading.windows.iter().map(UsageWindow::label).collect();
        assert_eq!(labels, ["5h", "Weekly"]);
        assert_eq!(reading.windows[0].remaining_percent(), 63.0);
        assert_eq!(reading.plan.as_deref(), Some("plus"));
    }

    #[test]
    fn an_answer_without_windows_says_there_are_no_limits() {
        let text = r#"{"id":2,"result":{"rateLimits":{"limitId":"codex","primary":null,"secondary":null}}}"#;

        assert_eq!(parse(text).unwrap_err().code, "usage.no_limits");
    }

    #[test]
    fn a_window_that_makes_no_sense_is_dropped_and_a_bad_reset_is_not_a_date() {
        let text = r#"{"id":2,"result":{"rateLimits":{"primary":{"usedPercent":140,"windowDurationMins":300,"resetsAt":1794910000},"secondary":{"usedPercent":5,"windowDurationMins":10080,"resetsAt":1795400000000}}}}"#;

        let reading = parse(text).unwrap();

        assert_eq!(reading.windows.len(), 1, "the 140% window is gone");
        assert_eq!(reading.windows[0].label(), "Weekly");
        assert_eq!(
            reading.windows[0].resets_at(),
            None,
            "milliseconds are not a date"
        );
    }

    #[test]
    fn a_refusal_for_the_sign_in_says_how_to_sign_in() {
        let text = r#"{"id":2,"error":{"code":-32600,"message":"codex account authentication required to read rate limits"}}"#;

        let error = parse(text).unwrap_err();

        assert_eq!(error.code, "usage.refused");
        assert!(error.reason.contains("authentication required"));
        assert_eq!(error.command.as_deref(), Some("codex login"));
    }

    #[test]
    fn any_other_refusal_is_quoted_without_a_hint() {
        let text = r#"{"id":2,"error":{"code":-1,"message":"backend is down"}}"#;

        let error = parse(text).unwrap_err();

        assert_eq!(error.reason, "backend is down");
        assert!(error.hint.is_none() && error.command.is_none());
    }

    fn source(commands: Arc<FakeCommands>, runtime: Arc<FakeRuntime>) -> CodexUsage {
        CodexUsage::new(runtime, commands)
    }

    fn answered(line: &str) -> (Vec<String>, Result<CommandOutcome, CortexError>) {
        let lines = vec![
            r#"{"id":1,"result":{}}"#.to_owned(),
            r#"{"method":"account/updated","params":{}}"#.to_owned(),
            line.to_owned(),
        ];
        let stdout = lines.join("\n");
        (
            lines,
            Ok(CommandOutcome {
                cancelled: true,
                stdout,
                ..CommandOutcome::default()
            }),
        )
    }

    #[test]
    fn an_answer_longer_than_a_display_line_is_read_whole() {
        // `on_line` gets the line clipped for display; the outcome has it whole.
        let clipped = format!("{}…", &FREE_PLAN[..400]);
        let commands = Arc::new(FakeCommands::default());
        commands.respond(move |_| {
            (
                vec![clipped.clone()],
                Ok(CommandOutcome {
                    cancelled: true,
                    stdout: FREE_PLAN.to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });
        let source = source(commands, Arc::new(FakeRuntime::new("codex")));

        let reading = source.read(now(), &cid()).unwrap();

        assert_eq!(reading.plan.as_deref(), Some("free"));
    }

    #[test]
    fn a_read_asks_the_app_server_and_ends_it_at_the_answer() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| answered(FREE_PLAN));
        let source = source(commands.clone(), Arc::new(FakeRuntime::new("codex")));

        let reading = source.read(now(), &cid()).unwrap();

        assert_eq!(reading.plan.as_deref(), Some("free"));
        let runs = commands.runs();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].executable, PathBuf::from("codex.exe"));
        assert_eq!(runs[0].args, ["app-server"]);
        let methods: Vec<_> = runs[0]
            .stdin
            .iter()
            .map(|line| {
                let message: Value = serde_json::from_str(line).unwrap();
                message["method"].as_str().unwrap().to_owned()
            })
            .collect();
        assert_eq!(
            methods,
            ["initialize", "initialized", "account/rateLimits/read"],
            "the handshake comes before the question"
        );
        assert!(
            !runs[0].stdin.iter().any(|line| line.contains("token")),
            "nothing secret is sent"
        );
    }

    #[test]
    fn a_server_that_never_answers_is_a_timeout_not_a_made_up_reading() {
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
        let source = source(commands, Arc::new(FakeRuntime::new("codex")));

        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.timed_out"
        );
    }

    #[test]
    fn a_server_that_ends_without_answering_says_what_it_printed() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(1),
                    stderr: "error: unknown flag\n".to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });
        let source = source(commands, Arc::new(FakeRuntime::new("codex")));

        let error = source.read(now(), &cid()).unwrap_err();

        assert_eq!(error.code, "usage.no_answer");
        assert!(error.reason.contains("unknown flag"), "{}", error.reason);
    }

    #[test]
    fn without_the_cli_nothing_is_run_and_the_remediation_is_the_hint() {
        let commands = Arc::new(FakeCommands::default());
        let runtime = Arc::new(FakeRuntime::new("codex"));
        runtime.set_unavailable(Some("Codex is not installed"));
        let source = source(commands.clone(), runtime);

        let error = source.read(now(), &cid()).unwrap_err();

        assert_eq!(error.code, "usage.not_installed");
        assert!(error.reason.contains("not installed"));
        assert!(error.hint.is_some());
        assert!(commands.runs().is_empty());
    }

    #[test]
    fn a_cli_that_cannot_be_launched_is_unavailable() {
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|_| {
            (
                Vec::new(),
                Err(CortexError::new(
                    "setup.launch_failed",
                    cortex_domain::error::ErrorCategory::Integration,
                    "Could not launch codex.exe",
                    &CorrelationId::generate(&SequentialIds::new("e")),
                )),
            )
        });
        let source = source(commands, Arc::new(FakeRuntime::new("codex")));

        assert_eq!(
            source.read(now(), &cid()).unwrap_err().code,
            "usage.launch_failed"
        );
    }
}
