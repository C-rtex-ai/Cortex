//! Browser sessions (WIT-59, ADR 0058): Obscura, a headless browser, which
//! Cortex installs in a folder of its own and runs for the orchestrator.
//!
//! A session is one `obscura mcp` process (MCP over stdio) in a Job Object of
//! its own, owned by the Agent Session that opened it: it keeps its page,
//! cookies and history between calls, every call has a timeout, an idle
//! session is closed, and every session ends when Cortex stops. Obscura runs
//! with its defaults: no stealth build, and private networks (localhost, the
//! LAN) stay blocked, since Cortex never passes `--allow-private-network`.
//! There is no silent fallback to another browser: without Obscura the tools
//! say so.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use serde::Serialize;
use serde_json::Value;

use crate::error::CortexError;
use crate::ids::CorrelationId;
use crate::process::ProcessOwner;
use crate::time::Timestamp;

/// The Obscura release Cortex installs, pinned by the SHA-256 GitHub shows
/// for its Windows archive.
pub const OBSCURA_VERSION: &str = "0.2.8";
pub const OBSCURA_ARCHIVE_URL: &str =
    "https://github.com/h4ckf0r0day/obscura/releases/download/v0.2.8/obscura-x86_64-windows.zip";
pub const OBSCURA_ARCHIVE_SHA256: &str =
    "467bce9ce8b3c8dbc5759b0da3aa22737b6d2ceba50c819bb602093768a54417";
pub const OBSCURA_ARCHIVE_BYTES: u64 = 72_738_380;

/// The most sessions open at once.
pub const MAX_SESSIONS: usize = 4;
pub const MAX_URL_CHARS: usize = 2_048;
/// The most characters of a page or an answer handed to an agent.
pub const MAX_ANSWER_CHARS: usize = 60_000;

/// The navigation tools of Obscura's MCP server an agent may call, by the
/// name Cortex gives them (Obscura's is `browser_<name>`). `evaluate`, `pdf`
/// and `screenshot` are left out: an agent reads pages, it does not run code
/// in them.
pub const BROWSER_ACTIONS: [&str; 10] = [
    "navigate",
    "snapshot",
    "click",
    "fill",
    "type",
    "press_key",
    "select_option",
    "wait_for",
    "network_requests",
    "console_messages",
];

/// Whether Obscura is installed, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserInstall {
    pub installed: bool,
    pub version: &'static str,
    pub sha256: &'static str,
    /// The folder Cortex manages.
    pub dir: PathBuf,
    pub executable: Option<PathBuf>,
}

/// An open session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserSession {
    pub session_id: String,
    #[serde(skip)]
    pub owner: ProcessOwner,
    pub agent_id: String,
    pub pid: u32,
    pub started_at: Timestamp,
    pub last_used_at: Timestamp,
    /// The last address navigated to.
    pub url: Option<String>,
    pub calls: u32,
}

/// Obscura, installed and run by Cortex (port).
pub trait BrowserPort: Send + Sync {
    fn installation(&self) -> BrowserInstall;

    /// Downloads the pinned archive, checks its size and SHA-256 and puts the
    /// executables in the managed folder; `progress` gets the bytes done and
    /// in all. Stops when `cancel` is set. One already there is kept.
    fn install(
        &self,
        progress: &dyn Fn(u64, u64),
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Starts a session owned by `owner` and returns once it answers.
    fn open(
        &self,
        owner: ProcessOwner,
        correlation_id: &CorrelationId,
    ) -> Result<BrowserSession, CortexError>;

    /// Calls Obscura's tool `browser_<action>` in the session; the text it
    /// answered, bounded.
    fn call(
        &self,
        session_id: &str,
        action: &str,
        arguments: Value,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError>;

    /// Ends the session's process tree. Idempotent.
    fn close(&self, session_id: &str, correlation_id: &CorrelationId);

    fn sessions(&self) -> Vec<BrowserSession>;

    /// One page as Markdown (`obscura fetch <url> --dump markdown`), with no
    /// session.
    fn fetch(&self, url: &str, correlation_id: &CorrelationId) -> Result<String, CortexError>;

    /// Ends every session (the Core stops).
    fn close_all(&self, correlation_id: &CorrelationId);
}

/// Whether `url` is an address an agent may open: `http` or `https`, with a
/// host, at most [`MAX_URL_CHARS`]. Obscura itself refuses private networks.
pub fn valid_url(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    url.len() <= MAX_URL_CHARS
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
        && rest.is_some_and(|rest| !rest.is_empty() && !rest.starts_with('/'))
}

/// `text` cut at [`MAX_ANSWER_CHARS`], saying so.
pub fn bounded(text: String) -> String {
    match text.char_indices().nth(MAX_ANSWER_CHARS) {
        Some((at, _)) => format!(
            "{}\n\n[cut by Cortex at {MAX_ANSWER_CHARS} characters]",
            &text[..at]
        ),
        None => text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_valid() {
        assert!(valid_url("https://example.com/a?b=c"));
        assert!(valid_url("http://example.com"));
        assert!(!valid_url("file:///C:/Windows/win.ini"));
        assert!(!valid_url("javascript:alert(1)"));
        assert!(!valid_url("https://"));
        assert!(!valid_url("https:///path"));
        assert!(!valid_url("https://exa mple.com"));
        assert!(!valid_url(&format!("https://e.com/{}", "a".repeat(MAX_URL_CHARS))));
    }

    #[test]
    fn long_answers_are_cut() {
        assert_eq!(bounded("short".into()), "short");
        let cut = bounded("x".repeat(MAX_ANSWER_CHARS + 5));
        assert!(cut.starts_with(&"x".repeat(MAX_ANSWER_CHARS)));
        assert!(cut.ends_with("characters]"));
    }
}
