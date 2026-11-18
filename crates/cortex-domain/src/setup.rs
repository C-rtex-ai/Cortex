//! Runtime setup (ADR 0015): what Cortex needs to find, install and check a
//! runtime's CLI. Each adapter declares the official install method of its
//! CLI and how to ask the CLI, without any interaction, for its version and
//! whether it is signed in; the Core runs those commands through
//! [`CommandPort`] and finds executables through [`ExecutableLocator`], which
//! sees the user's `PATH` as Windows has it now, not as it was when Cortex
//! started.
//!
//! Installing a CLI never signs anyone in and grants no subscription or
//! credits: Cortex only asks a CLI whether it is signed in and tells the user
//! which command signs it in.

use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crate::error::CortexError;
use crate::ids::CorrelationId;

/// A folder of the user's profile where CLIs install themselves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KnownFolder {
    /// `%USERPROFILE%`.
    UserProfile,
    /// `%LOCALAPPDATA%`.
    LocalAppData,
    /// `%APPDATA%`.
    RoamingAppData,
}

impl KnownFolder {
    /// The environment variable that names the folder on Windows.
    pub fn variable(self) -> &'static str {
        match self {
            Self::UserProfile => "USERPROFILE",
            Self::LocalAppData => "LOCALAPPDATA",
            Self::RoamingAppData => "APPDATA",
        }
    }
}

/// Where executables are, as the system has them now (port).
pub trait ExecutableLocator: Send + Sync {
    /// The directories to search, in order and without repeats: the `PATH`
    /// of the Cortex process, then the directories the user's and the
    /// machine's `PATH` hold now. A CLI whose installer added its folder to
    /// the `PATH` after Cortex started is found without restarting Cortex.
    fn search_path(&self) -> Vec<PathBuf>;

    /// The absolute path of `folder`, if the system names one.
    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf>;
}

/// The locator of the Cortex process's own environment: its `PATH` and the
/// profile variables. The default of every adapter, so tests and other
/// systems need nothing else.
#[derive(Debug, Clone, Copy, Default)]
pub struct EnvironmentLocator;

impl ExecutableLocator for EnvironmentLocator {
    fn search_path(&self) -> Vec<PathBuf> {
        env::var_os("PATH")
            .map(|path| split_search_path(&path))
            .unwrap_or_default()
    }

    fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
        env::var_os(folder.variable())
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
}

/// The directories of a `PATH` value, without empty entries.
pub fn split_search_path(path: &OsString) -> Vec<PathBuf> {
    env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect()
}

/// The first `name` that is a file in one of `dirs`.
pub fn find_in_dirs<'a>(
    dirs: impl IntoIterator<Item = &'a PathBuf>,
    name: &str,
) -> Option<PathBuf> {
    dirs.into_iter()
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
}

/// `folder` joined with the relative `parts`, when the locator knows it.
pub fn in_known_folder(
    locator: &dyn ExecutableLocator,
    folder: KnownFolder,
    parts: &[&str],
) -> Option<PathBuf> {
    locator
        .known_folder(folder)
        .map(|root| parts.iter().fold(root, |path, part| path.join(part)))
}

/// An official way to install a CLI, as its vendor documents it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallMethod {
    /// `winget install` of `package_id` from the winget source, for the
    /// current user only, unattended.
    Winget { package_id: &'static str },
    /// `npm install --global` of `package`, run as `node.exe npm-cli.js`
    /// (never through a shell). Needs Node.js with npm.
    NpmGlobal { package: &'static str },
    /// The vendor's own PowerShell installer, `irm <url> | iex`, in a
    /// PowerShell without profile; `environment` is added to its environment.
    /// `url` is a constant https address of the vendor.
    VendorPowerShell {
        url: &'static str,
        environment: &'static [(&'static str, &'static str)],
    },
}

impl InstallMethod {
    /// A short name for the window: `winget`, `npm` or `vendor_installer`.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Winget { .. } => "winget",
            Self::NpmGlobal { .. } => "npm",
            Self::VendorPowerShell { .. } => "vendor_installer",
        }
    }

    /// What it installs from, for people.
    pub fn source(&self) -> String {
        match self {
            Self::Winget { package_id } => format!("winget package {package_id}"),
            Self::NpmGlobal { package } => format!("npm package {package}"),
            Self::VendorPowerShell { url, .. } => format!("the vendor's installer {url}"),
        }
    }
}

/// What a CLI says about its sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    SignedIn,
    SignedOut,
    /// The CLI's answer could not be read as either.
    Unknown,
}

/// How to ask a CLI whether it is signed in, without any interaction. The
/// answer may name the account: it is read here and never stored or logged.
#[derive(Debug, Clone, Copy)]
pub struct SignInProbe {
    pub args: &'static [&'static str],
    pub read: fn(&CommandOutcome) -> SignIn,
}

/// How a runtime's CLI is installed and checked, as its adapter declares it.
#[derive(Debug, Clone)]
pub struct RuntimeSetup {
    pub install: InstallMethod,
    /// The command a person runs to install the CLI by hand (one command, as
    /// the vendor documents it, so it can be copied as is).
    pub manual_install: &'static str,
    /// Where the vendor documents the installation.
    pub docs_url: &'static str,
    /// The arguments that make the CLI print its version and exit.
    pub version_args: &'static [&'static str],
    /// Added to the environment of the version and sign-in checks, so that a
    /// check never starts the CLI's own updater (the vendors' documented
    /// switches).
    pub probe_environment: &'static [(&'static str, &'static str)],
    pub sign_in: SignInProbe,
    /// What a person runs in a terminal to sign the CLI in.
    pub sign_in_command: &'static str,
    /// Whether the CLI can do nothing useful until signed in. OpenCode's
    /// free models work without, so its sign-in is optional.
    pub sign_in_required: bool,
    /// The executable `config.json` sets for the runtime, if any: Cortex
    /// never installs over a configured path, even a missing one.
    pub configured_executable: Option<PathBuf>,
}

/// A short-lived command: launched directly, never through a shell, with no
/// window and, unless `stdin` says otherwise, no input; its whole process tree
/// ends when `timeout` passes or it is cancelled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSpec {
    pub executable: PathBuf,
    pub args: Vec<String>,
    /// Added to the environment inherited from Cortex. Never secrets.
    pub environment: Vec<(String, String)>,
    pub timeout: Duration,
    /// Lines written to the command's input as it starts; the input then
    /// stays open until the command ends, so a server that answers requests
    /// does not see the end of its input before it has answered. Empty: no
    /// input at all.
    pub stdin: Vec<String>,
}

impl CommandSpec {
    pub fn new(executable: &Path, args: &[&str], timeout: Duration) -> Self {
        Self {
            executable: executable.to_path_buf(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            environment: Vec::new(),
            timeout,
            stdin: Vec::new(),
        }
    }
}

/// How a command ended and what it wrote.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CommandOutcome {
    /// `None` when Cortex ended it (timeout or cancel).
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
    /// The end of each stream, bounded, lossily decoded.
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutcome {
    pub fn succeeded(&self) -> bool {
        self.exit_code == Some(0)
    }

    /// The last non-empty line of stderr, else of stdout.
    pub fn last_line(&self) -> Option<&str> {
        last_line(&self.stderr).or_else(|| last_line(&self.stdout))
    }
}

fn last_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).rfind(|line| !line.is_empty())
}

/// Runs the short-lived commands of runtime setup (port).
pub trait CommandPort: Send + Sync {
    /// Runs `spec` to its end. Each non-empty output line, of either stream,
    /// reaches `on_line` on the calling thread as it arrives. Once `cancel`
    /// is set or `spec.timeout` passes, the whole tree is ended and the
    /// outcome says so. `Err` only when the command could not be launched.
    fn run(
        &self,
        spec: &CommandSpec,
        on_line: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError>;

    /// The command that installs with `method` on this system, unattended,
    /// with `timeout`. `Err` (`setup.tool_missing`) when the tool it needs is
    /// not there: winget, Node.js with npm, or Windows PowerShell.
    fn install_command(
        &self,
        method: &InstallMethod,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<CommandSpec, CortexError>;
}

/// The first `major.minor.patch` version in `text`, with any pre-release or
/// build suffix that follows it (`2.1.301 (Claude Code)` → `2.1.301`).
pub fn parse_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if bytes[start].is_ascii_digit()
            && (start == 0 || !continues_number(bytes[start - 1]))
            && let Some(end) = version_end(bytes, start)
        {
            return Some(text[start..end].to_owned());
        }
        start += 1;
    }
    None
}

/// Whether a digit after `byte` belongs to a number already started there.
fn continues_number(byte: u8) -> bool {
    byte.is_ascii_digit() || byte == b'.'
}

/// The end of a version starting at `start`: three dot-separated numbers,
/// then an optional `-`/`+` suffix of alphanumerics, dots and dashes.
fn version_end(bytes: &[u8], start: usize) -> Option<usize> {
    let mut at = start;
    for part in 0..3 {
        let digits = bytes[at..]
            .iter()
            .take_while(|b| b.is_ascii_digit())
            .count();
        if digits == 0 {
            return None;
        }
        at += digits;
        if part < 2 {
            if bytes.get(at) != Some(&b'.') {
                return None;
            }
            at += 1;
        }
    }
    if matches!(bytes.get(at), Some(b'-' | b'+')) {
        let suffix = bytes[at + 1..]
            .iter()
            .take_while(|b| b.is_ascii_alphanumeric() || **b == b'.' || **b == b'-')
            .count();
        if suffix > 0 {
            at += 1 + suffix;
        }
    }
    // A fourth number (`1.2.3.4`) is not a semantic version.
    if bytes.get(at) == Some(&b'.') && bytes.get(at + 1).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    Some(at)
}

/// `text` without ANSI escape sequences (colours, cursor moves), which some
/// CLIs write even when their output is a pipe.
pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('[') => {
                chars.next();
                // Parameters and intermediates, then one final byte.
                for c in chars.by_ref() {
                    if ('@'..='~').contains(&c) {
                        break;
                    }
                }
            }
            Some(']') => {
                chars.next();
                // An OSC ends with BEL or ESC \.
                while let Some(c) = chars.next() {
                    if c == '\u{7}' {
                        break;
                    }
                    if c == '\u{1b}' && chars.peek() == Some(&'\\') {
                        chars.next();
                        break;
                    }
                }
            }
            Some(_) => {
                chars.next();
            }
            None => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_read_from_what_the_clis_print() {
        assert_eq!(
            parse_version("2.1.301 (Claude Code)").as_deref(),
            Some("2.1.301")
        );
        assert_eq!(
            parse_version("codex-cli 0.162.1").as_deref(),
            Some("0.162.1")
        );
        assert_eq!(parse_version("1.19.0\n").as_deref(), Some("1.19.0"));
        assert_eq!(
            parse_version("v2.0.31-beta.2 build").as_deref(),
            Some("2.0.31-beta.2")
        );
        assert_eq!(parse_version("tool 1.2").as_deref(), None);
        assert_eq!(parse_version("10.0.26300.0").as_deref(), None);
        assert_eq!(parse_version("1.2 then 4.5.6").as_deref(), Some("4.5.6"));
        assert_eq!(parse_version("").as_deref(), None);
    }

    #[test]
    fn ansi_sequences_are_removed() {
        assert_eq!(
            strip_ansi("\u{1b}[0m\u{1b}[90m●\u{1b}[0m  1 credentials"),
            "●  1 credentials"
        );
        assert_eq!(strip_ansi("a\u{1b}]0;title\u{7}b"), "ab");
        assert_eq!(strip_ansi("plain"), "plain");
    }

    #[test]
    fn the_last_line_prefers_stderr() {
        let outcome = CommandOutcome {
            exit_code: Some(1),
            stdout: "out\n".to_owned(),
            stderr: "WARNING: x\nNot logged in\n\n".to_owned(),
            ..CommandOutcome::default()
        };
        assert_eq!(outcome.last_line(), Some("Not logged in"));
        let quiet = CommandOutcome {
            stdout: " only out \n".to_owned(),
            ..CommandOutcome::default()
        };
        assert_eq!(quiet.last_line(), Some("only out"));
        assert_eq!(CommandOutcome::default().last_line(), None);
    }

    #[test]
    fn known_folders_join_their_parts() {
        struct Fixed;
        impl ExecutableLocator for Fixed {
            fn search_path(&self) -> Vec<PathBuf> {
                Vec::new()
            }
            fn known_folder(&self, folder: KnownFolder) -> Option<PathBuf> {
                (folder == KnownFolder::LocalAppData).then(|| PathBuf::from("/local"))
            }
        }
        assert_eq!(
            in_known_folder(&Fixed, KnownFolder::LocalAppData, &["a", "b.exe"]),
            Some(PathBuf::from("/local").join("a").join("b.exe"))
        );
        assert_eq!(
            in_known_folder(&Fixed, KnownFolder::UserProfile, &["a"]),
            None
        );
    }

    #[test]
    fn install_methods_name_their_source() {
        let winget = InstallMethod::Winget {
            package_id: "Vendor.Tool",
        };
        assert_eq!(winget.kind(), "winget");
        assert_eq!(winget.source(), "winget package Vendor.Tool");
        let npm = InstallMethod::NpmGlobal { package: "tool" };
        assert_eq!(
            (npm.kind(), npm.source().as_str()),
            ("npm", "npm package tool")
        );
        let vendor = InstallMethod::VendorPowerShell {
            url: "https://example.invalid/i.ps1",
            environment: &[],
        };
        assert_eq!(vendor.kind(), "vendor_installer");
    }
}
