//! Claude Code accounts. An account is a `CLAUDE_CONFIG_DIR` that
//! `claude auth login` signed in to; the default account is `~/.claude`.
//!
//! Ported from ccswap (<https://github.com/errhythm/ccswap>, commit c05a841):
//! `oauth.py` (usage endpoint and its parsing, token renewal and its error
//! verdicts, expiry margin) and `session.py` (what a profile shares, which
//! variables override a login, never renewing a default or live sign-in).
//! MIT License, see `third_party/ccswap/LICENSE`:
//! Copyright (c) 2026 Ehsanur Rahman Rhythm and ccswap contributors
//! Copyright (c) 2026 Onur Cetinkol (claude-swap, the project ccswap began from)

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::accounts::{
    AccountDriver, AccountProbe, AuthState, QuotaFailure, QuotaFailureKind,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{UsageReading, UsageWindow};
use serde_json::{Map, Value, json};

use super::{AccountHttp, AccountMachine, HttpAnswer, fingerprint, home};

const RUNTIME_ID: &str = "claude-code";
const TOKEN_URL: &str = "https://platform.claude.com/v1/oauth/token";
const USAGE_URL: &str = "https://api.anthropic.com/api/oauth/usage";
/// Claude Code's own public OAuth client, whose grants these are.
const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
const OAUTH_BETA: &str = "oauth-2025-04-20";
/// A token this close to its end counts as ended.
const EXPIRY_MARGIN_MS: i64 = 5 * 60 * 1000;
const CREDENTIALS_FILE: &str = ".credentials.json";
const STATE_FILE: &str = ".claude.json";
const SETTINGS_FILE: &str = "settings.json";
/// Variables that would sign a session in as someone else than its account.
const OVERRIDES: [&str; 5] = [
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN_FILE_DESCRIPTOR",
    "CLAUDE_CODE_API_KEY_FILE_DESCRIPTOR",
];
const SHARED_FILES: [&str; 2] = ["keybindings.json", "CLAUDE.md"];
const SHARED_DIRECTORIES: [&str; 4] = ["skills", "commands", "agents", "rules"];

const NOT_SIGNED_IN: &str = "This account is not signed in";
const SIGN_IN_REFUSED: &str = "Anthropic refused this sign-in: sign the account in again";
const TOKEN_ENDED: &str = "The access token ran out; Claude Code renews it on its next session";

pub struct ClaudeAccounts {
    runtime: Arc<dyn AgentRuntime>,
    machine: AccountMachine,
    http: Arc<dyn AccountHttp>,
    /// One renewal at a time: the refresh token is spent by whoever uses it
    /// first.
    renewal: Mutex<()>,
}

impl ClaudeAccounts {
    /// `runtime` is Claude Code's adapter, which says where its executable is.
    pub fn new(
        runtime: Arc<dyn AgentRuntime>,
        machine: AccountMachine,
        http: Arc<dyn AccountHttp>,
    ) -> Self {
        Self {
            runtime,
            machine,
            http,
            renewal: Mutex::new(()),
        }
    }

    fn default_directory(&self) -> PathBuf {
        self.machine.default_home("CLAUDE_CONFIG_DIR", ".claude")
    }

    /// Where Claude Code keeps who is signed in and its own state.
    fn state_file(&self, home: Option<&Path>) -> PathBuf {
        match home {
            Some(home) => home.join(STATE_FILE),
            None => self
                .machine
                .variable("CLAUDE_CONFIG_DIR")
                .map_or_else(|| self.machine.user_home.clone(), PathBuf::from)
                .join(STATE_FILE),
        }
    }

    fn credentials_file(&self, home: Option<&Path>) -> PathBuf {
        home.map_or_else(|| self.default_directory(), Path::to_path_buf)
            .join(CREDENTIALS_FILE)
    }

    /// Writes the account's own state file: onboarding done, and the MCP
    /// servers of the default login added to its own.
    fn seed_state(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let path = home.join(STATE_FILE);
        let default = self
            .machine
            .document(&self.state_file(None), correlation_id)
            .ok()
            .flatten()
            .unwrap_or_default();
        let before = match self.machine.document(&path, correlation_id) {
            Ok(found) => found,
            // Claude Code may be writing it: leave it.
            Err(()) => return Ok(()),
        };
        let mut state = before.clone().unwrap_or_else(|| {
            let mut fresh = json!({ "hasCompletedOnboarding": true });
            if let Some(theme) = default.get("theme") {
                fresh["theme"] = theme.clone();
            }
            fresh
        });
        // shortcut: a server removed from the default login stays in the
        // account; mirror removals too if that starts to confuse people.
        if let Some(servers) = default.get("mcpServers").and_then(Value::as_object) {
            let mut merged = state
                .get("mcpServers")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            merged.extend(servers.clone());
            if !merged.is_empty() {
                state["mcpServers"] = Value::Object(merged);
            }
        }
        if before.as_ref() == Some(&state) {
            return Ok(());
        }
        self.machine.filesystem.write_file_atomic(
            &path,
            state.to_string().as_bytes(),
            correlation_id,
        )
    }

    /// Renews the access token of an account home and stores it before anyone
    /// uses it. `refused` is a token the provider just turned down.
    fn renew(
        &self,
        path: &Path,
        refused: Option<&str>,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<String, QuotaFailure> {
        let _one = self.renewal.lock().unwrap_or_else(PoisonError::into_inner);
        let before = self.read_credentials(path, correlation_id)?;
        let oauth = &before["claudeAiOauth"];
        // Someone else renewed it while this waited.
        if let Some(access) = text(&oauth["accessToken"])
            && Some(access) != refused
            && !ended(oauth, now)
        {
            return Ok(access.to_owned());
        }
        let Some(refresh) = text(&oauth["refreshToken"]) else {
            return Err(login_required(SIGN_IN_REFUSED));
        };
        let answer = self
            .http
            .post_json(
                TOKEN_URL,
                &json!({
                    "grant_type": "refresh_token",
                    "refresh_token": refresh,
                    "client_id": CLIENT_ID,
                }),
            )
            .map_err(|reason| {
                unavailable(format!("Could not reach Anthropic to renew: {reason}"))
            })?;
        if !(200..300).contains(&answer.status) {
            return Err(refusal_of_renewal(&answer));
        }
        let granted: Value = serde_json::from_str(&answer.body).unwrap_or_default();
        let (Some(access), Some(lifetime)) = (
            text(&granted["access_token"]),
            granted["expires_in"]
                .as_i64()
                .filter(|seconds| *seconds > 0),
        ) else {
            return Err(unavailable("Anthropic answered the renewal unreadably"));
        };

        // The person may have signed in again meanwhile: that sign-in wins.
        let mut stored = self.read_credentials(path, correlation_id)?;
        if text(&stored["claudeAiOauth"]["refreshToken"]) != Some(refresh) {
            return text(&stored["claudeAiOauth"]["accessToken"])
                .map(str::to_owned)
                .ok_or_else(|| login_required(NOT_SIGNED_IN));
        }
        let Some(oauth) = stored["claudeAiOauth"].as_object_mut() else {
            return Err(login_required(NOT_SIGNED_IN));
        };
        oauth.insert("accessToken".to_owned(), Value::from(access));
        oauth.insert(
            "expiresAt".to_owned(),
            Value::from(
                now.as_unix_millis()
                    .saturating_add(lifetime.saturating_mul(1000)),
            ),
        );
        if let Some(rotated) = text(&granted["refresh_token"]) {
            oauth.insert("refreshToken".to_owned(), Value::from(rotated));
        }
        if let Some(scope) = text(&granted["scope"]) {
            oauth.insert(
                "scopes".to_owned(),
                scope.split_whitespace().collect::<Vec<_>>().into(),
            );
        }
        self.machine
            .filesystem
            .write_file_atomic(path, stored.to_string().as_bytes(), correlation_id)
            .map_err(|_| {
                unavailable(
                    "The renewed sign-in could not be saved: sign the account in again if it fails",
                )
            })?;
        Ok(access.to_owned())
    }

    fn read_credentials(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Value, QuotaFailure> {
        match self.machine.document(path, correlation_id) {
            Ok(Some(document)) => Ok(document),
            Ok(None) => Err(login_required(NOT_SIGNED_IN)),
            Err(()) => Err(unavailable(
                "The credential file could not be read just now",
            )),
        }
    }
}

impl AccountDriver for ClaudeAccounts {
    fn runtime_id(&self) -> &str {
        RUNTIME_ID
    }

    fn prepare_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.machine
            .filesystem
            .create_dir_all(home, correlation_id)?;
        let source = self.default_directory();
        home::share_file(
            &source.join(SETTINGS_FILE),
            &home.join(SETTINGS_FILE),
            account_settings,
            correlation_id,
        )?;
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
        self.seed_state(home, correlation_id)
    }

    fn launch_environment(&self, home: &Path) -> Vec<(String, String)> {
        self.machine
            .environment("CLAUDE_CONFIG_DIR", home, &OVERRIDES)
    }

    fn probe(
        &self,
        home: Option<&Path>,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> AccountProbe {
        if home.is_none() && self.machine.variable("ANTHROPIC_API_KEY").is_some() {
            return AccountProbe::of(AuthState::ApiKey);
        }
        let email = self
            .machine
            .document(&self.state_file(home), correlation_id)
            .ok()
            .flatten()
            .and_then(|state| text(&state["oauthAccount"]["emailAddress"]).map(str::to_owned));
        let document = match self
            .machine
            .document(&self.credentials_file(home), correlation_id)
        {
            Ok(Some(document)) => document,
            // The default login may keep its credential elsewhere.
            Ok(None) if home.is_some() => return AccountProbe::of(AuthState::SignedOut),
            Ok(None) | Err(()) => {
                return AccountProbe {
                    email,
                    ..AccountProbe::of(AuthState::Unknown)
                };
            }
        };
        let oauth = &document["claudeAiOauth"];
        let refresh = text(&oauth["refreshToken"]);
        let auth = match text(&oauth["accessToken"]) {
            None if home.is_some() => AuthState::SignedOut,
            None => AuthState::Unknown,
            Some(_) if !ended(oauth, now) => AuthState::SignedIn,
            Some(_) if refresh.is_some() => AuthState::Expired,
            Some(_) => AuthState::LoginRequired,
        };
        AccountProbe {
            auth,
            email,
            plan: text(&oauth["subscriptionType"]).map(str::to_owned),
            fingerprint: refresh.map(fingerprint),
        }
    }

    fn quota(
        &self,
        home: Option<&Path>,
        may_refresh: bool,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, QuotaFailure> {
        let path = self.credentials_file(home);
        if home.is_none() && self.machine.variable("ANTHROPIC_API_KEY").is_some() {
            return Err(unavailable("An API key has no subscription limits"));
        }
        let document = match self.machine.document(&path, correlation_id) {
            Ok(None) if home.is_none() => {
                return Err(unavailable("Claude Code keeps no credential file here"));
            }
            _ => self.read_credentials(&path, correlation_id)?,
        };
        let oauth = &document["claudeAiOauth"];
        let Some(access) = text(&oauth["accessToken"]) else {
            return Err(login_required(NOT_SIGNED_IN));
        };
        // The default login is Claude Code's to renew.
        let may_renew = may_refresh && home.is_some();
        let mut access = access.to_owned();
        let mut renewed = false;
        if ended(oauth, now) {
            if !may_renew {
                return Err(QuotaFailure::new(QuotaFailureKind::Expired, TOKEN_ENDED));
            }
            access = self.renew(&path, None, now, correlation_id)?;
            renewed = true;
        }
        loop {
            let authorization = format!("Bearer {access}");
            let answer = self
                .http
                .get(
                    USAGE_URL,
                    &[
                        ("Authorization", &authorization),
                        ("anthropic-beta", OAUTH_BETA),
                    ],
                )
                .map_err(|reason| unavailable(format!("Could not reach Anthropic: {reason}")))?;
            return match answer.status {
                200..=299 => parse_usage(
                    &answer.body,
                    text(&oauth["subscriptionType"]).map(str::to_owned),
                    now,
                ),
                401 if may_renew && !renewed => {
                    access = self.renew(&path, Some(&access), now, correlation_id)?;
                    renewed = true;
                    continue;
                }
                401 => Err(QuotaFailure::new(
                    QuotaFailureKind::Expired,
                    "Anthropic turned the access token down",
                )),
                403 if organization_refuses(&answer.body) => Err(unavailable(
                    "This organization does not allow reading usage with this sign-in",
                )),
                429 => Err(rate_limited(&answer)),
                status => Err(unavailable(format!("The usage service answered {status}"))),
            };
        }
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
                    "Claude Code was not found",
                    correlation_id,
                )
                .with_remediation("Install Claude Code, then sign the account in.")
            })?;
        self.machine.window.open(
            &executable,
            &["auth", "login"],
            &self.launch_environment(home),
            correlation_id,
        )
    }

    fn remove_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        home::remove(&self.machine.root, home, correlation_id)
    }
}

/// The default settings as an account gets them: without the status line
/// Cortex reads the default login's usage from, and without anything that
/// would sign the account's sessions in as someone else.
fn account_settings(settings: String) -> String {
    let Ok(mut value) = serde_json::from_str::<Map<String, Value>>(&settings) else {
        return settings;
    };
    value.remove("statusLine");
    value.remove("apiKeyHelper");
    if let Some(environment) = value.get_mut("env").and_then(Value::as_object_mut) {
        environment.retain(|name, _| !OVERRIDES.contains(&name.as_str()));
    }
    serde_json::to_string_pretty(&value).unwrap_or(settings)
}

fn text(value: &Value) -> Option<&str> {
    value.as_str().filter(|text| !text.is_empty())
}

fn ended(oauth: &Value, now: Timestamp) -> bool {
    oauth["expiresAt"]
        .as_f64()
        .is_some_and(|at| now.as_unix_millis().saturating_add(EXPIRY_MARGIN_MS) >= at as i64)
}

fn login_required(message: impl Into<String>) -> QuotaFailure {
    QuotaFailure::new(QuotaFailureKind::LoginRequired, message)
}

fn unavailable(message: impl Into<String>) -> QuotaFailure {
    QuotaFailure::new(QuotaFailureKind::Unavailable, message)
}

fn rate_limited(answer: &HttpAnswer) -> QuotaFailure {
    QuotaFailure {
        retry_after_seconds: answer.retry_after_seconds,
        ..QuotaFailure::new(
            QuotaFailureKind::RateLimited,
            "Anthropic asks to be asked later",
        )
    }
}

/// The verdict of a refused renewal. Only the server naming the grant as bad
/// ends a sign-in; anything ambiguous is tried again later.
fn refusal_of_renewal(answer: &HttpAnswer) -> QuotaFailure {
    let error = serde_json::from_str::<Value>(&answer.body)
        .ok()
        .and_then(|body| body["error"].as_str().map(str::to_owned));
    match (answer.status, error.as_deref()) {
        (400 | 401 | 403, Some("invalid_grant")) => login_required(SIGN_IN_REFUSED),
        (400 | 401 | 403, Some("invalid_client")) => {
            unavailable("Anthropic refused the Claude Code client: update Cortex")
        }
        (429, _) => rate_limited(answer),
        (status, _) => unavailable(format!("Renewing the sign-in answered {status}")),
    }
}

fn organization_refuses(body: &str) -> bool {
    serde_json::from_str::<Value>(body).is_ok_and(|body| {
        body["error"]["details"]["error_code"] == "oauth_not_allowed_for_organization"
    })
}

/// The reading in the usage endpoint's answer. A window the account does not
/// have is absent or `null`; one with `utilization: null` says nothing; any
/// other shape fails the whole read, so half a reading never passes as whole.
fn parse_usage(
    body: &str,
    plan: Option<String>,
    now: Timestamp,
) -> Result<UsageReading, QuotaFailure> {
    let unreadable = || unavailable("The usage answer could not be read");
    let data: Map<String, Value> = serde_json::from_str(body).map_err(|_| unreadable())?;
    let reset = |value: &Value| value.as_str().and_then(Timestamp::parse_rfc3339);
    let mut windows = Vec::new();
    for (key, minutes) in [("five_hour", 300), ("seven_day", 10_080)] {
        let window = match data.get(key) {
            None | Some(Value::Null) => continue,
            Some(Value::Object(window)) if window.is_empty() => continue,
            Some(Value::Object(window)) => window,
            Some(_) => return Err(unreadable()),
        };
        match window.get("utilization") {
            Some(Value::Null) => {}
            Some(value) => {
                let used = value
                    .as_f64()
                    .filter(|used| *used >= 0.0)
                    .ok_or_else(unreadable)?;
                let resets_at = window.get("resets_at").and_then(reset);
                windows.extend(UsageWindow::new(used.min(100.0), Some(minutes), resets_at));
            }
            None => return Err(unreadable()),
        }
    }
    // Weekly limits of one model, which do not gate the account.
    for limit in data
        .get("limits")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let (Some(model), Some(used)) = (
            text(&limit["scope"]["model"]["display_name"]),
            limit["percent"].as_f64().filter(|used| *used >= 0.0),
        ) {
            windows.extend(UsageWindow::named(
                model,
                used.min(100.0),
                None,
                reset(&limit["resets_at"]),
            ));
        }
    }
    if windows.is_empty() {
        return Err(unavailable("Anthropic reports no limits for this account"));
    }
    Ok(UsageReading {
        windows,
        amounts: Vec::new(),
        plan,
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: now,
    })
}

#[cfg(test)]
mod tests;
