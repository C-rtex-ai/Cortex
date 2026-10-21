//! Who asks the Core for a use case, and through which surface (ADR 0008).
//! The Core resolves the caller from a credential and decides what it may do;
//! a surface only passes the context along.

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::hook::HookOrigin;
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::permission::CallerKind;

use crate::{CortexApi, failure_record};

/// The surface a call came in through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Desktop,
    Mcp,
    /// The Hooks Engine, running the action of a hook (TODO 11.1).
    Hook,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Mcp => "mcp",
            Self::Hook => "hook",
        }
    }
}

/// Who is asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// The person who owns this Cortex installation.
    User,
    /// An Agent, through the credential of one of its Sessions.
    Agent {
        agent_id: AgentId,
        session_id: SessionId,
    },
    /// A remote MCP client the user authorized through OAuth (ADR 0010): it
    /// holds a live access token. It may do what the user may.
    Client { client_id: String },
    /// A hook running its action (TODO 11.1). `origin` is the chain of hooks
    /// up to this one: what it creates carries it (TODO 11.2).
    Hook { origin: HookOrigin },
}

impl Caller {
    pub fn kind(&self) -> CallerKind {
        match self {
            Self::User | Self::Client { .. } => CallerKind::User,
            Self::Agent { .. } => CallerKind::Agent,
            Self::Hook { .. } => CallerKind::Hook,
        }
    }

    /// `user`, `agent:<agent_id>`, `client:<client_id>` or `hook:<name>`
    /// (the last hook of the chain), for log records.
    pub(crate) fn describe(&self) -> String {
        match self {
            Self::User => "user".to_owned(),
            Self::Agent { agent_id, .. } => format!("agent:{agent_id}"),
            Self::Client { client_id } => format!("client:{client_id}"),
            Self::Hook { origin } => {
                format!("hook:{}", origin.hooks().last().map_or("", String::as_str))
            }
        }
    }
}

/// The caller of a use case and the surface it came through. It has no public
/// constructor: [`crate::CortexApi::authenticate`] creates the one of an
/// external surface, and the desktop's is private to the Core.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallContext {
    origin: Origin,
    caller: Caller,
}

impl CallContext {
    /// The desktop window: its user, the owner of the installation.
    pub(crate) const DESKTOP: Self = Self {
        origin: Origin::Desktop,
        caller: Caller::User,
    };

    pub(crate) fn new(origin: Origin, caller: Caller) -> Self {
        Self { origin, caller }
    }

    /// The context of a hook's action: its caller has the `hook` permissions
    /// and carries the chain of hooks.
    pub(crate) fn hook(origin: HookOrigin) -> Self {
        Self {
            origin: Origin::Hook,
            caller: Caller::Hook { origin },
        }
    }

    /// The chain of hooks behind the call, if a hook makes it.
    pub(crate) fn hook_origin(&self) -> Option<&HookOrigin> {
        match &self.caller {
            Caller::Hook { origin } => Some(origin),
            Caller::User | Caller::Agent { .. } | Caller::Client { .. } => None,
        }
    }

    pub fn origin(&self) -> Origin {
        self.origin
    }

    pub fn caller(&self) -> &Caller {
        &self.caller
    }
}

impl CortexApi {
    /// Refuses a call whose arguments do not fit the surface's schema, before
    /// any use case runs: `validation.invalid_arguments`, with a correlation
    /// id of its own, logged like a failed use case under `operation` (the
    /// surface's name for the call).
    pub fn reject_arguments(
        &self,
        context: &CallContext,
        operation: &str,
        message: String,
        remediation: String,
    ) -> CortexError {
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let error = CortexError::new(
            "validation.invalid_arguments",
            ErrorCategory::User,
            message,
            &correlation_id,
        )
        .with_remediation(remediation);
        self.log.log(failure_record(
            operation,
            &error,
            context.origin(),
            Some(context.caller()),
        ));
        error
    }
}
