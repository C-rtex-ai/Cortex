use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{AgentId, CorrelationId, ExecutionId, ProjectId, RuntimeId};
use crate::lifecycle::AgentState;
use crate::name::DisplayName;
use crate::time::Timestamp;

const MAX_ENTRIES: usize = 32;
const MAX_KEY_CHARS: usize = 64;
const MAX_VALUE_CHARS: usize = 1024;

/// Settings of an Agent that only its runtime adapter interprets; the Core
/// treats them as opaque. It is persisted and logged as is, so it must NEVER
/// hold secrets.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(try_from = "BTreeMap<String, String>")]
pub struct AgentConfig(BTreeMap<String, String>);

impl AgentConfig {
    pub fn parse(
        entries: BTreeMap<String, String>,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        Self::try_from(entries).map_err(|problem| {
            CortexError::new(
                "validation.invalid_config",
                ErrorCategory::User,
                format!("Invalid agent config: {problem}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Use at most {MAX_ENTRIES} entries, with keys of 1 to {MAX_KEY_CHARS} characters \
                 from a-z, 0-9, '_', '.' and '-', and values of at most {MAX_VALUE_CHARS} \
                 characters. Do not store secrets in the config."
            ))
        })
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl TryFrom<BTreeMap<String, String>> for AgentConfig {
    type Error = String;

    fn try_from(entries: BTreeMap<String, String>) -> Result<Self, String> {
        if entries.len() > MAX_ENTRIES {
            return Err(format!(
                "{} entries given, at most {MAX_ENTRIES} are allowed",
                entries.len()
            ));
        }
        for (key, value) in &entries {
            let key_is_valid = (1..=MAX_KEY_CHARS).contains(&key.len())
                && key.bytes().all(|byte| {
                    byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || matches!(byte, b'_' | b'.' | b'-')
                });
            if !key_is_valid {
                return Err(format!(
                    "key {key:?} must have 1 to {MAX_KEY_CHARS} characters from a-z, 0-9, '_', '.' and '-'"
                ));
            }
            if value.chars().count() > MAX_VALUE_CHARS || value.contains('\0') {
                return Err(format!(
                    "value of {key:?} must have at most {MAX_VALUE_CHARS} characters and no NUL"
                ));
            }
        }
        Ok(Self(entries))
    }
}

/// Whether an Agent outlives the process that created it. `Ephemeral` arrives
/// with the Agent spawning of S23; until then every Agent is persistent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LifecyclePolicy {
    #[default]
    Persistent,
}

/// Who created an Agent. `Spawned` arrives with S23; until then only users
/// create Agents.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentOrigin {
    #[default]
    User,
}

/// What an Agent is for (ADR 0035). A `Worker` does the work: it reads and
/// changes the project, runs commands and takes Tasks. An `Orchestrator` only
/// coordinates: it creates and configures Workers and exchanges messages, and
/// has no tool to read, change or run anything in the project. The restriction
/// is enforced by the Core (the permission policy, the answer to every tool
/// request) and by the runtime's own flags, never by a prompt alone. Absent in
/// records written before it existed (`Worker`), so `schema_version` is
/// unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentRole {
    #[default]
    Worker,
    Orchestrator,
}

impl AgentRole {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::Orchestrator => "orchestrator",
        }
    }

    /// For `skip_serializing_if`: a Worker's record carries no `role`, so the
    /// file of an installation that never uses the role does not change.
    pub fn is_worker(&self) -> bool {
        *self == Self::Worker
    }
}

/// How an Agent's runtime is driven (ADR 0006). `Structured` is the protocol of
/// the S4 runtime: Cortex sends messages and reads normalized output.
/// `Terminal` runs the CLI's own interactive interface in a pseudoconsole,
/// drawn in the Agent card; it has no structured console or input. It can only
/// change while the Agent has no live session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InteractionMode {
    #[default]
    Structured,
    Terminal,
}

impl InteractionMode {
    /// Where the operator reads why the runtime ended by itself: the
    /// remediation of `runtime.exited_unexpectedly` (ADR 0006).
    pub fn exit_remediation(self) -> &'static str {
        match self {
            Self::Structured => "Look at the agent's output for the reason, then start it again.",
            Self::Terminal => {
                "Look at the agent's terminal in its card for the reason, then start it again."
            }
        }
    }
}

/// Why an Agent entered `FAILED` or `CRASHED`: the stable code and the
/// operator message of the error that caused it, bounded, never an output
/// dump. Kept until the next start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentFailure {
    code: String,
    message: String,
}

impl AgentFailure {
    const MAX_MESSAGE_CHARS: usize = 1024;

    pub fn from_error(error: &CortexError) -> Self {
        Self {
            code: error.code().to_owned(),
            message: error
                .message()
                .chars()
                .take(Self::MAX_MESSAGE_CHARS)
                .collect(),
        }
    }

    pub fn code(&self) -> &str {
        &self.code
    }

    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Validated input of an Agent creation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentDraft {
    pub display_name: DisplayName,
    pub project_id: ProjectId,
    pub runtime_id: RuntimeId,
    pub config: AgentConfig,
    pub interaction: InteractionMode,
    pub role: AgentRole,
}

/// Immutable snapshot of an Agent. Holders cannot change it: the next state or
/// definition is a new value produced only inside this crate, by
/// `AgentManager`, which owns Agent state (Plan §9.1.1). `agent_id` and
/// `runtime_id` never change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    agent_id: AgentId,
    display_name: DisplayName,
    project_id: ProjectId,
    runtime_id: RuntimeId,
    config: AgentConfig,
    /// Absent in records written before it existed (`Structured`), so
    /// `schema_version` is unchanged.
    #[serde(default)]
    interaction: InteractionMode,
    /// Absent in records written before it existed and in a Worker's.
    #[serde(default, skip_serializing_if = "AgentRole::is_worker")]
    role: AgentRole,
    state: AgentState,
    lifecycle_policy: LifecyclePolicy,
    origin: AgentOrigin,
    created_at: Timestamp,
    updated_at: Timestamp,
    /// Set exactly while the Agent is `FAILED` or `CRASHED`. Absent in
    /// records written before it existed, so `schema_version` is unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_failure: Option<AgentFailure>,
    /// The attempt of a Task the Agent hosts: set exactly while it is `BUSY`
    /// (I-A6). Absent in records written before it existed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    current_execution_id: Option<ExecutionId>,
}

impl Agent {
    pub fn create(agent_id: AgentId, draft: AgentDraft, now: Timestamp) -> Self {
        Self {
            agent_id,
            display_name: draft.display_name,
            project_id: draft.project_id,
            runtime_id: draft.runtime_id,
            config: draft.config,
            interaction: draft.interaction,
            role: draft.role,
            state: AgentState::Created,
            lifecycle_policy: LifecyclePolicy::default(),
            origin: AgentOrigin::default(),
            created_at: now,
            updated_at: now,
            last_failure: None,
            current_execution_id: None,
        }
    }

    /// The error every layer reports for an id that names no stored Agent.
    pub fn not_found_error(agent_id: &AgentId, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            "agent.not_found",
            ErrorCategory::User,
            format!("Agent {agent_id} does not exist"),
            correlation_id,
        )
        .with_remediation("Refresh the agent list; the agent may have been removed.")
    }

    pub fn agent_id(&self) -> &AgentId {
        &self.agent_id
    }

    pub fn display_name(&self) -> &DisplayName {
        &self.display_name
    }

    pub fn project_id(&self) -> &ProjectId {
        &self.project_id
    }

    pub fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    pub fn config(&self) -> &AgentConfig {
        &self.config
    }

    pub fn interaction(&self) -> InteractionMode {
        self.interaction
    }

    pub fn role(&self) -> AgentRole {
        self.role
    }

    pub fn state(&self) -> AgentState {
        self.state
    }

    pub fn lifecycle_policy(&self) -> LifecyclePolicy {
        self.lifecycle_policy
    }

    pub fn origin(&self) -> AgentOrigin {
        self.origin
    }

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }

    pub fn updated_at(&self) -> Timestamp {
        self.updated_at
    }

    /// Why the Agent is `FAILED` or `CRASHED`; `None` in every other state.
    pub fn last_failure(&self) -> Option<&AgentFailure> {
        self.last_failure.as_ref()
    }

    /// The attempt the Agent hosts; `Some` exactly while it is `BUSY`.
    pub fn current_execution_id(&self) -> Option<&ExecutionId> {
        self.current_execution_id.as_ref()
    }

    /// The caller must have validated the transition with
    /// [`AgentState::transition_to`], give a failure exactly when `state` is
    /// `FAILED` or `CRASHED` and an execution exactly when it is `BUSY`.
    pub(crate) fn with_state(
        &self,
        state: AgentState,
        failure: Option<AgentFailure>,
        execution: Option<ExecutionId>,
        now: Timestamp,
    ) -> Self {
        Self {
            state,
            updated_at: now,
            last_failure: failure,
            current_execution_id: execution,
            ..self.clone()
        }
    }

    /// Replaces the given parts of the definition; `None` keeps the current one.
    pub(crate) fn with_definition(
        &self,
        display_name: Option<DisplayName>,
        config: Option<AgentConfig>,
        interaction: Option<InteractionMode>,
        role: Option<AgentRole>,
        now: Timestamp,
    ) -> Self {
        let mut next = self.clone();
        if let Some(display_name) = display_name {
            next.display_name = display_name;
        }
        if let Some(config) = config {
            next.config = config;
        }
        if let Some(interaction) = interaction {
            next.interaction = interaction;
        }
        if let Some(role) = role {
            next.role = role;
        }
        next.updated_at = now;
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::IdPort;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-1".to_owned()
        }
    }

    fn correlation_id() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn entries<const N: usize>(pairs: [(&str, &str); N]) -> BTreeMap<String, String> {
        pairs
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value.to_owned()))
            .collect()
    }

    fn name(raw: &str) -> DisplayName {
        DisplayName::try_from(raw.to_owned()).unwrap()
    }

    fn draft() -> AgentDraft {
        AgentDraft {
            display_name: name("Reviewer"),
            project_id: ProjectId::from_string("project-1"),
            runtime_id: RuntimeId::parse("test-runtime", &correlation_id()).unwrap(),
            config: AgentConfig::parse(entries([("model", "fast")]), &correlation_id()).unwrap(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        }
    }

    fn agent() -> Agent {
        Agent::create(
            AgentId::from_string("agent-1"),
            draft(),
            Timestamp::from_unix_millis(1_000),
        )
    }

    fn config_error(config: BTreeMap<String, String>) -> CortexError {
        AgentConfig::parse(config, &correlation_id()).expect_err("config must be rejected")
    }

    #[test]
    fn a_new_agent_is_created_persistent_user_owned_and_not_started() {
        let agent = agent();

        assert_eq!(agent.agent_id().as_str(), "agent-1");
        assert_eq!(agent.state(), AgentState::Created);
        assert_eq!(agent.lifecycle_policy(), LifecyclePolicy::Persistent);
        assert_eq!(agent.origin(), AgentOrigin::User);
        assert_eq!(agent.created_at(), Timestamp::from_unix_millis(1_000));
        assert_eq!(agent.updated_at(), agent.created_at());
        assert_eq!(agent.config().get("model"), Some("fast"));
    }

    #[test]
    fn the_not_found_error_is_a_user_error_that_names_the_agent_and_says_how_to_recover() {
        let error = Agent::not_found_error(&AgentId::from_string("agent-9"), &correlation_id());

        assert_eq!(error.code(), "agent.not_found");
        assert_eq!(error.category(), ErrorCategory::User);
        assert_eq!(error.message(), "Agent agent-9 does not exist");
        assert_eq!(
            error.remediation(),
            Some("Refresh the agent list; the agent may have been removed.")
        );
        assert_eq!(error.correlation_id().as_str(), "corr-1");
    }

    #[test]
    fn changing_the_state_returns_a_new_snapshot_and_keeps_the_old_one() {
        let before = agent();
        let after = before.with_state(
            AgentState::Starting,
            None,
            None,
            Timestamp::from_unix_millis(2_000),
        );

        assert_eq!(before, agent());
        assert_eq!(after.state(), AgentState::Starting);
        assert_eq!(after.updated_at(), Timestamp::from_unix_millis(2_000));
        assert_eq!(after.created_at(), before.created_at());
        assert_eq!(after.agent_id(), before.agent_id());
    }

    #[test]
    fn renaming_keeps_the_identity_and_the_previous_snapshot_is_unchanged() {
        let before = agent();
        let after = before.with_definition(
            Some(name("Renamed")),
            None,
            None,
            None,
            Timestamp::from_unix_millis(3_000),
        );

        assert_eq!(before.display_name().as_str(), "Reviewer");
        assert_eq!(after.display_name().as_str(), "Renamed");
        assert_eq!(after.agent_id(), before.agent_id());
        assert_eq!(after.runtime_id(), before.runtime_id());
        assert_eq!(after.config(), before.config());
        assert_eq!(after.updated_at(), Timestamp::from_unix_millis(3_000));
    }

    #[test]
    fn replacing_only_the_config_keeps_the_name() {
        let config = AgentConfig::parse(entries([("model", "deep")]), &correlation_id()).unwrap();

        let after = agent().with_definition(
            None,
            Some(config),
            None,
            None,
            Timestamp::from_unix_millis(3_000),
        );

        assert_eq!(after.display_name().as_str(), "Reviewer");
        assert_eq!(after.config().get("model"), Some("deep"));
    }

    #[test]
    fn round_trips_through_json_with_every_field() {
        let agent = agent().with_state(
            AgentState::Starting,
            None,
            None,
            Timestamp::from_unix_millis(2_000),
        );

        let json = serde_json::to_value(&agent).unwrap();
        assert_eq!(json["state"], "STARTING");
        assert_eq!(json["lifecycle_policy"], "persistent");
        assert_eq!(json["origin"], "user");
        assert_eq!(json["config"]["model"], "fast");
        assert_eq!(json["interaction"], "structured");
        assert!(json.get("current_execution_id").is_none());

        assert_eq!(serde_json::from_value::<Agent>(json).unwrap(), agent);
    }

    #[test]
    fn a_busy_agent_keeps_its_execution_and_leaving_busy_clears_it() {
        let busy = agent().with_state(
            AgentState::Busy,
            None,
            Some(ExecutionId::from_string("exec-1")),
            Timestamp::from_unix_millis(2_000),
        );

        let json = serde_json::to_value(&busy).unwrap();
        assert_eq!(json["current_execution_id"], "exec-1");
        assert_eq!(serde_json::from_value::<Agent>(json).unwrap(), busy);

        let ready = busy.with_state(
            AgentState::Ready,
            None,
            None,
            Timestamp::from_unix_millis(3_000),
        );
        assert_eq!(ready.current_execution_id(), None);
    }

    #[test]
    fn the_interaction_mode_is_chosen_at_creation_changed_by_an_update_and_defaults_when_absent() {
        let terminal = Agent::create(
            AgentId::from_string("agent-2"),
            AgentDraft {
                interaction: InteractionMode::Terminal,
                ..draft()
            },
            Timestamp::from_unix_millis(1_000),
        );
        assert_eq!(agent().interaction(), InteractionMode::Structured);
        assert_eq!(terminal.interaction(), InteractionMode::Terminal);
        assert_eq!(
            serde_json::to_value(&terminal).unwrap()["interaction"],
            "terminal"
        );

        let switched = agent().with_definition(
            None,
            None,
            Some(InteractionMode::Terminal),
            None,
            Timestamp::from_unix_millis(3_000),
        );
        assert_eq!(switched.interaction(), InteractionMode::Terminal);
        assert_eq!(switched.display_name(), agent().display_name());

        let mut stored = serde_json::to_value(agent()).unwrap();
        stored.as_object_mut().unwrap().remove("interaction");
        assert_eq!(
            serde_json::from_value::<Agent>(stored)
                .unwrap()
                .interaction(),
            InteractionMode::Structured,
            "a record written before the field existed is structured"
        );
        assert!(serde_json::from_str::<InteractionMode>(r#""pty""#).is_err());
    }

    #[test]
    fn an_agent_is_a_worker_unless_created_or_updated_as_an_orchestrator() {
        let worker = agent();
        assert_eq!(worker.role(), AgentRole::Worker);

        let orchestrator = Agent::create(
            AgentId::from_string("agent-3"),
            AgentDraft {
                role: AgentRole::Orchestrator,
                ..draft()
            },
            Timestamp::from_unix_millis(1_000),
        );
        assert_eq!(orchestrator.role(), AgentRole::Orchestrator);

        let promoted = worker.with_definition(
            None,
            None,
            None,
            Some(AgentRole::Orchestrator),
            Timestamp::from_unix_millis(3_000),
        );
        assert_eq!(promoted.role(), AgentRole::Orchestrator);
        assert_eq!(promoted.display_name(), worker.display_name());
        let kept =
            promoted.with_definition(None, None, None, None, Timestamp::from_unix_millis(4_000));
        assert_eq!(kept.role(), AgentRole::Orchestrator, "None keeps the role");
        assert_eq!(
            worker.role(),
            AgentRole::Worker,
            "the old snapshot is unchanged"
        );
    }

    /// ADR 0035: a Worker's record is what it was before the role existed, so
    /// an installation that never uses it keeps its file as it is; an
    /// Orchestrator's carries the role, and a record without one is a Worker.
    #[test]
    fn the_role_is_persisted_only_for_an_orchestrator_and_a_record_without_one_is_a_worker() {
        let worker_json = serde_json::to_value(agent()).unwrap();
        assert!(worker_json.get("role").is_none());
        assert_eq!(
            serde_json::from_value::<Agent>(worker_json).unwrap().role(),
            AgentRole::Worker
        );

        let orchestrator = agent().with_definition(
            None,
            None,
            None,
            Some(AgentRole::Orchestrator),
            Timestamp::from_unix_millis(3_000),
        );
        let json = serde_json::to_value(&orchestrator).unwrap();
        assert_eq!(json["role"], "orchestrator");
        assert_eq!(serde_json::from_value::<Agent>(json).unwrap(), orchestrator);

        for role in [AgentRole::Worker, AgentRole::Orchestrator] {
            let json = serde_json::to_string(&role).unwrap();
            assert_eq!(json, format!("\"{}\"", role.as_str()));
        }
        assert!(serde_json::from_str::<AgentRole>(r#""coder""#).is_err());
    }

    #[test]
    fn config_accepts_the_documented_limits() {
        let at_limit: BTreeMap<_, _> = (0..32)
            .map(|index| (format!("key.{index}"), "é".repeat(1024)))
            .collect();

        let config = AgentConfig::parse(at_limit, &correlation_id()).unwrap();

        assert_eq!(config.iter().count(), 32);
        assert!(!config.is_empty());
        assert!(AgentConfig::default().is_empty());
        assert!(AgentConfig::parse(entries([("a-b_c.d9", "")]), &correlation_id()).is_ok());
    }

    #[test]
    fn config_rejects_bad_entries_naming_the_offending_key() {
        let too_many: BTreeMap<_, _> = (0..33).map(|i| (format!("k{i}"), String::new())).collect();
        let cases = [
            (too_many, "33 entries"),
            (entries([("Model", "x")]), "\"Model\""),
            (entries([("", "x")]), "\"\""),
            (entries([("has space", "x")]), "\"has space\""),
            (entries([(&"k".repeat(65), "x")]), "1 to 64 characters"),
            (
                entries([("model", &"v".repeat(1025))]),
                "value of \"model\"",
            ),
            (entries([("model", "a\0b")]), "value of \"model\""),
        ];
        for (config, expected) in cases {
            let error = config_error(config);
            assert_eq!(error.code(), "validation.invalid_config");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().contains(expected), "{}", error.message());
            assert!(error.remediation().is_some());
            assert_eq!(error.correlation_id().as_str(), "corr-1");
        }
    }

    #[test]
    fn config_is_validated_when_deserialized() {
        let config: AgentConfig = serde_json::from_str(r#"{"model":"fast"}"#).unwrap();
        assert_eq!(
            serde_json::to_string(&config).unwrap(),
            r#"{"model":"fast"}"#
        );

        let error = serde_json::from_str::<AgentConfig>(r#"{"Bad Key":"x"}"#).unwrap_err();
        assert!(error.to_string().contains("\"Bad Key\""), "{error}");
    }

    #[test]
    fn policy_and_origin_reject_unknown_values() {
        assert!(serde_json::from_str::<LifecyclePolicy>(r#""ephemeral""#).is_err());
        assert!(serde_json::from_str::<AgentOrigin>(r#""spawned""#).is_err());
    }
}
