//! The readers of the Usage Monitor (ADR 0042), one per CLI and independent of
//! each other. Each asks its CLI through an interface the vendor ships and
//! reports what the CLI says, or why it says nothing:
//!
//! - Codex: its app-server (`account/rateLimits/read`), which uses the sign-in
//!   Codex already has. Cortex never opens `auth.json`.
//! - Claude Code: the snapshot its status line leaves through a bridge script
//!   Cortex writes (Claude Code reports plan limits nowhere else without a
//!   model request, which would spend the quota it measures).
//! - OpenCode: no limits exist to read; `opencode stats` gives what it used
//!   locally.
//! - A CLI with no limits to read at all (Kilo, ADR 0048): [`NoLimitsUsage`]
//!   says so without running it, so its agents' turns still have an entry.
//!
//! A reader finds the executable the way the runtime adapter does (its
//! `health`), runs the CLI with the environment of its setup checks, and
//! parses the answer with a pure function. What it quotes from a CLI is
//! clipped to one line; nothing it logs or returns holds a credential.

mod claude_code;
mod codex;
mod opencode;

pub use claude_code::ClaudeCodeUsage;
pub use codex::CodexUsage;
pub use opencode::OpenCodeUsage;

use std::sync::Arc;
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::setup::CommandSpec;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{UsageReading, UsageSource, UsageUnavailable};

/// Characters of a CLI's message that are kept.
const MAX_REASON_CHARS: usize = 200;

/// A CLI's message as one short line.
fn clip(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(MAX_REASON_CHARS) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line,
    }
}

/// The command that runs `runtime`'s CLI with `args`, in the environment of
/// its setup checks (which keeps the CLI from starting its own updater), or
/// why the CLI cannot run.
fn command_for(
    runtime: &Arc<dyn AgentRuntime>,
    args: &[&str],
    timeout: std::time::Duration,
    correlation_id: &CorrelationId,
) -> Result<CommandSpec, UsageUnavailable> {
    let executable = runtime
        .health(correlation_id)
        .map_err(not_installed)?
        .executable
        .ok_or_else(|| UsageUnavailable::new("usage.not_installed", "The CLI was not found"))?;
    let mut spec = CommandSpec::new(&executable, args, timeout);
    if let Some(setup) = runtime.setup() {
        spec.environment = setup
            .probe_environment
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
    }
    Ok(spec)
}

/// How often a [`NoLimitsUsage`] is asked again: its answer never changes.
const NO_LIMITS_EVERY: Duration = Duration::from_secs(3600);

/// The entry of a runtime whose CLI reports no plan limits Cortex can read: it
/// only says so, and never runs the CLI.
pub struct NoLimitsUsage {
    runtime_id: String,
    display_name: String,
}

impl NoLimitsUsage {
    pub fn new(runtime_id: impl Into<String>, display_name: impl Into<String>) -> Self {
        Self {
            runtime_id: runtime_id.into(),
            display_name: display_name.into(),
        }
    }
}

impl UsageSource for NoLimitsUsage {
    fn runtime_id(&self) -> &str {
        &self.runtime_id
    }

    fn display_name(&self) -> &str {
        &self.display_name
    }

    fn refresh_every(&self) -> Duration {
        NO_LIMITS_EVERY
    }

    fn fresh_for(&self) -> Duration {
        NO_LIMITS_EVERY
    }

    fn read(
        &self,
        _now: Timestamp,
        _correlation_id: &CorrelationId,
    ) -> Result<UsageReading, UsageUnavailable> {
        Err(UsageUnavailable::new(
            "usage.no_limits",
            format!("{} reports no plan limits to Cortex", self.display_name),
        ))
    }
}

fn not_installed(error: CortexError) -> UsageUnavailable {
    let unavailable = UsageUnavailable::new("usage.not_installed", clip(error.message()));
    match error.remediation() {
        Some(remediation) => unavailable.with_hint(clip(remediation)),
        None => unavailable,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cli_without_limits_says_so_with_its_name_and_runs_nothing() {
        let source = NoLimitsUsage::new("kilo", "Kilo");
        let correlation_id =
            CorrelationId::generate(&cortex_domain::testing::SequentialIds::new("u"));

        let problem = source
            .read(Timestamp::from_unix_millis(0), &correlation_id)
            .unwrap_err();

        assert_eq!(
            (source.runtime_id(), source.display_name()),
            ("kilo", "Kilo")
        );
        assert_eq!(problem.code, "usage.no_limits");
        assert_eq!(problem.reason, "Kilo reports no plan limits to Cortex");
    }

    #[test]
    fn a_message_is_one_short_line() {
        assert_eq!(clip("  one\n two\t three  "), "one two three");
        let long = "é".repeat(MAX_REASON_CHARS + 9);
        assert_eq!(clip(&long).chars().count(), MAX_REASON_CHARS + 1);
        assert!(clip(&long).ends_with('…'));
    }
}
