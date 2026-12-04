//! Cursor account usage from the authenticated DashboardService used by Cursor Agent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::secret::Secret;
use cortex_domain::setup::{CommandPort, CommandSpec};
use cortex_domain::time::Timestamp;
use cortex_domain::usage::{UsageReading, UsageSource, UsageUnavailable, UsageWindow};
use serde_json::Value;

const ENDPOINT: &str = "https://api2.cursor.sh/aiserver.v1.DashboardService/GetCurrentPeriodUsage";
const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(20);

pub struct CursorUsage {
    runtime: Arc<dyn AgentRuntime>,
    commands: Arc<dyn CommandPort>,
    filesystem: Arc<dyn FilesystemPort>,
    auth_path: PathBuf,
}

impl CursorUsage {
    pub fn new(
        runtime: Arc<dyn AgentRuntime>,
        commands: Arc<dyn CommandPort>,
        filesystem: Arc<dyn FilesystemPort>,
        user_home: Option<&Path>,
    ) -> Self {
        Self {
            runtime,
            commands,
            filesystem,
            auth_path: auth_path(user_home),
        }
    }

    fn refresh_cli_auth(&self, correlation_id: &CorrelationId) {
        let Ok(health) = self.runtime.health(correlation_id) else {
            return;
        };
        let Some(node) = health.executable else {
            return;
        };
        let Some(script) = node.parent().map(|parent| parent.join("index.js")) else {
            return;
        };
        let Some(script) = script.to_str() else {
            return;
        };
        let spec = CommandSpec::new(
            &node,
            &[script, "status", "--format", "json"],
            REFRESH_TIMEOUT,
        );
        let _ = self
            .commands
            .run(&spec, &mut |_| {}, &AtomicBool::new(false), correlation_id);
    }
}

impl UsageSource for CursorUsage {
    fn runtime_id(&self) -> &str {
        self.runtime.runtime_id().as_str()
    }

    fn display_name(&self) -> &str {
        "Cursor"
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
        // Cursor Agent owns token refresh. Its read-only status command refreshes an expired
        // access token without making a model request; Cortex then reads the resulting token.
        self.refresh_cli_auth(correlation_id);
        let bytes = self
            .filesystem
            .read_file(&self.auth_path, correlation_id)
            .map_err(|_| {
                UsageUnavailable::new(
                    "usage.auth_unreadable",
                    "Cursor authentication could not be read",
                )
            })?
            .ok_or_else(|| {
                UsageUnavailable::new(
                    "usage.not_authenticated",
                    "Sign in to Cursor Agent to read plan usage",
                )
            })?;
        let auth: Value = serde_json::from_slice(&bytes).map_err(|_| {
            UsageUnavailable::new(
                "usage.auth_unreadable",
                "Cursor authentication could not be read",
            )
        })?;
        let token = auth["accessToken"]
            .as_str()
            .filter(|token| !token.is_empty())
            .map(Secret::new)
            .ok_or_else(|| {
                UsageUnavailable::new(
                    "usage.not_authenticated",
                    "Sign in to Cursor Agent to read plan usage",
                )
            })?;
        let response = request_usage(&token)?;
        parse_usage(&response, now)
    }
}

fn auth_path(user_home: Option<&Path>) -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let app_data = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                user_home
                    .unwrap_or_else(|| Path::new("."))
                    .join("AppData")
                    .join("Roaming")
            });
        app_data.join("Cursor").join("auth.json")
    }
    #[cfg(target_os = "macos")]
    {
        user_home
            .unwrap_or_else(|| Path::new("."))
            .join(".cursor")
            .join("auth.json")
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| user_home.unwrap_or_else(|| Path::new(".")).join(".config"));
        config.join("cursor").join("auth.json")
    }
}

fn request_usage(token: &Secret) -> Result<Value, UsageUnavailable> {
    let tls = native_tls::TlsConnector::new().map_err(|_| {
        UsageUnavailable::new(
            "usage.network_unavailable",
            "Cursor usage service is unavailable",
        )
    })?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(NETWORK_TIMEOUT)
        .redirects(0)
        .tls_connector(Arc::new(tls))
        .build();
    let request = agent
        .post(ENDPOINT)
        .set("Authorization", &format!("Bearer {}", token.expose()))
        .set("Connect-Protocol-Version", "1")
        .set("Content-Type", "application/json");
    match request.send_string("{}") {
        Ok(response) => response.into_json().map_err(|_| {
            UsageUnavailable::new(
                "usage.response_unreadable",
                "Cursor returned an unreadable usage response",
            )
        }),
        Err(ureq::Error::Status(401, _)) => Err(UsageUnavailable::new(
            "usage.authentication_expired",
            "Cursor Agent authentication expired; sign in again in the CLI",
        )),
        Err(ureq::Error::Status(403, _)) => Err(UsageUnavailable::new(
            "usage.not_authorized",
            "Cursor did not authorize access to this account's usage",
        )),
        Err(ureq::Error::Status(429, _)) => Err(UsageUnavailable::new(
            "usage.rate_limited",
            "Cursor temporarily limited usage reads; Cortex will retry automatically",
        )),
        Err(ureq::Error::Status(_, _)) => Err(UsageUnavailable::new(
            "usage.service_failed",
            "Cursor usage service rejected the request",
        )),
        Err(ureq::Error::Transport(_)) => Err(UsageUnavailable::new(
            "usage.network_unavailable",
            "Cursor usage service could not be reached",
        )),
    }
}

fn parse_usage(response: &Value, now: Timestamp) -> Result<UsageReading, UsageUnavailable> {
    let start = integer(&response["billingCycleStart"]).map(Timestamp::from_unix_millis);
    let reset = integer(&response["billingCycleEnd"]).map(Timestamp::from_unix_millis);
    let duration = start.zip(reset).and_then(|(start, end)| {
        u32::try_from(end.as_unix_millis().checked_sub(start.as_unix_millis())? / 60_000)
            .ok()
            .filter(|minutes| *minutes > 0)
    });
    let usage = &response["planUsage"];
    let mut windows = Vec::new();
    let period = UsageWindow::new(0.0, duration, None)
        .map_or_else(|| "Limit".to_owned(), |window| window.label());
    for (field, limit, label) in [
        ("autoPercentUsed", "autoLimit", "Cursor models"),
        ("apiPercentUsed", "apiLimit", "Other models"),
    ] {
        if number(&usage[limit]).is_some_and(|limit| limit > 0.0) {
            let Some(percent) = number(&usage[field]) else {
                continue;
            };
            if let Some(window) =
                UsageWindow::named(format!("{period} · {label}"), percent, duration, reset)
            {
                windows.push(window);
            }
        }
    }
    if windows.is_empty() {
        if let Some(percent) = number(&usage["totalPercentUsed"]) {
            if let Some(window) = UsageWindow::new(percent, duration, reset) {
                windows.push(window);
            }
        }
    }
    if windows.is_empty() {
        if let (Some(limit), Some(remaining)) = (
            number(&response["spendLimitUsage"]["overallLimit"]),
            number(&response["spendLimitUsage"]["overallRemaining"]),
        ) {
            if limit > 0.0 {
                if let Some(window) =
                    UsageWindow::new(100.0 * (limit - remaining) / limit, duration, reset)
                {
                    windows.push(window);
                }
            }
        }
    }
    if windows.is_empty() {
        return Err(UsageUnavailable::new(
            "usage.no_limits",
            "Cursor did not report a plan usage percentage",
        ));
    }
    let reading = UsageReading {
        windows,
        amounts: Vec::new(),
        plan: None,
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: now,
    };
    reading.current_at(now).ok_or_else(|| {
        UsageUnavailable::new("usage.windows_over", "Cursor's last usage period has reset")
    })
}

fn integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|number| number.is_finite())
}
