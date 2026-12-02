//! Ponytail (WIT-59, ADR 0058): the "lazy senior developer" ruleset that
//! keeps the agents' changes small, installed for each runtime through the
//! mechanism that runtime really has (a plugin with hooks, a plugin of skills,
//! or hooks only), and its band ledger: the cost, turns, agent time and tokens
//! of each task, which Claude Code writes after every turn to
//! `~/.config/ponytail/band/<project>.csv`.
//!
//! Everything here is read from the files the runtimes and Ponytail write:
//! nothing is estimated. A runtime whose state cannot be read reports why,
//! instead of a guess.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::setup::CommandSpec;

/// The Ponytail release Cortex installs and checks against.
pub const PONYTAIL_VERSION: &str = "5.3.3";
/// The tasks of the ledger shown, the latest first.
pub const MAX_RECENT_TASKS: usize = 10;

/// How Ponytail reaches the agents of one runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mechanism {
    /// A plugin of the runtime, with lifecycle hooks (Claude Code, Codex) or
    /// one that injects the ruleset itself (OpenCode, Kilo).
    Plugin,
    /// A plugin of skills only, no hooks (Antigravity).
    Skills,
    /// Hooks merged into the runtime's hooks file (Cursor).
    Hooks,
}

/// Whether Ponytail's lifecycle hooks run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HookState {
    /// The mechanism has no hooks.
    None,
    Active,
    /// Installed, but the runtime runs them only once a person trusts them
    /// (Codex: `/hooks`).
    Untrusted,
    /// The hooks run `node`, which is not on the PATH.
    NodeMissing,
}

/// Ponytail for one runtime, as its files show it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Integration {
    pub runtime_id: &'static str,
    pub mechanism: Mechanism,
    pub installed: bool,
    pub enabled: bool,
    /// `None` when the runtime does not record it (OpenCode and Kilo resolve
    /// the npm package themselves).
    pub version: Option<String>,
    pub hooks: HookState,
    /// Why the state could not be read: an integration error.
    pub problem: Option<String>,
    /// Where the runtime installed it, when it has scopes (Claude Code:
    /// `user`, `managed`, `project <path>`, `local <path>`, each marked
    /// `(disabled)` when off). Only a user or managed install reaches every
    /// project, so only it makes the integration `enabled`.
    pub scopes: Vec<String>,
    /// What a person runs to install it by hand.
    pub manual_install: &'static str,
    /// Whether Cortex has the runtime CLI's commands for what is missing now
    /// (install, update or turn on); false when nothing is missing, or when
    /// only a person can do it.
    pub can_install: bool,
}

impl Integration {
    /// Installed, enabled and, where there are hooks, running them.
    pub fn working(&self) -> bool {
        self.installed
            && self.enabled
            && self.problem.is_none()
            && matches!(self.hooks, HookState::None | HookState::Active)
    }

    /// Installed at a version older than the one Cortex installs.
    pub fn outdated(&self) -> bool {
        self.installed
            && self
                .version
                .as_deref()
                .is_some_and(|version| older(version, PONYTAIL_VERSION))
    }
}

/// Whether `version` comes before `than` (`major.minor.patch`; anything that
/// does not parse is not called older).
pub fn older(version: &str, than: &str) -> bool {
    fn parts(text: &str) -> Option<Vec<u64>> {
        text.trim()
            .split('.')
            .map(|part| part.parse().ok())
            .collect()
    }
    match (parts(version), parts(than)) {
        (Some(version), Some(than)) => version < than,
        _ => false,
    }
}

/// Sums of ledger rows.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct LedgerTotals {
    pub tasks: u32,
    pub cost_usd: f64,
    pub turns: u64,
    pub agent_minutes: f64,
    pub tokens_total: u64,
    pub tokens_output: u64,
    /// `YYYY-MM-DD HH:MM`, as the ledger writes it.
    pub last_started: Option<String>,
}

impl LedgerTotals {
    pub fn add(&mut self, task: &LedgerTask) {
        self.tasks += 1;
        self.cost_usd += task.cost_usd;
        self.turns += task.turns;
        self.agent_minutes += task.agent_minutes;
        self.tokens_total += task.tokens_total;
        self.tokens_output += task.tokens_output;
        if self.last_started.as_deref() < Some(task.started.as_str()) {
            self.last_started = Some(task.started.clone());
        }
    }
}

/// One row of the ledger: one task.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LedgerTask {
    pub key: String,
    pub started: String,
    pub project: String,
    pub name: String,
    pub cost_usd: f64,
    pub turns: u64,
    pub agent_minutes: f64,
    pub tokens_total: u64,
    pub tokens_output: u64,
    pub tests: String,
    pub level: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LedgerProject {
    pub project: String,
    pub totals: LedgerTotals,
}

/// The band ledger: every task of every project.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Ledger {
    pub dir: PathBuf,
    /// The folder exists (the band wrote at least once).
    pub found: bool,
    pub totals: LedgerTotals,
    /// The latest activity first.
    pub projects: Vec<LedgerProject>,
    pub recent: Vec<LedgerTask>,
    /// Files that could not be read, with why.
    pub problems: Vec<String>,
}

/// What is on this machine now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PonytailReport {
    pub integrations: Vec<Integration>,
    /// The level the last Claude Code session left active, if any.
    pub active_mode: Option<String>,
    /// The level a new session starts at (`PONYTAIL_DEFAULT_MODE`, then the
    /// config file, then Ponytail's default `full`).
    pub default_mode: String,
    pub ledger: Ledger,
}

/// Reads Ponytail's state from the files of the runtimes and of Ponytail, and
/// names the runtime commands that install it (port).
pub trait PonytailPort: Send + Sync {
    /// Reads files only, so a page can ask it every few seconds.
    fn report(&self) -> PonytailReport;

    /// The commands that install Ponytail for `runtime_id` with its CLI at
    /// `executable`, or update it when it is there; empty when Cortex cannot
    /// (the person installs it by hand).
    fn install_commands(&self, runtime_id: &str, executable: &Path) -> Vec<CommandSpec>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        assert!(older("5.3.2", "5.3.3"));
        assert!(older("5.9.0", "5.10.0"));
        assert!(!older("5.3.3", "5.3.3"));
        assert!(!older("6.0.0", "5.3.3"));
        assert!(!older("latest", "5.3.3"));
    }

    #[test]
    fn working_needs_running_hooks() {
        let mut integration = Integration {
            runtime_id: "codex",
            mechanism: Mechanism::Plugin,
            installed: true,
            enabled: true,
            version: Some("5.3.3".into()),
            hooks: HookState::Untrusted,
            problem: None,
            scopes: Vec::new(),
            manual_install: "",
            can_install: true,
        };
        assert!(!integration.working());
        integration.hooks = HookState::Active;
        assert!(integration.working());
        assert!(!integration.outdated());
        integration.version = Some("5.2.0".into());
        assert!(integration.outdated());
    }
}
