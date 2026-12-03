//! Codex accounts. An account is a `CODEX_HOME` that `codex login` signed in
//! to, with its credential in a file of that home; the default account is
//! `~/.codex`. Quota comes from Codex's own app-server, run in the account's
//! home, so Cortex never renews or sends a Codex token itself.
//!
//! Ported from ccswap (<https://github.com/errhythm/ccswap>, commit c05a841):
//! `codex_session.py` (what a profile shares, which variables override a
//! login, the file credential store) and `codex.py` (reading the identity from
//! the ID token). MIT License, see `third_party/ccswap/LICENSE`:
//! Copyright (c) 2026 Ehsanur Rahman Rhythm and ccswap contributors
//! Copyright (c) 2026 Onur Cetinkol (claude-swap, the project ccswap began from)

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::accounts::{
    AccountDriver, AccountProbe, AuthState, QuotaFailure, QuotaFailureKind,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::setup::CommandPort;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::UsageReading;
use serde_json::Value;

use super::{AccountMachine, fingerprint, home};
use crate::supabase_auth::base64url_decode;
use crate::usage::CodexUsage;

const RUNTIME_ID: &str = "codex";
const AUTH_FILE: &str = "auth.json";
const CONFIG_FILE: &str = "config.toml";
/// The setting that keeps the credential in the home instead of the system
/// keyring, which every account would share.
const STORE_SETTING: &str = "cli_auth_credentials_store";
/// Variables that would sign a session in as someone else than its account, or
/// send it somewhere else.
const OVERRIDES: [&str; 4] = [
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "CODEX_API_KEY",
    "CODEX_ACCESS_TOKEN",
];
const SHARED_FILES: [&str; 2] = ["AGENTS.md", "AGENTS.override.md"];
const SHARED_DIRECTORIES: [&str; 2] = ["rules", "prompts"];
const SKILLS: &str = "skills";
/// Codex's own skills, which each home installs for itself.
const SYSTEM_SKILLS: &str = ".system";

pub struct CodexAccounts {
    runtime: Arc<dyn AgentRuntime>,
    usage: CodexUsage,
    machine: AccountMachine,
}

impl CodexAccounts {
    /// `runtime` is Codex's adapter, which says where its executable is.
    pub fn new(
        runtime: Arc<dyn AgentRuntime>,
        commands: Arc<dyn CommandPort>,
        machine: AccountMachine,
    ) -> Self {
        Self {
            usage: CodexUsage::new(Arc::clone(&runtime), commands),
            runtime,
            machine,
        }
    }

    fn default_directory(&self) -> PathBuf {
        self.machine.default_home("CODEX_HOME", ".codex")
    }

    /// Each of the person's skills, linked one by one.
    fn share_skills(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let Ok(entries) = fs::read_dir(self.default_directory().join(SKILLS)) else {
            return Ok(());
        };
        let destination = home.join(SKILLS);
        self.machine
            .filesystem
            .create_dir_all(&destination, correlation_id)?;
        for entry in entries.flatten() {
            if !entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(SYSTEM_SKILLS)
            {
                home::share_directory(
                    &entry.path(),
                    &destination.join(entry.file_name()),
                    correlation_id,
                )?;
            }
        }
        Ok(())
    }
}

impl AccountDriver for CodexAccounts {
    fn runtime_id(&self) -> &str {
        RUNTIME_ID
    }

    fn prepare_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.machine
            .filesystem
            .create_dir_all(home, correlation_id)?;
        let source = self.default_directory();
        let config = home.join(CONFIG_FILE);
        home::share_file(
            &source.join(CONFIG_FILE),
            &config,
            account_config,
            correlation_id,
        )?;
        if !config.exists() {
            fs::write(&config, account_config(String::new()))
                .map_err(|error| home::failed("write", &config, error, correlation_id))?;
        }
        for name in SHARED_FILES {
            home::share_file(
                &source.join(name),
                &home.join(name),
                |text| text,
                correlation_id,
            )?;
        }
        for name in SHARED_DIRECTORIES {
            home::share_directory(&source.join(name), &home.join(name), correlation_id)?;
        }
        self.share_skills(home, correlation_id)
    }

    fn launch_environment(&self, home: &Path) -> Vec<(String, String)> {
        self.machine.environment("CODEX_HOME", home, &OVERRIDES)
    }

    fn probe(
        &self,
        home: Option<&Path>,
        _now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> AccountProbe {
        let path = home
            .map_or_else(|| self.default_directory(), Path::to_path_buf)
            .join(AUTH_FILE);
        let document = match self.machine.document(&path, correlation_id) {
            Ok(Some(document)) => document,
            Ok(None) if home.is_some() => return AccountProbe::of(AuthState::SignedOut),
            // The default login may use the keyring.
            Ok(None) | Err(()) => return AccountProbe::of(AuthState::Unknown),
        };
        let tokens = &document["tokens"];
        if text(&tokens["access_token"]).is_none() {
            return AccountProbe::of(if text(&document["OPENAI_API_KEY"]).is_some() {
                AuthState::ApiKey
            } else {
                AuthState::SignedOut
            });
        }
        let claims: Value = text(&tokens["id_token"])
            .and_then(|token| token.split('.').nth(1))
            .and_then(base64url_decode)
            .and_then(|payload| serde_json::from_slice(&payload).ok())
            .unwrap_or_default();
        AccountProbe {
            auth: AuthState::SignedIn,
            email: text(&claims["email"]).map(str::to_owned),
            plan: text(&claims["https://api.openai.com/auth"]["chatgpt_plan_type"])
                .map(str::to_owned),
            fingerprint: text(&tokens["refresh_token"]).map(fingerprint),
        }
    }

    fn quota(
        &self,
        home: Option<&Path>,
        _may_refresh: bool,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, QuotaFailure> {
        let environment = home.map_or_else(Vec::new, |home| self.launch_environment(home));
        self.usage
            .read_in(&environment, now, correlation_id)
            .map_err(|unavailable| {
                // The reader offers `codex login` only when the sign-in is why.
                let kind = if unavailable.command.is_some() {
                    QuotaFailureKind::LoginRequired
                } else {
                    QuotaFailureKind::Unavailable
                };
                QuotaFailure::new(kind, unavailable.reason)
            })
    }

    fn login(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.prepare_home(home, correlation_id)?;
        let executable = self
            .runtime
            .health(correlation_id)?
            .executable
            .ok_or_else(|| {
                CortexError::new(
                    "accounts.cli_missing",
                    ErrorCategory::Integration,
                    "Codex was not found",
                    correlation_id,
                )
                .with_remediation("Install Codex, then sign the account in.")
            })?;
        self.machine.window.open(
            &executable,
            &["login"],
            &self.launch_environment(home),
            correlation_id,
        )
    }

    fn remove_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        home::remove(&self.machine.root, home, correlation_id)
    }
}

/// The default configuration as an account gets it: with the file credential
/// store set first, where TOML reads it as a top-level key.
fn account_config(config: String) -> String {
    let kept: String = config
        .lines()
        .filter(|line| !line.trim_start().starts_with(STORE_SETTING))
        .flat_map(|line| [line, "\n"])
        .collect();
    format!("{STORE_SETTING} = \"file\"\n{kept}")
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use cortex_domain::setup::CommandOutcome;

    use super::super::testing::{World, cid, now};
    use super::*;

    /// `{"email":"dev@example.com","https://api.openai.com/auth":{"chatgpt_plan_type":"plus"}}`
    const CLAIMS: &str = "eyJlbWFpbCI6ImRldkBleGFtcGxlLmNvbSIsImh0dHBzOi8vYXBpLm9wZW5haS5jb20vYXV0aCI6eyJjaGF0Z3B0X3BsYW5fdHlwZSI6InBsdXMifX0";

    fn accounts(world: &World) -> CodexAccounts {
        CodexAccounts::new(
            world.runtime("codex"),
            world.commands.clone(),
            world.machine(),
        )
    }

    fn signed_in(home: &Path) {
        fs::create_dir_all(home).unwrap();
        fs::write(
            home.join(AUTH_FILE),
            format!(
                r#"{{"tokens":{{"access_token":"a","refresh_token":"r","id_token":"h.{CLAIMS}.s"}}}}"#
            ),
        )
        .unwrap();
    }

    #[test]
    fn a_home_shares_settings_and_skills_but_never_the_credential() {
        let world = World::new();
        let default = world.user_home().join(".codex");
        signed_in(&default);
        fs::write(
            default.join(CONFIG_FILE),
            "cli_auth_credentials_store = \"keyring\"\nmodel = \"gpt-5\"\n[projects.x]\ny = 1\n",
        )
        .unwrap();
        fs::write(default.join("AGENTS.md"), "be brief").unwrap();
        fs::create_dir_all(default.join("skills/mine")).unwrap();
        fs::create_dir_all(default.join("skills/.system")).unwrap();
        let home = world.root().join("codex/work");
        let accounts = accounts(&world);

        accounts.prepare_home(&home, &cid()).unwrap();

        assert_eq!(
            fs::read_to_string(home.join(CONFIG_FILE)).unwrap(),
            "cli_auth_credentials_store = \"file\"\nmodel = \"gpt-5\"\n[projects.x]\ny = 1\n"
        );
        assert_eq!(
            fs::read_to_string(home.join("AGENTS.md")).unwrap(),
            "be brief"
        );
        assert!(home.join("skills/mine").is_dir());
        assert!(!home.join("skills/.system").exists());
        assert!(!home.join(AUTH_FILE).exists());
        accounts.remove_home(&home, &cid()).unwrap();
        assert!(default.join("skills/mine").is_dir() && default.join(AUTH_FILE).exists());
    }

    #[test]
    fn a_session_gets_the_home_and_loses_the_keys_cortex_has() {
        let world = World::new();
        world.set_variable("OPENAI_API_KEY", "sk-test");
        let home = world.root().join("codex/work");

        assert_eq!(
            accounts(&world).launch_environment(&home),
            [
                ("CODEX_HOME".to_owned(), home.display().to_string()),
                ("OPENAI_API_KEY".to_owned(), String::new()),
            ]
        );
    }

    #[test]
    fn the_probe_names_who_is_signed_in_without_the_secret() {
        let world = World::new();
        let home = world.root().join("codex/work");
        let accounts = accounts(&world);
        assert_eq!(
            accounts.probe(Some(&home), now(), &cid()).auth,
            AuthState::SignedOut
        );
        assert_eq!(accounts.probe(None, now(), &cid()).auth, AuthState::Unknown);
        signed_in(&home);

        let probe = accounts.probe(Some(&home), now(), &cid());

        assert_eq!(probe.auth, AuthState::SignedIn);
        assert_eq!(probe.email.as_deref(), Some("dev@example.com"));
        assert_eq!(probe.plan.as_deref(), Some("plus"));
        assert_ne!(probe.fingerprint.as_deref(), Some("r"));
    }

    #[test]
    fn quota_is_asked_of_codex_in_the_account_home() {
        let world = World::new();
        world.commands.respond(|spec| {
            let used = if spec.environment.iter().any(|(name, _)| name == "CODEX_HOME") {
                70
            } else {
                10
            };
            (
                Vec::new(),
                Ok(CommandOutcome {
                    stdout: format!(
                        r#"{{"id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":{used},"windowDurationMins":300,"resetsAt":1800003600}}}}}}}}"#
                    ),
                    ..CommandOutcome::default()
                }),
            )
        });
        let home = world.root().join("codex/work");
        let accounts = accounts(&world);

        let managed = accounts.quota(Some(&home), false, now(), &cid()).unwrap();
        let default = accounts.quota(None, false, now(), &cid()).unwrap();

        assert_eq!(managed.windows[0].used_percent(), 70.0);
        assert_eq!(default.windows[0].used_percent(), 10.0);
    }

    #[test]
    fn a_refused_sign_in_asks_for_a_new_one() {
        let world = World::new();
        world.commands.respond(|_| {
            (
                Vec::new(),
                Ok(CommandOutcome {
                    stdout: r#"{"id":2,"error":{"message":"authentication required"}}"#.to_owned(),
                    ..CommandOutcome::default()
                }),
            )
        });

        let failure = accounts(&world)
            .quota(None, false, now(), &cid())
            .unwrap_err();

        assert_eq!(failure.kind, QuotaFailureKind::LoginRequired);
    }

    #[test]
    fn signing_in_runs_codex_login_in_the_account_home() {
        let world = World::new();
        let home = world.root().join("codex/work");

        accounts(&world).login(&home, &cid()).unwrap();

        let opened = world.window.opened();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].args, ["login"]);
        assert_eq!(opened[0].environment[0].1, home.display().to_string());
        assert!(home.join(CONFIG_FILE).exists());
    }
}
