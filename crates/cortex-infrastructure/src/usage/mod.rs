//! The readers of the Usage Monitor (ADR 0042), one per CLI and independent of
//! each other. Each asks its CLI through an interface the vendor ships and
//! reports what the CLI says, or why it says nothing:
//!
//! - Codex: its app-server (`account/rateLimits/read`), which uses the sign-in
//!   Codex already has. Cortex never opens `auth.json`.
//! - Claude Code: the snapshot its status line leaves through a bridge script
//!   Cortex writes (Claude Code reports plan limits nowhere else without a
//!   model request, which would spend the quota it measures).
//! - Antigravity: the snapshot its documented status line callback leaves
//!   through a bridge script Cortex configures.
//! - Cursor: its authenticated DashboardService returns the same plan usage
//!   used by Cursor Agent's own usage display.
//!
//! OpenCode and Kilo are read by commands of their CLIs, so their readers
//! live in their adapter crates (ADR 0009): `cortex_runtime_opencode::
//! OpenCodeUsage` and `cortex_runtime_kilo::KiloUsage`.
//!
//! A reader finds the executable the way the runtime adapter does (its
//! `health`), runs the CLI with the environment of its setup checks, and
//! parses the answer with a pure function. What it quotes from a CLI is
//! clipped to one line; nothing it logs or returns holds a credential.

mod antigravity;
mod claude_code;
mod codex;
mod cursor;
mod probe;
mod statusline_settings;

pub use antigravity::AntigravityUsage;
pub use probe::{PROBE_CANCELLED, ProbeOutcome, ProbeSessions, StatusLineProbe};
pub use claude_code::ClaudeCodeUsage;
pub use statusline_settings::Attachment;
pub use codex::CodexUsage;
pub use cursor::CursorUsage;
