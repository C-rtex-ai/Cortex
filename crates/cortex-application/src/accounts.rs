//! Accounts (WIT-60, ADR 0059): the use cases over several Claude Code and
//! Codex logins, the account each session starts on, and the move of an Agent
//! off an account that cannot take its work.
//!
//! Nothing changes for a runtime until the person adds an account to it: no
//! credential is read and its sessions start as before. From then on:
//!
//! - a start picks an account (the Agent's pin, else the selected one while it
//!   has room, else the one with the most room and fewest sessions) and gives
//!   the session that account's config home;
//! - quota is read on a thread of its own, more often near the threshold, and
//!   never with a renewal for a sign-in a running session holds;
//! - only a `READY` Agent in structured mode is moved, by ending its session
//!   and starting another: a running turn is never interrupted;
//! - an account that reached a limit or lost its sign-in is left out of the
//!   routing until it is back or the Agent moved.
//!
//! The selection and polling policy are ported from ccswap (MIT, see
//! `third_party/ccswap/LICENSE`); the math lives in `cortex_domain::accounts`.

use std::collections::{HashMap, HashSet};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cortex_domain::accounts::{
    Account, AccountBook, AccountDriver, AccountProbe, AccountRepository, AccountSettings,
    AuthState, Block, Decision, NO_RESET_FALLBACK_S, QuotaFailure, QuotaFailureKind, Standing,
    Trigger, decide, default_account_id, headroom, limiting_reset, next_reset, pick_for_session,
    rejected_window,
};
use cortex_domain::agent::{Agent, AgentRole, InteractionMode};
use cortex_domain::agent_manager::StopRequest;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::ids::{AgentId, CorrelationId, RuntimeId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::permission::Action;
use cortex_domain::ports::{IdPort, LogLevel, LogPort, LogRecord};
use cortex_domain::process::EnvVar;
use cortex_domain::runtime_error::RuntimeErrorKind;
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;
use cortex_domain::usage::UsageReading;

use crate::context::CallContext;
use crate::{Access, CortexApi};

const MODULE: &str = "application.accounts";
/// How often the accounts are looked at while the Core is `READY`.
pub const ACCOUNT_TICK: Duration = Duration::from_secs(15);
// ccswap's cadence (`poll_policy.py`).
const REFRESH_NORMAL_S: i64 = 300;
const REFRESH_NEAR_S: i64 = 60;
const REFRESH_SPENT_S: i64 = 600;
const REFRESH_SOONEST_S: i64 = 30;
const REFRESH_FAILED_S: i64 = 180;
/// How far under the threshold the reads get frequent.
const NEAR_MARGIN_PCT: f64 = 10.0;
const MAX_LABEL_CHARS: usize = 60;

/// What the accounts are built over; the composition root provides it.
pub struct AccountsDeps {
    pub repository: Arc<dyn AccountRepository>,
    /// One per CLI whose accounts Cortex manages.
    pub drivers: Vec<Arc<dyn AccountDriver>>,
    /// Where the account homes are made.
    pub root: PathBuf,
    /// How often the accounts are looked at; `None` runs no thread.
    pub tick: Option<Duration>,
}

/// An account as the surfaces and the Orchestrator see it.
#[derive(Debug, Clone)]
pub struct CliAccountView {
    pub account: Account,
    pub probe: AccountProbe,
    /// The last quota read, a refused request included.
    pub reading: Option<UsageReading>,
    pub checked_at: Option<Timestamp>,
    /// Why the last quota read gave nothing.
    pub quota_error: Option<String>,
    pub headroom_pct: Option<f64>,
    /// When a spent account is back, else the next reset ahead.
    pub resets_at: Option<Timestamp>,
    /// `None` while the account can take work.
    pub unavailable_reason: Option<String>,
    /// Whether the person selected it for new sessions.
    pub selected: bool,
    /// Whether a session of its runtime would start on it now.
    pub next: bool,
    /// The running Agents on it.
    pub agents: Vec<AgentId>,
    /// The Agents the person tied to it.
    pub pinned: Vec<AgentId>,
}

#[derive(Debug, Clone)]
pub struct CliAccountsView {
    pub settings: AccountSettings,
    /// The runtimes accounts can be added to.
    pub runtimes: Vec<String>,
    pub accounts: Vec<CliAccountView>,
}

/// What is known of an account since Cortex started.
#[derive(Debug, Default, Clone)]
struct Cache {
    reading: Option<UsageReading>,
    failure: Option<QuotaFailure>,
    failures: u32,
    checked_at: Option<Timestamp>,
    due_at: Option<Timestamp>,
}

#[derive(Default)]
struct State {
    /// Read from the repository at first use.
    book: Option<AccountBook>,
    cache: HashMap<String, Cache>,
    /// The account each Agent's next session was decided to start on.
    handoff: HashMap<AgentId, String>,
}

/// Where an account stands now.
struct Health {
    probe: AccountProbe,
    usable: bool,
    reading: Option<UsageReading>,
    reason: Option<String>,
}

/// The account a session is about to start on.
pub(crate) struct Choice {
    account_id: String,
    pub(crate) environment: Vec<EnvVar>,
}

/// A running Agent to start again on `to`.
pub(crate) struct Move {
    agent_id: AgentId,
    runtime_id: String,
    to: String,
    trigger: Trigger,
    reason: String,
}

fn is_running(state: AgentState) -> bool {
    matches!(
        state,
        AgentState::Starting | AgentState::Ready | AgentState::Busy | AgentState::Stopping
    )
}

fn later(at: Timestamp, seconds: i64) -> Timestamp {
    Timestamp::from_unix_millis(at.as_unix_millis().saturating_add(seconds * 1000))
}

fn failure(
    code: &'static str,
    message: impl Into<String>,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, ErrorCategory::User, message, correlation_id)
}

fn unknown_account(account_id: &str, correlation_id: &CorrelationId) -> CortexError {
    failure(
        "accounts.not_found",
        format!("There is no account {account_id}"),
        correlation_id,
    )
}

/// The account `agent_id` runs on: the one its session started on, else the
/// default login, which sessions started before any account was added use.
fn assigned_to(book: &AccountBook, agent_id: &AgentId, runtime_id: &str) -> String {
    book.assigned
        .get(agent_id.as_str())
        .filter(|id| book.account(id).is_some())
        .cloned()
        .unwrap_or_else(|| default_account_id(runtime_id))
}

/// How many running Agents are on each account.
fn live_sessions(book: &AccountBook, agents: &[Agent]) -> HashMap<String, usize> {
    let mut live = HashMap::new();
    for agent in agents.iter().filter(|agent| is_running(agent.state())) {
        let runtime_id = agent.runtime_id().as_str();
        if book.manages(runtime_id) {
            *live
                .entry(assigned_to(book, agent.agent_id(), runtime_id))
                .or_insert(0) += 1;
        }
    }
    live
}

pub(crate) struct Accounts {
    repository: Arc<dyn AccountRepository>,
    drivers: Vec<Arc<dyn AccountDriver>>,
    root: PathBuf,
    state: Mutex<State>,
}

impl Accounts {
    pub(crate) fn new(
        repository: Arc<dyn AccountRepository>,
        drivers: Vec<Arc<dyn AccountDriver>>,
        root: PathBuf,
    ) -> Self {
        Self {
            repository,
            drivers,
            root,
            state: Mutex::default(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn driver(&self, runtime_id: &str) -> Option<&Arc<dyn AccountDriver>> {
        self.drivers
            .iter()
            .find(|driver| driver.runtime_id() == runtime_id)
    }

    fn driver_of(
        &self,
        runtime_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<&Arc<dyn AccountDriver>, CortexError> {
        self.driver(runtime_id).ok_or_else(|| {
            failure(
                "accounts.unsupported_runtime",
                format!("Cortex manages no accounts of {runtime_id}"),
                correlation_id,
            )
        })
    }

    /// The state with the book read; the book stays unread, to be tried again,
    /// when the repository cannot give it.
    fn open(&self, correlation_id: &CorrelationId) -> Result<MutexGuard<'_, State>, CortexError> {
        let mut state = self.lock();
        if state.book.is_none() {
            state.book = Some(self.repository.load(correlation_id)?);
        }
        Ok(state)
    }

    /// Applies `change` to the book and stores it before it takes effect.
    fn update<T>(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut State, &mut AccountBook) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        let mut state = self.open(correlation_id)?;
        let before = state.book.clone().unwrap_or_default();
        let mut book = before.clone();
        let result = change(&mut state, &mut book)?;
        if book != before {
            self.repository.save(&book, correlation_id)?;
            state.book = Some(book);
        }
        Ok(result)
    }

    fn health(
        &self,
        book: &AccountBook,
        cache: Option<&Cache>,
        account: &Account,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Health {
        let probe = self.driver(&account.runtime_id).map_or_else(
            || AccountProbe::of(AuthState::Unknown),
            |driver| driver.probe(account.home.as_deref(), now, correlation_id),
        );
        let block = book.blocked.get(&account.account_id);
        let refused = matches!(
            block,
            Some(Block::Login { fingerprint }) if *fingerprint == probe.fingerprint
        );
        let mut reason = if !account.enabled {
            Some("it is turned off".to_owned())
        } else if probe.auth == AuthState::SignedOut {
            Some("it is not signed in".to_owned())
        } else if probe.auth == AuthState::LoginRequired {
            Some("its sign-in ran out: sign it in again".to_owned())
        } else if refused {
            Some("the provider refused its sign-in: sign it in again".to_owned())
        } else {
            None
        };
        let usable = reason.is_none();
        let mut reading = cache.and_then(|cache| cache.reading.clone());
        if let Some(Block::Limit { until }) = block
            && *until > now
            && let Some(window) = rejected_window(*until)
        {
            reading
                .get_or_insert_with(|| UsageReading {
                    windows: Vec::new(),
                    amounts: Vec::new(),
                    plan: None,
                    consumption: None,
                    balance_usd: None,
                    policy: None,
                    observed_at: now,
                })
                .windows
                .push(window);
        }
        if reason.is_none() && headroom(reading.as_ref(), now).is_some_and(|left| left <= 0.0) {
            reason = Some(match limiting_reset(reading.as_ref(), now) {
                Some(at) => format!("its limit is used up until {}", at.to_rfc3339()),
                None => "its limit is used up".to_owned(),
            });
        }
        Health {
            probe,
            usable,
            reading,
            reason,
        }
    }

    /// The accounts of `runtime_id` with where each stands.
    fn healths<'a>(
        &self,
        state: &State,
        book: &'a AccountBook,
        runtime_id: &str,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Vec<(&'a Account, Health)> {
        book.accounts
            .iter()
            .filter(|account| account.runtime_id == runtime_id)
            .map(|account| {
                let cache = state.cache.get(&account.account_id);
                (
                    account,
                    self.health(book, cache, account, now, correlation_id),
                )
            })
            .collect()
    }

    /// The account a session of `runtime_id` would start on: the selected one
    /// while it has room under the threshold, else the best of them.
    fn preferred<'a>(
        book: &AccountBook,
        healths: &'a [(&Account, Health)],
        live: &HashMap<String, usize>,
        runtime_id: &str,
        now: Timestamp,
    ) -> Option<&'a str> {
        let standings = standings(healths, live);
        let selected = book.current.get(runtime_id).and_then(|selected| {
            standings.iter().find(|standing| {
                standing.account_id == selected
                    && standing.has_room(now)
                    && standing
                        .headroom(now)
                        .is_none_or(|left| 100.0 - left < book.settings.threshold_pct)
            })
        });
        match selected {
            Some(standing) => Some(standing.account_id),
            None => pick_for_session(&standings, &book.settings, now),
        }
    }

    /// The account the next session of `agent` runs on; `None` for a runtime
    /// without accounts. Refused when none of them can take it.
    pub(crate) fn choose(
        &self,
        agent: &Agent,
        agents: &[Agent],
        now: Timestamp,
        log: &dyn LogPort,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Choice>, CortexError> {
        let runtime_id = agent.runtime_id().as_str();
        let Some(driver) = self.driver(runtime_id) else {
            return Ok(None);
        };
        let state = match self.open(correlation_id) {
            Ok(state) => state,
            Err(error) => {
                // The default login is what ran before there were accounts.
                log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        MODULE,
                        "accounts.unreadable",
                        correlation_id,
                    )
                    .field("code", error.code()),
                );
                return Ok(None);
            }
        };
        let book = state.book.clone().unwrap_or_default();
        if !book.manages(runtime_id) {
            return Ok(None);
        }
        let healths = self.healths(&state, &book, runtime_id, now, correlation_id);
        let mut live = live_sessions(&book, agents);
        if is_running(agent.state()) {
            let own = assigned_to(&book, agent.agent_id(), runtime_id);
            live.entry(own).and_modify(|count| *count -= 1);
        }
        let found = |id: &str| healths.iter().find(|(account, _)| account.account_id == id);
        let handed = state
            .handoff
            .get(agent.agent_id())
            .and_then(|id| found(id))
            .filter(|(_, health)| health.reason.is_none());
        let pinned = book
            .pins
            .get(agent.agent_id().as_str())
            .and_then(|id| found(id));
        let chosen = match (pinned, handed) {
            (Some((account, health)), _) => {
                if !health.usable {
                    return Err(failure(
                        "accounts.pinned_unavailable",
                        format!(
                            "The agent is tied to the account \"{}\" and {}",
                            account.label,
                            health.reason.as_deref().unwrap_or("it is unavailable"),
                        ),
                        correlation_id,
                    )
                    .with_remediation("Sign that account in, or untie the agent from it."));
                }
                *account
            }
            (None, Some((account, _))) => *account,
            (None, None) => Self::preferred(&book, &healths, &live, runtime_id, now)
                .and_then(found)
                .map(|(account, _)| *account)
                .ok_or_else(|| {
                    failure(
                        "accounts.none_available",
                        format!(
                            "No account of {runtime_id} can take a session: {}",
                            reasons(&healths)
                        ),
                        correlation_id,
                    )
                    .with_remediation(
                        "Wait for a reset, sign an account in or add one in the Accounts page.",
                    )
                })?,
        };
        let account_id = chosen.account_id.clone();
        let home = chosen.home.clone();
        drop(state);
        let environment = match &home {
            Some(home) => {
                driver.prepare_home(home, correlation_id)?;
                driver
                    .launch_environment(home)
                    .into_iter()
                    .map(|(name, value)| EnvVar {
                        name,
                        value: Secret::new(value),
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        Ok(Some(Choice {
            account_id,
            environment,
        }))
    }

    /// The session of `agent_id` is starting on `choice`.
    pub(crate) fn started(
        &self,
        agent_id: &AgentId,
        choice: &Choice,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.update(correlation_id, |state, book| {
            state.handoff.remove(agent_id);
            book.assigned
                .insert(agent_id.as_str().to_owned(), choice.account_id.clone());
            Ok(())
        })
    }

    /// Why the Router must not give `agent` a Task now: it runs on an account
    /// that cannot take one, or no account could run it.
    pub(crate) fn unavailable_reason(
        &self,
        agent: &Agent,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Option<String> {
        let runtime_id = agent.runtime_id().as_str();
        self.driver(runtime_id)?;
        let state = self.open(correlation_id).ok()?;
        let book = state.book.as_ref()?;
        if !book.manages(runtime_id) {
            return None;
        }
        if matches!(agent.state(), AgentState::Ready | AgentState::Busy) {
            if state.handoff.contains_key(agent.agent_id()) {
                return Some("it is moving to another account".to_owned());
            }
            let assigned = assigned_to(book, agent.agent_id(), runtime_id);
            let account = book.account(&assigned)?;
            let cache = state.cache.get(&assigned);
            let reason = self
                .health(book, cache, account, now, correlation_id)
                .reason?;
            return Some(format!("its account \"{}\": {reason}", account.label));
        }
        let healths = self.healths(&state, book, runtime_id, now, correlation_id);
        healths
            .iter()
            .all(|(_, health)| health.reason.is_some())
            .then(|| format!("no account can take it: {}", reasons(&healths)))
    }

    /// A turn of `agent_id` failed with `kind`: its account leaves the rotation
    /// and, when another can take the Agent, the move is decided. What happens
    /// next, in words, when it moves.
    pub(crate) fn failed(
        &self,
        agent_id: &AgentId,
        runtime_id: &RuntimeId,
        kind: RuntimeErrorKind,
        agents: &[Agent],
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Option<String>, CortexError> {
        let runtime_id = runtime_id.as_str();
        if self.driver(runtime_id).is_none()
            || !matches!(
                kind,
                RuntimeErrorKind::UsageLimit | RuntimeErrorKind::Authentication
            )
        {
            return Ok(None);
        }
        self.update(correlation_id, |state, book| {
            if !book.manages(runtime_id) {
                return Ok(None);
            }
            let left = assigned_to(book, agent_id, runtime_id);
            let Some(account) = book.account(&left).cloned() else {
                return Ok(None);
            };
            let cache = state.cache.entry(left.clone()).or_default();
            // Read it again soon: the answer says when it is back.
            cache.due_at = None;
            let block = if kind == RuntimeErrorKind::UsageLimit {
                let until = limiting_reset(cache.reading.as_ref(), now)
                    .unwrap_or_else(|| later(now, NO_RESET_FALLBACK_S));
                Block::Limit { until }
            } else {
                let probe = self.driver_of(runtime_id, correlation_id)?.probe(
                    account.home.as_deref(),
                    now,
                    correlation_id,
                );
                Block::Login {
                    fingerprint: probe.fingerprint,
                }
            };
            book.blocked.insert(left.clone(), block);
            if !book.settings.auto_switch || book.pins.contains_key(agent_id.as_str()) {
                return Ok(None);
            }
            let healths = self.healths(state, book, runtime_id, now, correlation_id);
            let live = live_sessions(book, agents);
            let others: Vec<_> = standings(&healths, &live)
                .into_iter()
                .filter(|standing| standing.account_id != left)
                .collect();
            let Some(to) = pick_for_session(&others, &book.settings, now).map(str::to_owned) else {
                return Ok(None);
            };
            let Some(label) = book.account(&to).map(|account| account.label.clone()) else {
                return Ok(None);
            };
            if book.current.get(runtime_id) == Some(&left) {
                book.current.insert(runtime_id.to_owned(), to.clone());
            }
            state.handoff.insert(agent_id.clone(), to);
            Ok(Some(format!(
                "the account \"{}\" cannot take it, so the agent moves to \"{label}\"",
                account.label
            )))
        })
    }

    /// Whether the person added any account.
    fn manages_any(&self, correlation_id: &CorrelationId) -> bool {
        !self.drivers.is_empty()
            && self.open(correlation_id).is_ok_and(|state| {
                state.book.as_ref().is_some_and(|book| {
                    self.drivers
                        .iter()
                        .any(|driver| book.manages(driver.runtime_id()))
                })
            })
    }

    /// Reads the quota of every account due for it, or of `only` now. Nothing
    /// is locked while a provider is asked.
    pub(crate) fn refresh(
        &self,
        agents: &[Agent],
        only: Option<&[String]>,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let due: Vec<(Account, bool)> = {
            let state = self.open(correlation_id)?;
            let book = state.book.clone().unwrap_or_default();
            let live = live_sessions(&book, agents);
            book.accounts
                .iter()
                .filter(|account| account.enabled && book.manages(&account.runtime_id))
                .filter(|account| match only {
                    Some(only) => only.contains(&account.account_id),
                    None => state
                        .cache
                        .get(&account.account_id)
                        .and_then(|cache| cache.due_at)
                        .is_none_or(|due| due <= now),
                })
                .map(|account| {
                    // A running session holds the sign-in: renewing it here
                    // would spend the token it is using.
                    let may_refresh =
                        !account.is_default() && !live.contains_key(&account.account_id);
                    (account.clone(), may_refresh)
                })
                .collect()
        };
        for (account, may_refresh) in due {
            let Some(driver) = self.driver(&account.runtime_id) else {
                continue;
            };
            let home = account.home.as_deref();
            let probe = driver.probe(home, now, correlation_id);
            let result = match probe.auth {
                // Nothing to ask with, or no subscription behind it.
                AuthState::SignedOut | AuthState::ApiKey => continue,
                _ => driver.quota(home, may_refresh, now, correlation_id),
            };
            // Renewing changes the fingerprint: read the one that was used.
            let fingerprint = driver.probe(home, now, correlation_id).fingerprint;
            self.apply(
                &account.account_id,
                result,
                fingerprint,
                now,
                correlation_id,
            )?;
        }
        Ok(())
    }

    fn apply(
        &self,
        account_id: &str,
        result: Result<UsageReading, QuotaFailure>,
        fingerprint: Option<String>,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.update(correlation_id, |state, book| {
            if book.account(account_id).is_none() {
                return Ok(());
            }
            let threshold = book.settings.threshold_pct;
            let cache = state.cache.entry(account_id.to_owned()).or_default();
            cache.checked_at = Some(now);
            let wait = match result {
                Ok(reading) => {
                    let wait = cadence(&reading, threshold, now);
                    cache.reading = Some(reading);
                    cache.failure = None;
                    cache.failures = 0;
                    let over = matches!(
                        book.blocked.get(account_id),
                        Some(Block::Limit { until }) if *until <= now
                    );
                    if over || matches!(book.blocked.get(account_id), Some(Block::Login { .. })) {
                        book.blocked.remove(account_id);
                    }
                    wait
                }
                Err(failed) => {
                    cache.failures = cache.failures.saturating_add(1);
                    let backoff =
                        (REFRESH_FAILED_S * i64::from(cache.failures)).min(REFRESH_SPENT_S);
                    let wait = match failed.kind {
                        QuotaFailureKind::RateLimited => {
                            backoff.max(failed.retry_after_seconds.map_or(0, i64::from))
                        }
                        QuotaFailureKind::LoginRequired => {
                            book.blocked
                                .insert(account_id.to_owned(), Block::Login { fingerprint });
                            REFRESH_SPENT_S
                        }
                        QuotaFailureKind::Expired => REFRESH_NORMAL_S,
                        QuotaFailureKind::Unavailable => backoff,
                    };
                    cache.failure = Some(failed);
                    wait
                }
            };
            cache.due_at = Some(later(now, wait));
            Ok(())
        })
    }

    /// The running Agents to move now: those a failure or a new pin sends
    /// elsewhere, and, with automatic switching, those whose account is at the
    /// threshold or cannot take work.
    pub(crate) fn moves(
        &self,
        agents: &[Agent],
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<Move>, CortexError> {
        let state = self.open(correlation_id)?;
        let book = state.book.clone().unwrap_or_default();
        let mut live = live_sessions(&book, agents);
        let mut moves = Vec::new();
        for agent in agents.iter().filter(|agent| {
            agent.state() == AgentState::Ready && agent.interaction() == InteractionMode::Structured
        }) {
            let runtime_id = agent.runtime_id().as_str();
            if self.driver(runtime_id).is_none() || !book.manages(runtime_id) {
                continue;
            }
            let on = assigned_to(&book, agent.agent_id(), runtime_id);
            let healths = self.healths(&state, &book, runtime_id, now, correlation_id);
            let standings = standings(&healths, &live);
            let Some(current) = standings.iter().find(|standing| standing.account_id == on) else {
                continue;
            };
            let pin = book.pins.get(agent.agent_id().as_str());
            let target = if let Some(pin) = pin {
                standings
                    .iter()
                    .find(|standing| standing.account_id == pin && standing.usable)
                    .filter(|_| *pin != on)
                    .map(|_| (pin.clone(), Trigger::Failover))
            } else if let Some(handed) = state.handoff.get(agent.agent_id()) {
                Some((handed.clone(), Trigger::Failover))
            } else if book.settings.auto_switch {
                let others: Vec<_> = standings
                    .iter()
                    .filter(|standing| standing.account_id != on)
                    .cloned()
                    .collect();
                let cooling = book
                    .switched_at
                    .get(runtime_id)
                    .is_some_and(|at| later(*at, i64::from(book.settings.cooldown_seconds)) > now);
                match decide(current, &others, &book.settings, cooling, now) {
                    // An idle Orchestrator keeps its conversation until its
                    // account really cannot take more.
                    Decision::Switch {
                        trigger: Trigger::Proactive | Trigger::ConsumeFirst,
                        ..
                    } if agent.role() == AgentRole::Orchestrator => None,
                    Decision::Switch { to, trigger } => Some((to, trigger)),
                    Decision::Stay | Decision::Exhausted { .. } => None,
                }
            } else {
                None
            };
            let Some((to, trigger)) = target else {
                continue;
            };
            // The next Agent of this round sees this one already gone.
            live.entry(on.clone()).and_modify(|count| *count -= 1);
            *live.entry(to.clone()).or_insert(0) += 1;
            let label = |id: &str| {
                book.account(id)
                    .map_or_else(|| id.to_owned(), |account| account.label.clone())
            };
            moves.push(Move {
                agent_id: agent.agent_id().clone(),
                runtime_id: runtime_id.to_owned(),
                reason: format!(
                    "account switch ({}): \"{}\" to \"{}\"",
                    trigger.as_str(),
                    label(&on),
                    label(&to)
                ),
                to,
                trigger,
            });
        }
        Ok(moves)
    }

    /// The move was claimed: the next session of its Agent starts on the target.
    fn moving(
        &self,
        step: &Move,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.update(correlation_id, |state, book| {
            state.handoff.insert(step.agent_id.clone(), step.to.clone());
            if matches!(step.trigger, Trigger::Proactive | Trigger::ConsumeFirst) {
                book.switched_at.insert(step.runtime_id.clone(), now);
            }
            // The selection follows what Cortex leaves.
            let left = assigned_to(book, &step.agent_id, &step.runtime_id);
            if book.current.get(&step.runtime_id) == Some(&left) {
                book.current
                    .insert(step.runtime_id.clone(), step.to.clone());
            }
            Ok(())
        })
    }

    fn view(
        &self,
        agents: &[Agent],
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<CliAccountsView, CortexError> {
        let state = self.open(correlation_id)?;
        let book = state.book.clone().unwrap_or_default();
        let live = live_sessions(&book, agents);
        let mut views = Vec::new();
        for driver in &self.drivers {
            let runtime_id = driver.runtime_id();
            let healths = self.healths(&state, &book, runtime_id, now, correlation_id);
            let next = Self::preferred(&book, &healths, &live, runtime_id, now).map(str::to_owned);
            for (account, health) in healths {
                let cache = state.cache.get(&account.account_id);
                let id = &account.account_id;
                views.push(CliAccountView {
                    headroom_pct: headroom(health.reading.as_ref(), now),
                    resets_at: limiting_reset(health.reading.as_ref(), now)
                        .or_else(|| next_reset(health.reading.as_ref(), now)),
                    checked_at: cache.and_then(|cache| cache.checked_at),
                    quota_error: cache
                        .and_then(|cache| cache.failure.as_ref())
                        .map(|failure| failure.message.clone()),
                    selected: book.current.get(runtime_id) == Some(id),
                    next: next.as_ref() == Some(id),
                    agents: agents
                        .iter()
                        .filter(|agent| {
                            is_running(agent.state())
                                && agent.runtime_id().as_str() == runtime_id
                                && assigned_to(&book, agent.agent_id(), runtime_id) == *id
                        })
                        .map(|agent| agent.agent_id().clone())
                        .collect(),
                    pinned: agents
                        .iter()
                        .filter(|agent| book.pins.get(agent.agent_id().as_str()) == Some(id))
                        .map(|agent| agent.agent_id().clone())
                        .collect(),
                    account: account.clone(),
                    probe: health.probe,
                    reading: health.reading,
                    unavailable_reason: health.reason,
                });
            }
        }
        Ok(CliAccountsView {
            settings: book.settings,
            runtimes: self
                .drivers
                .iter()
                .map(|driver| driver.runtime_id().to_owned())
                .collect(),
            accounts: views,
        })
    }
}

fn standings<'a>(
    healths: &'a [(&Account, Health)],
    live: &HashMap<String, usize>,
) -> Vec<Standing<'a>> {
    healths
        .iter()
        .map(|(account, health)| Standing {
            account_id: &account.account_id,
            usable: health.usable,
            reading: health.reading.as_ref(),
            live_sessions: live.get(&account.account_id).copied().unwrap_or(0),
        })
        .collect()
}

/// Why each account of a runtime cannot take work.
fn reasons(healths: &[(&Account, Health)]) -> String {
    healths
        .iter()
        .map(|(account, health)| {
            format!(
                "\"{}\" {}",
                account.label,
                health.reason.as_deref().unwrap_or("is available")
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// How long until the quota is read again (ccswap's adaptive cadence).
fn cadence(reading: &UsageReading, threshold: f64, now: Timestamp) -> i64 {
    match headroom(Some(reading), now) {
        Some(left) if left <= 0.0 => limiting_reset(Some(reading), now)
            .map_or(REFRESH_SPENT_S, |at| {
                (at.as_unix_millis() - now.as_unix_millis()) / 1000 + 5
            })
            .clamp(REFRESH_SOONEST_S, REFRESH_SPENT_S),
        Some(left) if 100.0 - left >= threshold - NEAR_MARGIN_PCT => REFRESH_NEAR_S,
        _ => REFRESH_NORMAL_S,
    }
}

/// The ids of the account thread's own records. Not the Core's generator,
/// which a thread beside every command would make unpredictable.
struct AccountIds(AtomicU64);

impl IdPort for AccountIds {
    fn new_id(&self) -> String {
        format!(
            "accounts-{}-{}",
            std::process::id(),
            self.0.fetch_add(1, Ordering::Relaxed)
        )
    }
}

struct Switches {
    running: AtomicBool,
    stopped: AtomicBool,
}

/// The thread that reads quotas and moves Agents while the Core is `READY`.
pub(crate) struct AccountMonitor {
    switches: Arc<Switches>,
    wake: SyncSender<()>,
    thread: Mutex<Option<JoinHandle<()>>>,
}

impl AccountMonitor {
    pub(crate) fn start(
        tick: Option<Duration>,
        api: Weak<CortexApi>,
        log: Arc<dyn LogPort>,
    ) -> Self {
        let switches = Arc::new(Switches {
            running: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
        });
        let (wake, woken) = sync_channel(1);
        let thread = tick.and_then(|tick| {
            let switches = Arc::clone(&switches);
            // Without a thread nothing moves by itself; everything else works.
            thread::Builder::new()
                .name("cortex-accounts".to_owned())
                .spawn(move || run(&switches, &woken, tick, &api, log.as_ref()))
                .ok()
        });
        Self {
            switches,
            wake,
            thread: Mutex::new(thread),
        }
    }

    pub(crate) fn waker(&self) -> AccountWake {
        AccountWake(self.wake.clone())
    }

    pub(crate) fn wake(&self) {
        // A wake already waiting covers this one.
        let _ = self.wake.try_send(());
    }

    pub(crate) fn resume(&self) {
        self.switches.running.store(true, Ordering::SeqCst);
        self.wake();
    }

    pub(crate) fn pause(&self) {
        self.switches.running.store(false, Ordering::SeqCst);
    }

    pub(crate) fn stop(&self) {
        self.switches.stopped.store(true, Ordering::SeqCst);
        self.wake();
        let thread = self
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(thread) = thread
            && thread.thread().id() != thread::current().id()
        {
            let _ = thread.join();
        }
    }
}

impl Drop for AccountMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Wakes the monitor when an Agent becomes `READY`: it may now be moved.
pub(crate) struct AccountWake(SyncSender<()>);

impl EventSubscriber for AccountWake {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        if event.event_type == event_types::AGENT_READY {
            let _ = self.0.try_send(());
        }
        Ok(())
    }
}

fn run(
    switches: &Switches,
    woken: &Receiver<()>,
    tick: Duration,
    api: &Weak<CortexApi>,
    log: &dyn LogPort,
) {
    let ids = AccountIds(AtomicU64::new(1));
    loop {
        // A timeout and a wake both ask for a round.
        let _ = woken.recv_timeout(tick);
        if switches.stopped.load(Ordering::SeqCst) {
            return;
        }
        if !switches.running.load(Ordering::SeqCst) {
            continue;
        }
        let Some(api) = api.upgrade() else {
            return;
        };
        let correlation_id = CorrelationId::generate(&ids);
        let round = panic::catch_unwind(AssertUnwindSafe(|| api.account_round(&correlation_id)));
        if round.is_err() {
            log.log(LogRecord::new(
                LogLevel::Error,
                MODULE,
                "accounts.round_panicked",
                &correlation_id,
            ));
        }
    }
}

impl CortexApi {
    /// The accounts, their quotas as last read and what each can take now.
    pub fn list_accounts(&self) -> Result<CliAccountsView, CortexError> {
        self.list_accounts_as(&CallContext::DESKTOP)
    }

    /// `list_accounts` for `context`: what the Orchestrator routes by. An
    /// Agent caller sees every account, and the Agents of its own project only.
    pub fn list_accounts_as(&self, context: &CallContext) -> Result<CliAccountsView, CortexError> {
        self.run_use_case_as(context, Action::ListRuntimes, |correlation_id| {
            let mut view = self.accounts_view(correlation_id)?;
            if let Some(project) = self.read_scope(context, correlation_id)? {
                let own: HashSet<AgentId> = self
                    .agents
                    .list(correlation_id)?
                    .into_iter()
                    .filter(|agent| agent.project_id() == &project)
                    .map(|agent| agent.agent_id().clone())
                    .collect();
                for account in &mut view.accounts {
                    account.agents.retain(|id| own.contains(id));
                    account.pinned.retain(|id| own.contains(id));
                }
            }
            Ok(view)
        })
    }

    fn accounts_view(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<CliAccountsView, CortexError> {
        let agents = self.agents.list(correlation_id)?;
        self.accounts
            .view(&agents, self.clock.now(), correlation_id)
    }

    /// Adds an account to `runtime_id` and opens its CLI's sign-in for it. The
    /// first one also lists the CLI's default login beside it.
    pub fn add_account(
        &self,
        runtime_id: &str,
        label: &str,
    ) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("add_account", Access::Write, |correlation_id| {
            let accounts = &self.accounts;
            let driver = accounts.driver_of(runtime_id, correlation_id)?;
            let label = label.trim();
            let account_id = format!("account-{}", self.ids.new_id());
            let home = accounts.root.join(runtime_id).join(&account_id);
            let now = self.clock.now();
            accounts.update(correlation_id, |_, book| {
                if label.is_empty()
                    || label.chars().count() > MAX_LABEL_CHARS
                    || book
                        .of_runtime(runtime_id)
                        .any(|account| account.label.eq_ignore_ascii_case(label))
                {
                    return Err(failure(
                        "accounts.invalid_label",
                        format!(
                            "An account needs a name of its own with at most {MAX_LABEL_CHARS} characters"
                        ),
                        correlation_id,
                    ));
                }
                driver.prepare_home(&home, correlation_id)?;
                if !book.manages(runtime_id) {
                    book.accounts.push(Account::default_login(runtime_id, now));
                }
                book.accounts.push(Account {
                    account_id: account_id.clone(),
                    runtime_id: runtime_id.to_owned(),
                    label: label.to_owned(),
                    home: Some(home.clone()),
                    enabled: true,
                    created_at: now,
                });
                Ok(())
            })?;
            driver.login(&home, correlation_id)?;
            self.accounts_view(correlation_id)
        })
    }

    /// Opens the CLI's sign-in for the account again.
    pub fn sign_in_account(&self, account_id: &str) -> Result<(), CortexError> {
        self.run_use_case("sign_in_account", Access::Write, |correlation_id| {
            let account = self.account(account_id, correlation_id)?;
            let driver = self
                .accounts
                .driver_of(&account.runtime_id, correlation_id)?;
            let Some(home) = &account.home else {
                return Err(default_login_stays("sign it in", correlation_id));
            };
            driver.login(home, correlation_id)?;
            // Read its quota at the next round.
            if let Some(cache) = self.accounts.lock().cache.get_mut(account_id) {
                cache.due_at = None;
            }
            Ok(())
        })
    }

    fn account(
        &self,
        account_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Account, CortexError> {
        self.accounts
            .open(correlation_id)?
            .book
            .as_ref()
            .and_then(|book| book.account(account_id).cloned())
            .ok_or_else(|| unknown_account(account_id, correlation_id))
    }

    /// Removes the account and its home. Refused while an Agent runs on it.
    /// Removing the last one of a runtime leaves its default login alone again.
    pub fn remove_account(&self, account_id: &str) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("remove_account", Access::Write, |correlation_id| {
            let account = self.account(account_id, correlation_id)?;
            let driver = self
                .accounts
                .driver_of(&account.runtime_id, correlation_id)?;
            let Some(home) = account.home.clone() else {
                return Err(default_login_stays("remove it", correlation_id));
            };
            let agents = self.agents.list(correlation_id)?;
            self.accounts.update(correlation_id, |state, book| {
                if live_sessions(book, &agents).contains_key(account_id) {
                    return Err(failure(
                        "accounts.in_use",
                        format!("An agent is running on the account \"{}\"", account.label),
                        correlation_id,
                    )
                    .with_remediation("Stop that agent, or move it to another account, first."));
                }
                driver.remove_home(&home, correlation_id)?;
                book.accounts
                    .retain(|account| account.account_id != account_id);
                if !book.manages(&account.runtime_id) {
                    book.accounts
                        .retain(|other| other.runtime_id != account.runtime_id);
                }
                let kept: HashSet<String> = book
                    .accounts
                    .iter()
                    .map(|account| account.account_id.clone())
                    .collect();
                book.current.retain(|_, id| kept.contains(id));
                book.pins.retain(|_, id| kept.contains(id));
                book.assigned.retain(|_, id| kept.contains(id));
                book.blocked.retain(|id, _| kept.contains(id));
                state.cache.retain(|id, _| kept.contains(id));
                state.handoff.retain(|_, id| kept.contains(id));
                Ok(())
            })?;
            self.accounts_view(correlation_id)
        })
    }

    /// Turns the account on or off: an account off takes no session.
    pub fn set_account_enabled(
        &self,
        account_id: &str,
        enabled: bool,
    ) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("set_account_enabled", Access::Write, |correlation_id| {
            self.accounts.update(correlation_id, |_, book| {
                let account = book
                    .accounts
                    .iter_mut()
                    .find(|account| account.account_id == account_id)
                    .ok_or_else(|| unknown_account(account_id, correlation_id))?;
                account.enabled = enabled;
                Ok(())
            })?;
            self.account_monitor.wake();
            self.accounts_view(correlation_id)
        })
    }

    /// Switches the account new sessions of its runtime start on.
    pub fn select_account(&self, account_id: &str) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("select_account", Access::Write, |correlation_id| {
            self.accounts.update(correlation_id, |_, book| {
                let account = book
                    .account(account_id)
                    .ok_or_else(|| unknown_account(account_id, correlation_id))?;
                if !account.enabled {
                    return Err(failure(
                        "accounts.disabled",
                        format!("The account \"{}\" is turned off", account.label),
                        correlation_id,
                    ));
                }
                let runtime_id = account.runtime_id.clone();
                book.current.insert(runtime_id, account_id.to_owned());
                Ok(())
            })?;
            self.accounts_view(correlation_id)
        })
    }

    /// Ties the Agent to one account of its runtime, or unties it. A running
    /// Agent moves when it is next idle.
    pub fn pin_account(
        &self,
        agent_id: &AgentId,
        account_id: Option<&str>,
    ) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("pin_account", Access::Write, |correlation_id| {
            let agent = self.agents.get(agent_id, correlation_id)?;
            self.accounts.update(correlation_id, |state, book| {
                state.handoff.remove(agent_id);
                let Some(account_id) = account_id else {
                    book.pins.remove(agent_id.as_str());
                    return Ok(());
                };
                let account = book
                    .account(account_id)
                    .ok_or_else(|| unknown_account(account_id, correlation_id))?;
                if account.runtime_id != agent.runtime_id().as_str() {
                    return Err(failure(
                        "accounts.runtime_mismatch",
                        format!(
                            "The account \"{}\" is of {}, not of the agent's {}",
                            account.label,
                            account.runtime_id,
                            agent.runtime_id().as_str()
                        ),
                        correlation_id,
                    ));
                }
                book.pins
                    .insert(agent_id.as_str().to_owned(), account_id.to_owned());
                Ok(())
            })?;
            self.account_monitor.wake();
            self.accounts_view(correlation_id)
        })
    }

    pub fn set_account_settings(
        &self,
        settings: AccountSettings,
    ) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("set_account_settings", Access::Write, |correlation_id| {
            if !settings.is_valid() {
                return Err(failure(
                    "accounts.invalid_settings",
                    "The threshold goes from 50 to 100 %, the margin from 0 to 50 % and the wait up to one day",
                    correlation_id,
                ));
            }
            self.accounts.update(correlation_id, |_, book| {
                book.settings = settings;
                Ok(())
            })?;
            self.account_monitor.wake();
            self.accounts_view(correlation_id)
        })
    }

    /// Asks the providers for the quota of `account_id`, or of every account,
    /// now.
    pub fn refresh_accounts(
        &self,
        account_id: Option<&str>,
    ) -> Result<CliAccountsView, CortexError> {
        self.run_use_case("refresh_accounts", Access::Write, |correlation_id| {
            let agents = self.agents.list(correlation_id)?;
            let ids: Vec<String> = match account_id {
                Some(account_id) => vec![self.account(account_id, correlation_id)?.account_id],
                None => self
                    .accounts
                    .open(correlation_id)?
                    .book
                    .iter()
                    .flat_map(|book| &book.accounts)
                    .map(|account| account.account_id.clone())
                    .collect(),
            };
            self.accounts
                .refresh(&agents, Some(&ids), self.clock.now(), correlation_id)?;
            self.accounts_view(correlation_id)
        })
    }

    /// One round of the account thread: the quotas due are read and the idle
    /// Agents that must move are moved.
    pub(crate) fn account_round(&self, correlation_id: &CorrelationId) {
        if !self.accounts.manages_any(correlation_id) {
            return;
        }
        let round = || -> Result<(), CortexError> {
            let agents = self.agents.list(correlation_id)?;
            self.accounts
                .refresh(&agents, None, self.clock.now(), correlation_id)?;
            let agents = self.agents.list(correlation_id)?;
            for step in self
                .accounts
                .moves(&agents, self.clock.now(), correlation_id)?
            {
                if let Err(error) = self.move_agent(&step) {
                    self.log.log(
                        LogRecord::new(
                            LogLevel::Warn,
                            MODULE,
                            "accounts.move_failed",
                            correlation_id,
                        )
                        .field("agent_id", step.agent_id.as_str())
                        .field("code", error.code())
                        .field("message", error.message()),
                    );
                }
            }
            Ok(())
        };
        if let Err(error) = round() {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "accounts.round_failed",
                    correlation_id,
                )
                .field("code", error.code())
                .field("message", error.message()),
            );
        }
    }

    /// Ends the idle Agent's session and starts another on the target account;
    /// nothing happens if the Agent took work meanwhile.
    fn move_agent(&self, step: &Move) -> Result<(), CortexError> {
        self.run_use_case("switch_account", Access::Write, |correlation_id| {
            let agent_id = &step.agent_id;
            let mut claimed = false;
            let requested = self.agents.request_stop_if(
                agent_id,
                |agent| {
                    claimed = agent.state() == AgentState::Ready
                        && self
                            .sessions
                            .claim_idle_release(agent_id, 0, self.clock.now());
                    claimed
                },
                &step.reason,
                correlation_id,
            );
            match requested {
                Ok(StopRequest::Stopping(_)) => {}
                Ok(StopRequest::AlreadyStopping(_) | StopRequest::Inactive(_)) => return Ok(()),
                Err(error) => {
                    if claimed {
                        self.sessions.cancel_idle_release(agent_id);
                    }
                    return Err(error);
                }
            }
            self.accounts
                .moving(step, self.clock.now(), correlation_id)?;
            self.close_session(agent_id, correlation_id)?;
            self.start_session(agent_id, &step.reason, correlation_id)?;
            self.log.log(
                LogRecord::new(
                    LogLevel::Info,
                    MODULE,
                    "agent.account_switched",
                    correlation_id,
                )
                .field("agent_id", agent_id.as_str())
                .field("account_id", step.to.as_str())
                .field("trigger", step.trigger.as_str()),
            );
            Ok(())
        })
    }
}

fn default_login_stays(what: &str, correlation_id: &CorrelationId) -> CortexError {
    failure(
        "accounts.default_login",
        format!("The default login is the CLI's own: Cortex does not {what}"),
        correlation_id,
    )
    .with_remediation("Use the CLI in your own terminal, or turn this account off here.")
}

#[cfg(test)]
mod tests;
