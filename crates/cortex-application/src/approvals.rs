//! The tool permission requests of the running turns (S13.1, ADR 0030). A
//! session of a runtime that declares `permission_prompts` reports each one;
//! [`cortex_domain::approval::assess`] classifies it against the Agent's
//! project folder. With Automatic Decisions on, a low-risk request is allowed
//! at once; every other one, and every one with it off, waits here for the
//! user. A waiting request is denied when its time runs out, when its turn
//! ends or its session does, and when the runtime withdraws it. Turning
//! Automatic Decisions on or off decides nothing that already waits. No
//! model's output answers a request: only this policy and the user.
//!
//! YOLO (ADR 0043) is the exception the user makes on purpose: while it is on,
//! every request of a Worker is allowed at once, whatever its risk, and what
//! already waits is allowed when it is turned on. It lives in memory only, so
//! each start of Cortex is safe again. An Orchestrator is still decided by its
//! role: it has no shell, and no switch gives it one.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use cortex_domain::agent::AgentRole;
use cortex_domain::agent_manager::AgentManager;
use cortex_domain::approval::{
    APPROVAL_TIMEOUT_SECS, PermissionAnswer, Risk, ToolRequest, assess_reading, is_cortex_bridge,
    orchestrator_answer,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::Event;
use cortex_domain::ids::{AgentId, CorrelationId, EventId, SessionId};
use cortex_domain::ports::{
    ClockPort, EventBusPort, IdPort, LogLevel, LogPort, LogRecord, ProjectRepository,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::session::SessionRegistry;
use cortex_domain::time::Timestamp;
use serde_json::{Value, json};

use crate::settings::SettingsBoard;
use crate::threads::os_thread;
use crate::{Access, CortexApi};

const MODULE: &str = "application.approvals";
const SOURCE: &str = "Approvals";
/// The decided requests kept for the screen, newest first.
const KEPT_DECIDED: usize = 50;
/// The most characters of what a request would do shown to people.
const MAX_SUMMARY_CHARS: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalState {
    Pending,
    Allowed,
    Denied,
}

impl ApprovalState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Allowed => "allowed",
            Self::Denied => "denied",
        }
    }
}

/// Who or what decided a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecidedBy {
    /// Automatic Decisions, for a low-risk request.
    Automatic,
    User,
    /// Nobody decided within [`APPROVAL_TIMEOUT_SECS`].
    Timeout,
    /// Its turn or its session ended first.
    TurnEnded,
    /// The runtime stopped waiting for it.
    Withdrawn,
    /// The Agent's role decided it (ADR 0035): an Orchestrator is allowed the
    /// Cortex tools and denied the rest, whatever the user or Automatic
    /// Decisions would say.
    Role,
    /// YOLO was on (ADR 0043): the user allowed every request in advance.
    Yolo,
}

impl DecidedBy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Automatic => "automatic",
            Self::User => "user",
            Self::Timeout => "timeout",
            Self::TurnEnded => "turn_ended",
            Self::Withdrawn => "withdrawn",
            Self::Role => "role",
            Self::Yolo => "yolo",
        }
    }
}

/// A permission request as the Approvals screen shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalView {
    pub approval_id: String,
    pub agent_id: AgentId,
    pub session_id: SessionId,
    pub tool: String,
    /// What the tool would do (its command, path or URL), redacted.
    pub summary: String,
    pub risk: Risk,
    /// The stable code of the rule that set the risk (`approval.*`).
    pub reason: &'static str,
    pub state: ApprovalState,
    pub decided_by: Option<DecidedBy>,
    pub requested_at: Timestamp,
    pub expires_at: Timestamp,
    pub decided_at: Option<Timestamp>,
}

struct Entry {
    view: ApprovalView,
    /// The runtime's id of the request, which the answer names.
    request_id: String,
}

pub(crate) struct Approvals {
    entries: Mutex<VecDeque<Entry>>,
    changed: Condvar,
    timeout: Mutex<Duration>,
    /// YOLO: never saved, so a start of Cortex always begins without it.
    yolo: AtomicBool,
    pub(crate) settings: Arc<SettingsBoard>,
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) projects: Arc<dyn ProjectRepository>,
    pub(crate) sessions: Arc<SessionRegistry>,
    pub(crate) events: Arc<dyn EventBusPort>,
    pub(crate) ids: Arc<dyn IdPort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) log: Arc<dyn LogPort>,
    pub(crate) api: Weak<CortexApi>,
    me: Weak<Approvals>,
}

/// What [`Approvals::new`] is built over.
pub(crate) struct ApprovalsDeps {
    pub(crate) settings: Arc<SettingsBoard>,
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) projects: Arc<dyn ProjectRepository>,
    pub(crate) sessions: Arc<SessionRegistry>,
    pub(crate) events: Arc<dyn EventBusPort>,
    pub(crate) ids: Arc<dyn IdPort>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) log: Arc<dyn LogPort>,
    pub(crate) api: Weak<CortexApi>,
}

impl Approvals {
    pub(crate) fn new(deps: ApprovalsDeps) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            entries: Mutex::default(),
            changed: Condvar::new(),
            timeout: Mutex::new(Duration::from_secs(APPROVAL_TIMEOUT_SECS)),
            yolo: AtomicBool::new(false),
            settings: deps.settings,
            agents: deps.agents,
            projects: deps.projects,
            sessions: deps.sessions,
            events: deps.events,
            ids: deps.ids,
            clock: deps.clock,
            log: deps.log,
            api: deps.api,
            me: me.clone(),
        })
    }

    /// How long the requests that arrive from now on wait for a person.
    #[cfg(test)]
    pub(crate) fn set_timeout(&self, timeout: Duration) {
        *lock(&self.timeout) = timeout;
    }

    /// A request of the session `session_id` of `agent_id` arrived. `role` is
    /// the Agent's when the session started: it cannot change during it.
    pub(crate) fn requested(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        role: AgentRole,
        request: ToolRequest,
        correlation_id: &CorrelationId,
    ) {
        if role == AgentRole::Orchestrator {
            self.requested_by_orchestrator(agent_id, session_id, &request, correlation_id);
            return;
        }
        let readable = self
            .api
            .upgrade()
            .map(|api| api.readable_folders(agent_id))
            .unwrap_or_default();
        let assessment = assess_reading(&request, &self.roots(agent_id, correlation_id), &readable);
        let automatic = self.settings.current().automatic_decisions;
        let now = self.clock.now();
        let timeout = *lock(&self.timeout);
        // The `cortex` command of collaboration and its skill need no click,
        // with Automatic Decisions on or off: the command asks Cortex, which
        // checks each call, and the skill is text Cortex wrote.
        let by_rule =
            is_cortex_bridge(assessment.reason) || (automatic && assessment.risk == Risk::Low);
        let allowed = by_rule || self.yolo();
        let view = ApprovalView {
            approval_id: format!("approval-{}", self.ids.new_id()),
            agent_id: agent_id.clone(),
            session_id: session_id.clone(),
            tool: request.tool.clone(),
            summary: self.summary(&request),
            risk: assessment.risk,
            reason: assessment.reason,
            state: if allowed {
                ApprovalState::Allowed
            } else {
                ApprovalState::Pending
            },
            decided_by: allowed.then_some(if by_rule {
                DecidedBy::Automatic
            } else {
                DecidedBy::Yolo
            }),
            requested_at: now,
            expires_at: Timestamp::from_unix_millis(
                now.as_unix_millis()
                    .saturating_add(i64::try_from(timeout.as_millis()).unwrap_or(i64::MAX)),
            ),
            decided_at: allowed.then_some(now),
        };
        self.keep(Entry {
            view: view.clone(),
            request_id: request.request_id.clone(),
        });
        self.record(&view, correlation_id);
        if allowed {
            self.answer(
                &view,
                &request.request_id,
                &PermissionAnswer::Allow,
                correlation_id,
            );
            return;
        }
        self.publish("approval.requested", &view, correlation_id);
        self.expire_after(view.approval_id, timeout, correlation_id.clone());
    }

    /// An Orchestrator's request is decided here and now by its role (ADR
    /// 0035), never by the user: a Cortex tool is allowed (the MCP server's own
    /// permission policy then decides what the call may do) and everything else
    /// is denied, recorded and shown, so the user sees what was refused.
    fn requested_by_orchestrator(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        request: &ToolRequest,
        correlation_id: &CorrelationId,
    ) {
        let answer = orchestrator_answer(request, &self.roots(agent_id, correlation_id));
        let allowed = answer == PermissionAnswer::Allow;
        let now = self.clock.now();
        let view = ApprovalView {
            approval_id: format!("approval-{}", self.ids.new_id()),
            agent_id: agent_id.clone(),
            session_id: session_id.clone(),
            tool: request.tool.clone(),
            summary: self.summary(request),
            risk: if allowed { Risk::Low } else { Risk::High },
            reason: if allowed {
                "approval.orchestrator_allowed"
            } else {
                "approval.orchestrator_not_permitted"
            },
            state: if allowed {
                ApprovalState::Allowed
            } else {
                ApprovalState::Denied
            },
            decided_by: Some(DecidedBy::Role),
            requested_at: now,
            expires_at: now,
            decided_at: Some(now),
        };
        if !allowed {
            self.keep(Entry {
                view: view.clone(),
                request_id: request.request_id.clone(),
            });
            self.record(&view, correlation_id);
        }
        self.answer(&view, &request.request_id, &answer, correlation_id);
        if !allowed {
            self.publish("approval.decided", &view, correlation_id);
        }
    }

    /// Whether YOLO is on.
    pub(crate) fn yolo(&self) -> bool {
        self.yolo.load(Ordering::SeqCst)
    }

    /// Turns YOLO on or off. Turning it on allows what already waits (a person
    /// who bypasses the questions does not want one left open); turning it off
    /// decides nothing. Returns how many waiting requests were allowed.
    pub(crate) fn set_yolo(&self, on: bool, correlation_id: &CorrelationId) -> usize {
        self.yolo.store(on, Ordering::SeqCst);
        if !on {
            return 0;
        }
        let released = self.settle(|_| true, ApprovalState::Allowed, DecidedBy::Yolo);
        for (view, request_id) in &released {
            self.answer(view, request_id, &PermissionAnswer::Allow, correlation_id);
            self.record(view, correlation_id);
            self.publish("approval.decided", view, correlation_id);
        }
        released.len()
    }

    /// The user's decision on a waiting request.
    pub(crate) fn decide(
        &self,
        approval_id: &str,
        allow: bool,
        correlation_id: &CorrelationId,
    ) -> Result<ApprovalView, CortexError> {
        let (state, answer) = if allow {
            (ApprovalState::Allowed, PermissionAnswer::Allow)
        } else {
            (
                ApprovalState::Denied,
                PermissionAnswer::Deny {
                    message: "The user denied this in Cortex.".to_owned(),
                },
            )
        };
        let Some((view, request_id)) = self
            .settle(
                |entry| entry.view.approval_id == approval_id,
                state,
                DecidedBy::User,
            )
            .pop()
        else {
            let known = lock(&self.entries)
                .iter()
                .any(|entry| entry.view.approval_id == approval_id);
            return Err(if known {
                CortexError::new(
                    "approval.already_decided",
                    ErrorCategory::User,
                    format!("Approval {approval_id} was already decided"),
                    correlation_id,
                )
                .with_remediation("Refresh the approvals.")
            } else {
                CortexError::new(
                    "approval.not_found",
                    ErrorCategory::User,
                    format!("Approval {approval_id} does not exist"),
                    correlation_id,
                )
                .with_remediation("Refresh the approvals.")
            });
        };
        self.answer(&view, &request_id, &answer, correlation_id);
        self.record(&view, correlation_id);
        self.publish("approval.decided", &view, correlation_id);
        Ok(view)
    }

    /// The turn (or the whole session) of `session_id` ended: what still
    /// waits is denied. The runtime no longer waits, so nothing is sent.
    pub(crate) fn turn_ended(&self, session_id: &SessionId, correlation_id: &CorrelationId) {
        let ended = self.settle(
            |entry| &entry.view.session_id == session_id,
            ApprovalState::Denied,
            DecidedBy::TurnEnded,
        );
        for (view, _) in ended {
            self.record(&view, correlation_id);
            self.publish("approval.decided", &view, correlation_id);
        }
    }

    /// The runtime stopped waiting for `request_id`.
    pub(crate) fn withdrawn(
        &self,
        session_id: &SessionId,
        request_id: &str,
        correlation_id: &CorrelationId,
    ) {
        let withdrawn = self.settle(
            |entry| &entry.view.session_id == session_id && entry.request_id == request_id,
            ApprovalState::Denied,
            DecidedBy::Withdrawn,
        );
        for (view, _) in withdrawn {
            self.record(&view, correlation_id);
            self.publish("approval.decided", &view, correlation_id);
        }
    }

    /// The waiting requests first, oldest first, then the decided ones,
    /// newest first.
    pub(crate) fn list(&self) -> Vec<ApprovalView> {
        let entries = lock(&self.entries);
        let mut pending: Vec<ApprovalView> = entries
            .iter()
            .filter(|entry| entry.view.state == ApprovalState::Pending)
            .map(|entry| entry.view.clone())
            .collect();
        pending.reverse();
        pending.extend(
            entries
                .iter()
                .filter(|entry| entry.view.state != ApprovalState::Pending)
                .map(|entry| entry.view.clone()),
        );
        pending
    }

    /// Newest first; the decided ones beyond [`KEPT_DECIDED`] are dropped.
    fn keep(&self, entry: Entry) {
        let mut entries = lock(&self.entries);
        entries.push_front(entry);
        let mut decided = 0;
        entries.retain(|entry| {
            if entry.view.state == ApprovalState::Pending {
                return true;
            }
            decided += 1;
            decided <= KEPT_DECIDED
        });
    }

    /// Decides every waiting entry `which` selects as `state`; returns them
    /// with the runtime's request id.
    fn settle(
        &self,
        which: impl Fn(&Entry) -> bool,
        state: ApprovalState,
        decided_by: DecidedBy,
    ) -> Vec<(ApprovalView, String)> {
        let now = self.clock.now();
        let mut entries = lock(&self.entries);
        let settled = entries
            .iter_mut()
            .filter(|entry| entry.view.state == ApprovalState::Pending && which(entry))
            .map(|entry| {
                entry.view.state = state;
                entry.view.decided_by = Some(decided_by);
                entry.view.decided_at = Some(now);
                (entry.view.clone(), entry.request_id.clone())
            })
            .collect();
        drop(entries);
        self.changed.notify_all();
        settled
    }

    /// Denies `approval_id` once `timeout` passed, unless it was decided.
    fn expire_after(&self, approval_id: String, timeout: Duration, correlation_id: CorrelationId) {
        let me = self.me.clone();
        let (waited_id, call_id) = (approval_id.clone(), correlation_id.clone());
        let started = os_thread(
            "cortex-approval-timeout",
            Box::new(move || {
                let (approval_id, correlation_id) = (waited_id, call_id);
                let Some(approvals) = me.upgrade() else {
                    return;
                };
                let entries = lock(&approvals.entries);
                let (entries, _) = approvals
                    .changed
                    .wait_timeout_while(entries, timeout, |entries| {
                        entries.iter().any(|entry| {
                            entry.view.approval_id == approval_id
                                && entry.view.state == ApprovalState::Pending
                        })
                    })
                    .unwrap_or_else(PoisonError::into_inner);
                drop(entries);
                let expired = approvals.settle(
                    |entry| entry.view.approval_id == approval_id,
                    ApprovalState::Denied,
                    DecidedBy::Timeout,
                );
                for (view, request_id) in expired {
                    let answer = PermissionAnswer::Deny {
                        message: format!(
                            "Nobody approved this in Cortex within {} s.",
                            timeout.as_secs()
                        ),
                    };
                    approvals.answer(&view, &request_id, &answer, &correlation_id);
                    approvals.record(&view, &correlation_id);
                    approvals.publish("approval.decided", &view, &correlation_id);
                }
            }),
        );
        if let Err(error) = started {
            // Without its timer the request would wait forever: deny it now.
            self.log.log(
                LogRecord::new(
                    LogLevel::Error,
                    MODULE,
                    "approval.timer_refused",
                    &correlation_id,
                )
                .field("reason", error.to_string()),
            );
            self.settle(
                |entry| entry.view.approval_id == approval_id,
                ApprovalState::Denied,
                DecidedBy::Timeout,
            );
        }
    }

    /// Sends `answer` to the session of `view`, if it is still the Agent's.
    fn answer(
        &self,
        view: &ApprovalView,
        request_id: &str,
        answer: &PermissionAnswer,
        correlation_id: &CorrelationId,
    ) {
        let runtime = self
            .sessions
            .is_current(&view.agent_id, &view.session_id)
            .then(|| self.sessions.active_runtime(&view.agent_id))
            .flatten();
        let Some(runtime) = runtime else {
            return;
        };
        if let Err(error) = runtime.answer_permission(request_id, answer, correlation_id) {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "approval.not_answered",
                    correlation_id,
                )
                .field("approval_id", view.approval_id.clone())
                .field("agent_id", view.agent_id.as_str())
                .field("code", error.code())
                .field("message", error.message().to_owned()),
            );
        }
    }

    /// The folders the Agent's turns may use: its project's root. A runtime
    /// that declared both `permission_prompts` and `workspace_isolation`
    /// would need the Task's worktree too; none does (ADR 0030).
    fn roots(&self, agent_id: &AgentId, correlation_id: &CorrelationId) -> Vec<PathBuf> {
        self.agents
            .get(agent_id, correlation_id)
            .ok()
            .and_then(|agent| self.projects.get(agent.project_id(), correlation_id).ok())
            .flatten()
            .map(|project| vec![project.root_path().to_path_buf()])
            .unwrap_or_default()
    }

    fn summary(&self, request: &ToolRequest) -> String {
        let input = &request.input;
        let what = [
            "command",
            "file_path",
            "notebook_path",
            "path",
            "url",
            "pattern",
            "query",
        ]
        .iter()
        .find_map(|field| input[*field].as_str())
        .map(str::to_owned)
        .or_else(|| request.blocked_path.clone())
        .or_else(|| request.description.clone())
        .unwrap_or_default();
        let redactor = self
            .api
            .upgrade()
            .map_or_else(|| Redactor::new([]), |api| api.redactor());
        redactor
            .redact(&what)
            .chars()
            .take(MAX_SUMMARY_CHARS)
            .collect()
    }

    fn record(&self, view: &ApprovalView, correlation_id: &CorrelationId) {
        let mut record = LogRecord::new(
            LogLevel::Info,
            MODULE,
            match view.state {
                ApprovalState::Pending => "approval.requested",
                ApprovalState::Allowed => "approval.allowed",
                ApprovalState::Denied => "approval.denied",
            },
            correlation_id,
        )
        .field("approval_id", view.approval_id.clone())
        .field("agent_id", view.agent_id.as_str())
        .field("tool", view.tool.clone())
        .field("risk", view.risk.as_str())
        .field("reason", view.reason);
        if let Some(decided_by) = view.decided_by {
            record = record.field("decided_by", decided_by.as_str());
        }
        self.log.log(record);
    }

    fn publish(
        &self,
        event_type: &'static str,
        view: &ApprovalView,
        correlation_id: &CorrelationId,
    ) {
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload: payload(view),
        });
    }
}

fn payload(view: &ApprovalView) -> Value {
    json!({
        "approval_id": view.approval_id,
        "agent_id": view.agent_id.as_str(),
        "tool": view.tool,
        "risk": view.risk.as_str(),
        "state": view.state.as_str(),
        "decided_by": view.decided_by.map(DecidedBy::as_str),
    })
}

impl CortexApi {
    /// The permission requests that wait for the user, then the latest
    /// decided ones.
    pub fn list_approvals(&self) -> Result<Vec<ApprovalView>, CortexError> {
        self.run_use_case("list_approvals", Access::Read, |_| {
            Ok(self.approvals.list())
        })
    }

    /// Whether YOLO is on (ADR 0043).
    pub fn yolo(&self) -> bool {
        self.approvals.yolo()
    }

    /// Turns YOLO on or off, for the desktop only (no MCP tool does it): every
    /// permission request of a Worker is allowed at once while it is on, and
    /// what waits is allowed when it is turned on. It is never saved, so the
    /// next start of Cortex is without it. Returns the new state.
    pub fn set_yolo(&self, enabled: bool) -> Result<bool, CortexError> {
        self.run_use_case("set_yolo", Access::Write, |correlation_id| {
            let released = self.approvals.set_yolo(enabled, correlation_id);
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    if enabled { "yolo.enabled" } else { "yolo.disabled" },
                    correlation_id,
                )
                .field("released", released as u32),
            );
            self.publish(
                "yolo.changed",
                SOURCE,
                correlation_id,
                json!({ "enabled": enabled, "released": released }),
            );
            Ok(enabled)
        })
    }

    /// The user allows or denies a waiting request; only the desktop may.
    pub fn decide_approval(
        &self,
        approval_id: &str,
        allow: bool,
    ) -> Result<ApprovalView, CortexError> {
        self.run_use_case("decide_approval", Access::Write, |correlation_id| {
            self.approvals.decide(approval_id, allow, correlation_id)
        })
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
