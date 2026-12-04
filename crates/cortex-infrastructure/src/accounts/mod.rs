//! Accounts of Claude Code and Codex (WIT-60, ADR 0059): where they are kept,
//! what their homes share with the default login, how a person signs one in and
//! what their providers say about them.
//!
//! The account's secrets live only where its CLI puts them, inside its own
//! home under the data directory of this Windows user. Cortex never copies a
//! credential from one home to another, never touches the default login, and
//! keeps no secret in its own records, logs or errors.
//!
//! Ported from ccswap (<https://github.com/errhythm/ccswap>, commit c05a841),
//! MIT License, see `third_party/ccswap/LICENSE`:
//! Copyright (c) 2026 Ehsanur Rahman Rhythm and ccswap contributors
//! Copyright (c) 2026 Onur Cetinkol (claude-swap, the project ccswap began from)

mod claude;
mod codex;
mod home;

pub use claude::ClaudeAccounts;
pub use codex::CodexAccounts;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::accounts::{AccountBook, AccountRepository};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::storage::{CORRUPT_RECORD, FileStorage};
use crate::supabase_auth::{agent, read_body};

/// Storage key of `accounts.json`.
pub const ACCOUNTS_RECORD: &str = "accounts";
const SCHEMA_VERSION: u32 = 1;
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// The variable that carries the CLI's path into the sign-in window.
const SIGN_IN_VARIABLE: &str = "CORTEX_SIGN_IN";

/// The accounts kept in `accounts.json` of a directory. It holds no secret.
pub struct FileAccountRepository {
    storage: FileStorage,
}

impl FileAccountRepository {
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir, filesystem),
        }
    }
}

impl AccountRepository for FileAccountRepository {
    fn load(&self, correlation_id: &CorrelationId) -> Result<AccountBook, CortexError> {
        match self
            .storage
            .read_record(ACCOUNTS_RECORD, SCHEMA_VERSION, correlation_id)?
        {
            None => Ok(AccountBook::default()),
            Some(fields) => serde_json::from_value(fields).map_err(|error| {
                CortexError::new(
                    CORRUPT_RECORD,
                    ErrorCategory::Integration,
                    format!(
                        "{} is not a list of accounts: {error}",
                        self.storage.record_path(ACCOUNTS_RECORD).display()
                    ),
                    correlation_id,
                )
                .with_remediation("Fix the file by hand, or move it aside to start without it.")
            }),
        }
    }

    fn save(&self, book: &AccountBook, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let fields = serde_json::to_value(book).map_err(|error| {
            CortexError::new(
                "storage.invalid_record",
                ErrorCategory::Internal,
                format!("The accounts cannot be stored: {error}"),
                correlation_id,
            )
        })?;
        self.storage
            .write_record(ACCOUNTS_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// An answer of a provider's endpoint.
#[derive(Debug, Clone, Default)]
pub struct HttpAnswer {
    pub status: u16,
    pub body: String,
    pub retry_after_seconds: Option<u32>,
}

/// The two requests the account drivers make. `Err` is why no answer came; it
/// never holds a header or a body.
pub trait AccountHttp: Send + Sync {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpAnswer, String>;

    fn post_json(&self, url: &str, body: &Value) -> Result<HttpAnswer, String>;
}

/// The requests over HTTPS, following no redirect.
pub struct HttpsAccounts {
    agent: ureq::Agent,
}

impl Default for HttpsAccounts {
    fn default() -> Self {
        Self {
            agent: agent(HTTP_TIMEOUT),
        }
    }
}

const CLIENT_NAME: &str = concat!("cortex/", env!("CARGO_PKG_VERSION"));

impl AccountHttp for HttpsAccounts {
    fn get(&self, url: &str, headers: &[(&str, &str)]) -> Result<HttpAnswer, String> {
        let mut request = self.agent.get(url).set("User-Agent", CLIENT_NAME);
        for (name, value) in headers {
            request = request.set(name, value);
        }
        answer(request.call())
    }

    fn post_json(&self, url: &str, body: &Value) -> Result<HttpAnswer, String> {
        answer(
            self.agent
                .post(url)
                .set("User-Agent", CLIENT_NAME)
                .send_json(body),
        )
    }
}

fn answer(sent: Result<ureq::Response, ureq::Error>) -> Result<HttpAnswer, String> {
    let response = match sent {
        Ok(response) | Err(ureq::Error::Status(_, response)) => response,
        Err(ureq::Error::Transport(transport)) => return Err(transport.kind().to_string()),
    };
    let status = response.status();
    let retry_after_seconds = response
        .header("retry-after")
        .and_then(|value| value.trim().parse().ok());
    Ok(HttpAnswer {
        status,
        body: read_body(response).unwrap_or_default(),
        retry_after_seconds,
    })
}

/// Opens a window where the person completes a CLI's own sign-in.
pub trait SignInWindow: Send + Sync {
    /// Runs `executable` with `args` (constants of this module) in a new
    /// console, with `environment` set; an empty value removes the variable.
    fn open(
        &self,
        executable: &Path,
        args: &[&str],
        environment: &[(String, String)],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// A Windows console of its own, which stays open to show how the sign-in went.
pub struct ConsoleWindow;

impl SignInWindow for ConsoleWindow {
    fn open(
        &self,
        executable: &Path,
        args: &[&str],
        environment: &[(String, String)],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        open_console(executable, args, environment).map_err(|error| {
            CortexError::new(
                "accounts.sign_in_not_opened",
                ErrorCategory::Integration,
                "Could not open the sign-in window",
                correlation_id,
            )
            .with_remediation("Check that the CLI is installed, then try signing in again.")
            .with_cause(error)
        })
    }
}

#[cfg(windows)]
fn open_console(
    executable: &Path,
    args: &[&str],
    environment: &[(String, String)],
) -> std::io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let cmd = crate::windows_cmd::system_cmd()?;
    // The path goes in a variable only the inner `cmd.exe` expands, after it
    // has parsed the line (`/v:on`), so no character of it is interpreted.
    let line = format!(
        "/d /v:off /s /c \"start \"Cortex sign-in\" \"{}\" /d /v:on /s /k \"\"!{SIGN_IN_VARIABLE}!\" {}\"\"",
        cmd.display(),
        args.join(" "),
    );
    let mut command = Command::new(&cmd);
    command
        .raw_arg(line)
        .env(SIGN_IN_VARIABLE, executable)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW);
    for (name, value) in environment {
        if value.is_empty() {
            command.env_remove(name);
        } else {
            command.env(name, value);
        }
    }
    command.spawn().map(drop)
}

#[cfg(not(windows))]
fn open_console(_: &Path, _: &[&str], _: &[(String, String)]) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "the sign-in window is a Windows console",
    ))
}

/// A variable of Cortex's own environment.
pub type Variables = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What the drivers need from the machine.
#[derive(Clone)]
pub struct AccountMachine {
    /// Where the account homes live. Nothing outside it is ever removed.
    pub root: PathBuf,
    pub user_home: PathBuf,
    pub variables: Variables,
    pub filesystem: Arc<dyn FilesystemPort>,
    pub window: Arc<dyn SignInWindow>,
}

impl AccountMachine {
    fn variable(&self, name: &str) -> Option<String> {
        (self.variables)(name).filter(|value| !value.trim().is_empty())
    }

    /// The CLI's own config home: what `variable` names, else `directory` in
    /// the person's home.
    fn default_home(&self, variable: &str, directory: &str) -> PathBuf {
        self.variable(variable)
            .map_or_else(|| self.user_home.join(directory), PathBuf::from)
    }

    /// `home_variable` naming `home`, and blank every variable of `overrides`
    /// Cortex itself has, which would sign the session in as someone else.
    fn environment(
        &self,
        home_variable: &str,
        home: &Path,
        overrides: &[&str],
    ) -> Vec<(String, String)> {
        let mut environment = vec![(home_variable.to_owned(), home.display().to_string())];
        environment.extend(
            overrides
                .iter()
                .filter(|name| self.variable(name).is_some())
                .map(|name| ((*name).to_owned(), String::new())),
        );
        environment
    }

    /// The JSON object of `path`; `Ok(None)` when there is no file, `Err` when
    /// it cannot be read as one (perhaps half written).
    fn document(&self, path: &Path, correlation_id: &CorrelationId) -> Result<Option<Value>, ()> {
        match self.filesystem.read_file(path, correlation_id) {
            Ok(None) => Ok(None),
            Ok(Some(bytes)) => serde_json::from_slice::<Value>(&bytes)
                .ok()
                .filter(Value::is_object)
                .map(Some)
                .ok_or(()),
            Err(_) => Err(()),
        }
    }
}

/// A hash that tells two sign-ins apart without keeping either.
fn fingerprint(secret: &str) -> String {
    Sha256::digest(secret.as_bytes())
        .iter()
        .take(12)
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod testing;

#[cfg(test)]
mod tests {
    use cortex_domain::accounts::{Account, Block};
    use cortex_domain::time::Timestamp;

    use super::testing::cid;
    use super::*;
    use crate::filesystem::LocalFilesystem;

    #[test]
    fn the_accounts_survive_a_restart_and_hold_no_secret() {
        let dir = tempfile::tempdir().unwrap();
        let repository =
            || FileAccountRepository::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        assert_eq!(repository().load(&cid()).unwrap(), AccountBook::default());
        let mut book = AccountBook::default();
        book.accounts.push(Account {
            account_id: "work".to_owned(),
            runtime_id: "codex".to_owned(),
            label: "Work".to_owned(),
            home: Some(dir.path().join("accounts/codex/work")),
            enabled: false,
            created_at: Timestamp::from_unix_millis(5),
        });
        book.current.insert("codex".to_owned(), "work".to_owned());
        book.blocked.insert(
            "work".to_owned(),
            Block::Limit {
                until: Timestamp::from_unix_millis(9),
            },
        );
        repository().save(&book, &cid()).unwrap();

        assert_eq!(repository().load(&cid()).unwrap(), book);
        let text = std::fs::read_to_string(dir.path().join("accounts.json")).unwrap();
        assert!(!text.to_lowercase().contains("token"), "{text}");
    }

    #[test]
    fn a_damaged_record_is_an_error_and_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("accounts.json");
        std::fs::write(&path, r#"{"schema_version":1,"accounts":7}"#).unwrap();
        let repository =
            FileAccountRepository::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));

        assert_eq!(repository.load(&cid()).unwrap_err().code(), CORRUPT_RECORD);
        assert!(path.exists());
    }

    /// Opens a real console window for a moment: run by hand with
    /// `cargo test -p cortex-infrastructure sign_in_window -- --ignored`.
    #[test]
    #[ignore = "opens a console window"]
    #[cfg(windows)]
    fn the_sign_in_window_runs_the_cli_with_the_account_home() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("a & (b) c");
        std::fs::create_dir_all(&folder).unwrap();
        let script = folder.join("cli.cmd");
        let marker = dir.path().join("marker.txt");
        std::fs::write(
            &script,
            format!(
                "@echo off\r\n>\"{}\" echo %1 %2 [%CLAUDE_CONFIG_DIR%] [%CORTEX_TEST_KEY%]\r\nexit\r\n",
                marker.display()
            ),
        )
        .unwrap();

        ConsoleWindow
            .open(
                &script,
                &["auth", "login"],
                &[
                    ("CLAUDE_CONFIG_DIR".to_owned(), "C:\\home of it".to_owned()),
                    ("CORTEX_TEST_KEY".to_owned(), String::new()),
                ],
                &cid(),
            )
            .unwrap();

        let started = std::time::Instant::now();
        while !marker.exists() && started.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(50));
        }
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(
            std::fs::read_to_string(&marker).unwrap().trim(),
            "auth login [C:\\home of it] []"
        );
    }
}
