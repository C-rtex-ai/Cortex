//! Accounts (WIT-60, ADR 0059): several Claude Code and Codex logins side by
//! side, their quota, and which one an Agent's next session runs on.
//!
//! An account is a config home of its CLI (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`)
//! that the CLI itself signed in to; the default account is the CLI's own
//! login, which Cortex never moves, copies or overwrites. Switching an account
//! changes the home an Agent's next session starts with, never a credential.
//!
//! The quota math and the selection policy are ported from ccswap
//! (<https://github.com/errhythm/ccswap>, commit c05a841): `oauth.py`
//! (`relevant_windows`, `account_headroom`), `poll_policy.py` (reset math,
//! cadence), `autoswitch.py` (triggers, ranking, anti-flap margins) and
//! `session.py` (`pick_least_busy`). MIT License, see
//! `third_party/ccswap/LICENSE`:
//! Copyright (c) 2026 Ehsanur Rahman Rhythm and ccswap contributors
//! Copyright (c) 2026 Onur Cetinkol (claude-swap, the project ccswap began from)

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::CortexError;
use crate::ids::CorrelationId;
use crate::time::Timestamp;
use crate::usage::{UsageReading, UsageWindow};

/// Below this an account is spent, and headroom comparisons between two spent
/// accounts compare noise.
pub const SPENT_HEADROOM_PCT: f64 = 3.0;
/// A target of the every-account-over-threshold escape must come back at
/// least this much sooner than the account being left.
pub const RECOVERY_HYSTERESIS_S: i64 = 300;
/// Past this a sooner reset stops being worth real headroom.
pub const RECOVERY_HORIZON_S: i64 = 4 * 3600;
/// Anti-flap margin on the headroom axis, as a ratio.
pub const HORIZON_HEADROOM_RATIO: f64 = 2.0;
/// How long a limit the provider reported without a reset time holds.
pub const NO_RESET_FALLBACK_S: i64 = 300;

/// The label of the window a refused request adds: 100 % until it resets.
pub const REJECTED_LABEL: &str = "rejected";
const SESSION_MINUTES: u32 = 300;
const WEEK_MINUTES: u32 = 10_080;

/// Which candidate goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Strategy {
    /// The most headroom.
    #[default]
    Best,
    /// The weekly window that resets soonest, so none of it expires unused.
    ConsumeFirst,
}

impl Strategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Best => "best",
            Self::ConsumeFirst => "consume-first",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Best, Self::ConsumeFirst]
            .into_iter()
            .find(|strategy| strategy.as_str() == text)
    }
}

/// The person's choices (ccswap's `autoswitch.*` defaults).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountSettings {
    /// Whether Cortex moves an Agent off an account by itself.
    pub auto_switch: bool,
    /// A window at or above this share makes Cortex look for another account.
    pub threshold_pct: f64,
    /// A proactive target must beat the current account by this much.
    pub hysteresis_pct: f64,
    /// The shortest time between two proactive switches of one runtime.
    pub cooldown_seconds: u32,
    pub strategy: Strategy,
}

impl Default for AccountSettings {
    fn default() -> Self {
        Self {
            auto_switch: true,
            threshold_pct: 90.0,
            hysteresis_pct: 10.0,
            cooldown_seconds: 300,
            strategy: Strategy::Best,
        }
    }
}

impl AccountSettings {
    /// Whether every value makes sense.
    pub fn is_valid(&self) -> bool {
        (50.0..=100.0).contains(&self.threshold_pct)
            && (0.0..=50.0).contains(&self.hysteresis_pct)
            && self.cooldown_seconds <= 86_400
    }
}

/// One account. Holds no credential: those stay in the CLI's own home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub account_id: String,
    pub runtime_id: String,
    pub label: String,
    /// The account's own config home; `None` for the CLI's default login.
    pub home: Option<PathBuf>,
    pub enabled: bool,
    pub created_at: Timestamp,
}

impl Account {
    /// The CLI's own login of `runtime_id`.
    pub fn default_login(runtime_id: &str, now: Timestamp) -> Self {
        Self {
            account_id: default_account_id(runtime_id),
            runtime_id: runtime_id.to_owned(),
            label: "Default login".to_owned(),
            home: None,
            enabled: true,
            created_at: now,
        }
    }

    pub fn is_default(&self) -> bool {
        self.home.is_none()
    }
}

pub fn default_account_id(runtime_id: &str) -> String {
    format!("default-{runtime_id}")
}

/// An account taken out of rotation by what a provider answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Block {
    /// A request was refused on a limit; free again at `until`.
    Limit { until: Timestamp },
    /// The sign-in was refused. It holds while the credential is the refused
    /// one (`fingerprint`): signing in again clears it.
    Login { fingerprint: Option<String> },
}

/// Everything Cortex keeps about accounts, across restarts. No secrets.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountBook {
    pub accounts: Vec<Account>,
    pub settings: AccountSettings,
    /// The account each runtime's new sessions start on, once chosen.
    pub current: BTreeMap<String, String>,
    /// Agents (by id) the person tied to one account.
    pub pins: BTreeMap<String, String>,
    /// The account each Agent's session last started on.
    pub assigned: BTreeMap<String, String>,
    pub blocked: BTreeMap<String, Block>,
    /// When each runtime last switched by itself, for the cooldown.
    pub switched_at: BTreeMap<String, Timestamp>,
}

impl AccountBook {
    pub fn account(&self, account_id: &str) -> Option<&Account> {
        self.accounts
            .iter()
            .find(|account| account.account_id == account_id)
    }

    pub fn of_runtime<'a>(&'a self, runtime_id: &'a str) -> impl Iterator<Item = &'a Account> {
        self.accounts
            .iter()
            .filter(move |account| account.runtime_id == runtime_id)
    }

    /// Whether the person added an account to `runtime_id`: until then Cortex
    /// reads no credential of it and starts its sessions as before.
    pub fn manages(&self, runtime_id: &str) -> bool {
        self.of_runtime(runtime_id)
            .any(|account| !account.is_default())
    }
}

/// What a look at an account's own files says, without any network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthState {
    SignedIn,
    /// The access token ran out and can be renewed.
    Expired,
    SignedOut,
    /// The sign-in was refused: the person has to sign in again.
    LoginRequired,
    /// An API key: no subscription quota to watch.
    ApiKey,
    Unknown,
}

impl AuthState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::SignedIn => "signed_in",
            Self::Expired => "expired",
            Self::SignedOut => "signed_out",
            Self::LoginRequired => "login_required",
            Self::ApiKey => "api_key",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountProbe {
    pub auth: AuthState,
    pub email: Option<String>,
    pub plan: Option<String>,
    /// A hash that changes when the person signs in again; never the secret.
    pub fingerprint: Option<String>,
}

impl AccountProbe {
    pub fn of(auth: AuthState) -> Self {
        Self {
            auth,
            email: None,
            plan: None,
            fingerprint: None,
        }
    }
}

/// Why a quota read gave nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaFailureKind {
    /// The provider refused the sign-in for good.
    LoginRequired,
    /// The access token ran out and could not be renewed now.
    Expired,
    /// The provider asked to be asked later.
    RateLimited,
    /// Network, server or an answer Cortex could not read.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuotaFailure {
    pub kind: QuotaFailureKind,
    pub message: String,
    pub retry_after_seconds: Option<u32>,
}

impl QuotaFailure {
    pub fn new(kind: QuotaFailureKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retry_after_seconds: None,
        }
    }
}

/// What a CLI's accounts need from the outside (port), one per runtime.
pub trait AccountDriver: Send + Sync {
    fn runtime_id(&self) -> &str;

    /// Creates `home` (or refreshes it) with what the account shares with the
    /// default login: settings, instructions, skills. Never a credential.
    fn prepare_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// The variables a session of the account starts with.
    fn launch_environment(&self, home: &Path) -> Vec<(String, String)>;

    /// What the account's own files say; no network, nothing written.
    fn probe(
        &self,
        home: Option<&Path>,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> AccountProbe;

    /// Reads the account's quota from its provider. Only with `may_refresh`
    /// may it renew an expired access token, and it stores the new one before
    /// using it: never for the default login, never while a session runs.
    fn quota(
        &self,
        home: Option<&Path>,
        may_refresh: bool,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<UsageReading, QuotaFailure>;

    /// Opens the CLI's own sign-in for `home`, which the person completes.
    fn login(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// Deletes `home`. What it shares with the default login stays.
    fn remove_home(&self, home: &Path, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

/// Where the book is kept (port).
pub trait AccountRepository: Send + Sync {
    fn load(&self, correlation_id: &CorrelationId) -> Result<AccountBook, CortexError>;

    fn save(&self, book: &AccountBook, correlation_id: &CorrelationId) -> Result<(), CortexError>;
}

// ----------------------------------------------------------------- quota math

fn gates(window: &UsageWindow) -> bool {
    window.label() == REJECTED_LABEL
        || matches!(
            window.duration_minutes(),
            Some(SESSION_MINUTES | WEEK_MINUTES)
        )
}

/// A window that reports a refused request: spent until `until`.
pub fn rejected_window(until: Timestamp) -> Option<UsageWindow> {
    UsageWindow::named(REJECTED_LABEL, 100.0, None, Some(until))
}

/// The windows that gate the account at `now`: the 5-hour one, the weekly one
/// and a refusal. A window that already reset says nothing any more.
fn relevant<'a>(
    reading: Option<&'a UsageReading>,
    now: Timestamp,
) -> impl Iterator<Item = &'a UsageWindow> {
    reading
        .into_iter()
        .flat_map(|reading| reading.windows.iter())
        .filter(move |window| gates(window) && !window.is_over_at(now))
}

/// Remaining percentage before the account hits a window; `None` when unknown.
pub fn headroom(reading: Option<&UsageReading>, now: Timestamp) -> Option<f64> {
    binding(reading, now).map(UsageWindow::remaining_percent)
}

/// The window holding the account back: the most used one.
fn binding<'a>(reading: Option<&'a UsageReading>, now: Timestamp) -> Option<&'a UsageWindow> {
    relevant(reading, now).max_by(|a, b| a.used_percent().total_cmp(&b.used_percent()))
}

/// When a spent account is usable again: the last of its full windows.
pub fn limiting_reset(reading: Option<&UsageReading>, now: Timestamp) -> Option<Timestamp> {
    relevant(reading, now)
        .filter(|window| window.used_percent() >= 100.0)
        .filter_map(UsageWindow::resets_at)
        .max()
}

/// The next reset ahead of `now`, whatever the use.
pub fn next_reset(reading: Option<&UsageReading>, now: Timestamp) -> Option<Timestamp> {
    relevant(reading, now)
        .filter_map(UsageWindow::resets_at)
        .min()
}

/// Seconds since the epoch of the binding window's reset; `i64::MAX` when
/// unknown, so such an account never passes for "back at once".
fn recovery_at(reading: Option<&UsageReading>, now: Timestamp) -> i64 {
    binding(reading, now)
        .and_then(UsageWindow::resets_at)
        .map_or(i64::MAX, seconds)
}

fn binding_is_weekly(reading: Option<&UsageReading>, now: Timestamp) -> bool {
    binding(reading, now).is_some_and(|window| window.duration_minutes() == Some(WEEK_MINUTES))
}

fn weekly_reset(reading: Option<&UsageReading>, now: Timestamp) -> Option<i64> {
    relevant(reading, now)
        .find(|window| window.duration_minutes() == Some(WEEK_MINUTES))
        .and_then(UsageWindow::resets_at)
        .map(seconds)
}

fn seconds(at: Timestamp) -> i64 {
    at.as_unix_millis().div_euclid(1000)
}

// ------------------------------------------------------------------ selection

/// An account as the selection sees it.
#[derive(Debug, Clone)]
pub struct Standing<'a> {
    pub account_id: &'a str,
    /// Enabled, signed in and not refused for its login.
    pub usable: bool,
    pub reading: Option<&'a UsageReading>,
    /// Sessions already running on it.
    pub live_sessions: usize,
}

impl Standing<'_> {
    pub fn headroom(&self, now: Timestamp) -> Option<f64> {
        headroom(self.reading, now)
    }

    /// Whether the account can take work: usable and not known to be spent.
    pub fn has_room(&self, now: Timestamp) -> bool {
        self.usable && self.headroom(now).is_none_or(|left| left > 0.0)
    }

    fn over(&self, threshold: f64, now: Timestamp) -> bool {
        self.headroom(now)
            .is_some_and(|left| 100.0 - left >= threshold)
    }
}

/// The account a new session starts on (ccswap `pick_least_busy`): under the
/// threshold, the fewest live sessions, known use before unknown, then the
/// most headroom, then the given order. With none under the threshold, the
/// usable one with the most left; `None` when every one is spent or unusable.
pub fn pick_for_session<'a>(
    accounts: &[Standing<'a>],
    settings: &AccountSettings,
    now: Timestamp,
) -> Option<&'a str> {
    let key = |standing: &Standing<'_>| {
        let left = standing.headroom(now);
        (standing.live_sessions, left.is_none(), -left.unwrap_or(0.0))
    };
    let compare = |a: &&Standing<'_>, b: &&Standing<'_>| {
        let (a, b) = (key(a), key(b));
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then_with(|| a.2.total_cmp(&b.2))
    };
    accounts
        .iter()
        .filter(|standing| standing.usable && !standing.over(settings.threshold_pct, now))
        .min_by(compare)
        .or_else(|| {
            accounts
                .iter()
                .filter(|standing| standing.has_room(now))
                .min_by(|a, b| {
                    let left = |s: &Standing<'_>| s.headroom(now).unwrap_or(0.0);
                    left(b).total_cmp(&left(a))
                })
        })
        .map(|standing| standing.account_id)
}

/// Why an account is being left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// Over the threshold, with something left.
    Proactive,
    /// Nothing left.
    AtLimit,
    /// Disabled, signed out or refused.
    Failover,
    /// Under the threshold, but another weekly window expires sooner.
    ConsumeFirst,
}

impl Trigger {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Proactive => "proactive",
            Self::AtLimit => "at_limit",
            Self::Failover => "failover",
            Self::ConsumeFirst => "consume_first",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Stay,
    Switch {
        to: String,
        trigger: Trigger,
    },
    /// The current account can take nothing and neither can any other.
    Exhausted {
        next_reset: Option<Timestamp>,
    },
}

/// Whether to leave `current` for one of `others` (ccswap's tick). `others`
/// are the other accounts of the same runtime; `cooling` says a switch just
/// happened, which holds the voluntary ones back.
pub fn decide(
    current: &Standing<'_>,
    others: &[Standing<'_>],
    settings: &AccountSettings,
    cooling: bool,
    now: Timestamp,
) -> Decision {
    let left = current.headroom(now);
    let trigger = if !current.usable {
        Trigger::Failover
    } else {
        match left {
            // Nothing measured: nothing to act on.
            None => return Decision::Stay,
            Some(left) if left <= 0.0 => Trigger::AtLimit,
            Some(left) if 100.0 - left >= settings.threshold_pct => Trigger::Proactive,
            Some(_) if settings.strategy == Strategy::ConsumeFirst => Trigger::ConsumeFirst,
            Some(_) => return Decision::Stay,
        }
    };
    let escaping = matches!(trigger, Trigger::AtLimit | Trigger::Failover);
    if cooling && !escaping {
        return Decision::Stay;
    }
    let ranked = rank(current, others, trigger, settings, now);
    // Escaping a spent or refused account, an unmeasured one beats none.
    let target = ranked.first().copied().or_else(|| {
        escaping
            .then(|| {
                others
                    .iter()
                    .find(|other| other.usable && other.headroom(now).is_none())
                    .map(|other| other.account_id)
            })
            .flatten()
    });
    match target {
        Some(to) => Decision::Switch {
            to: to.to_owned(),
            trigger,
        },
        None if escaping => Decision::Exhausted {
            next_reset: others
                .iter()
                .chain([current])
                .filter(|standing| standing.usable)
                .filter_map(|standing| limiting_reset(standing.reading, now))
                .min(),
        },
        None => Decision::Stay,
    }
}

/// Rank this candidate by soonest reset rather than by headroom? Yes when
/// everything worth having is spent, or either of the pair is back within the
/// horizon; "either" keeps the choice of axis symmetric, so the return leg is
/// judged by the same guard.
fn recovery_is_useful(
    candidate_recovery: i64,
    active_recovery: i64,
    active_headroom: f64,
    best_candidate_headroom: f64,
    now: i64,
) -> bool {
    if active_headroom <= SPENT_HEADROOM_PCT && best_candidate_headroom <= SPENT_HEADROOM_PCT {
        return true;
    }
    candidate_recovery.saturating_sub(now) <= RECOVERY_HORIZON_S
        || active_recovery.saturating_sub(now) <= RECOVERY_HORIZON_S
}

/// Sort key: tier, then two figures, smaller first.
type Key = (u8, i64, f64);

/// The candidates that qualify for `trigger`, best first (ccswap
/// `_rank_candidates`).
fn rank<'a>(
    current: &Standing<'_>,
    others: &[Standing<'a>],
    trigger: Trigger,
    settings: &AccountSettings,
    now: Timestamp,
) -> Vec<&'a str> {
    let consume_first = settings.strategy == Strategy::ConsumeFirst;
    let active_headroom = current.headroom(now);
    let usable: Vec<&Standing<'a>> = others.iter().filter(|other| other.usable).collect();
    // Nothing is under the threshold: the goal changes from "most headroom"
    // to "back soonest".
    let all_above = current.over(settings.threshold_pct, now)
        && usable.iter().any(|other| other.headroom(now).is_some())
        && usable
            .iter()
            .all(|other| other.headroom(now).is_none() || other.over(settings.threshold_pct, now));
    let best_candidate = usable
        .iter()
        .filter_map(|other| other.headroom(now))
        .fold(0.0, f64::max);
    let now_s = seconds(now);
    let active_recovery = recovery_at(current.reading, now);
    let active_weekly = consume_first
        && all_above
        && active_recovery != i64::MAX
        && binding_is_weekly(current.reading, now);
    let active_reset = weekly_reset(current.reading, now);
    let voluntary = matches!(trigger, Trigger::Proactive | Trigger::ConsumeFirst);
    let hour = |at: i64| at.div_euclid(3600);

    let mut qualifying: Vec<(Key, &'a str)> = Vec::new();
    let mut fallback: Vec<(Key, &'a str)> = Vec::new();
    for other in usable {
        let Some(left) = other.headroom(now) else {
            continue;
        };
        if left <= 0.0 {
            continue;
        }
        let reset = weekly_reset(other.reading, now);
        let recovery = recovery_at(other.reading, now);
        let weekly_pair = active_weekly
            && recovery != i64::MAX
            && hour(recovery) != hour(active_recovery)
            && binding_is_weekly(other.reading, now);
        let mut by_recovery = false;
        if voluntary {
            // A target at the threshold would trigger again at once.
            if other.over(settings.threshold_pct, now) && !all_above {
                continue;
            }
            if all_above {
                if weekly_pair && recovery > active_recovery {
                    continue;
                }
                let active = active_headroom.unwrap_or(0.0);
                by_recovery = (weekly_pair && left >= SPENT_HEADROOM_PCT)
                    || recovery_is_useful(recovery, active_recovery, active, best_candidate, now_s);
                let much_sooner = recovery < active_recovery.saturating_sub(RECOVERY_HYSTERESIS_S);
                if by_recovery {
                    if !much_sooner {
                        continue;
                    }
                } else if left < active * HORIZON_HEADROOM_RATIO {
                    if active <= SPENT_HEADROOM_PCT && left >= active && much_sooner {
                        fallback.push(((0, recovery, -left), other.account_id));
                    }
                    continue;
                }
            } else if consume_first {
                if trigger == Trigger::ConsumeFirst
                    && !matches!((reset, active_reset), (Some(a), Some(b)) if hour(a) < hour(b))
                {
                    continue;
                }
            } else if active_headroom.is_some_and(|active| left - active < settings.hysteresis_pct)
            {
                continue;
            }
        }
        let key = if all_above && voluntary {
            if by_recovery {
                (0, recovery, -left)
            } else {
                // Headroom first, the reset only breaking ties.
                (1, (-left * 1000.0) as i64, recovery as f64)
            }
        } else if consume_first {
            (0, reset.map_or(i64::MAX, hour), -left)
        } else {
            (0, 0, -left)
        };
        qualifying.push((key, other.account_id));
    }
    let mut chosen = if qualifying.is_empty() {
        fallback
    } else {
        qualifying
    };
    chosen.sort_by(|(a, _), (b, _)| {
        (a.0, a.1)
            .cmp(&(b.0, b.1))
            .then_with(|| a.2.partial_cmp(&b.2).unwrap_or(Ordering::Equal))
    });
    chosen.into_iter().map(|(_, id)| id).collect()
}

#[cfg(test)]
mod tests;
