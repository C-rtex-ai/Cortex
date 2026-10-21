//! Hooks (TODO 11.1–11.2, Plan §42): deterministic extensions of the
//! lifecycle. A hook names one event of the catalog (its trigger), conditions
//! on the typed facts of that event (its filter), its place among the hooks of
//! the same trigger (`order`, then `name`), one typed action and a timeout. A
//! hook runs no command, no script and no code: its action is a notification
//! or one of two use cases the Application runs for it, with the permissions
//! of the `hook` caller, which grant nothing the user did not configure.
//!
//! Everything here is pure: the validation of `hooks.json`, which hooks an
//! event triggers and in what order, and the recursion guard. The Hooks Engine
//! of the Application layer does the I/O.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::behavior::{
    InvalidEntry, Named, Scope, beyond_the_limit, document_entries, drop_duplicate_names,
    enabled_by_default, entry_name, parse_id, parse_name, parse_task_type,
};
use crate::event::event_types;
use crate::ids::{AgentId, ProjectId, RuntimeId};
use crate::task::{MAX_DESCRIPTION_CHARS, MAX_TITLE_CHARS, TaskPriority, TaskType, has_control};

/// The most hooks one file may define; the rest are invalid.
pub const MAX_HOOKS: usize = 64;
/// The longest chain of hooks (TODO 11.2): an event caused by the action of a
/// chain this long triggers no further hook.
pub const MAX_HOOK_DEPTH: usize = 3;
/// The timeout of a hook that does not set one.
pub const DEFAULT_TIMEOUT_MS: u64 = 10_000;
/// The timeouts a hook may set.
pub const TIMEOUT_RANGE_MS: (u64, u64) = (100, 60_000);
const MAX_TEXT_CHARS: usize = 4_000;
const MAX_FAILURE_CODE_CHARS: usize = 128;

/// The events a hook may name (TODO 11.1), all from the catalog (Plan §18.2).
pub const TRIGGERS: [&str; 8] = [
    event_types::AGENT_CREATED,
    event_types::AGENT_READY,
    event_types::AGENT_FAILED,
    event_types::AGENT_CRASHED,
    event_types::TASK_STARTED,
    event_types::TASK_COMPLETED,
    event_types::TASK_FAILED,
    event_types::TASK_BLOCKED,
];

/// The triggers whose event carries a failure code a filter may name.
const FAILURE_TRIGGERS: [&str; 4] = [
    event_types::AGENT_FAILED,
    event_types::AGENT_CRASHED,
    event_types::TASK_FAILED,
    event_types::TASK_BLOCKED,
];

/// The conditions a hook sets on the facts of its event; all must hold. A
/// condition on a fact the event does not have never holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookFilter {
    pub agent_id: Option<AgentId>,
    pub runtime_id: Option<RuntimeId>,
    /// Only for `task.*` triggers.
    pub task_type: Option<TaskType>,
    /// The failure code of `agent.failed`/`agent.crashed`, the cause code of
    /// `task.failed`.
    pub failure_code: Option<String>,
}

impl HookFilter {
    fn holds(&self, facts: &TriggerFacts) -> bool {
        fn same<T: PartialEq>(wanted: Option<&T>, fact: Option<&T>) -> bool {
            wanted.is_none_or(|wanted| fact == Some(wanted))
        }
        same(self.agent_id.as_ref(), facts.agent_id.as_ref())
            && same(self.runtime_id.as_ref(), facts.runtime_id.as_ref())
            && same(self.task_type.as_ref(), facts.task_type.as_ref())
            && same(self.failure_code.as_ref(), facts.failure_code.as_ref())
    }
}

/// What a hook does (Plan §42.4), closed: no command, no script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookAction {
    /// Published in `hook.executed` and logged; no use case runs.
    Notify { message: String },
    /// One input to a structured, `READY` Agent (`send_to_agent`), verbatim.
    SendMessage { agent_id: AgentId, text: String },
    /// An Objective of one Task in the project of the triggering event
    /// (`create_objective`), verbatim; the Task carries the hook's origin.
    CreateTask {
        title: String,
        description: String,
        task_type: TaskType,
        priority: TaskPriority,
        agent_id: Option<AgentId>,
    },
}

impl HookAction {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Notify { .. } => "notify",
            Self::SendMessage { .. } => "send_message",
            Self::CreateTask { .. } => "create_task",
        }
    }
}

/// A valid hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookDefinition {
    name: String,
    scope: Scope,
    enabled: bool,
    trigger: &'static str,
    filter: HookFilter,
    order: i32,
    action: HookAction,
    timeout_ms: u64,
}

impl HookDefinition {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn trigger(&self) -> &'static str {
        self.trigger
    }

    pub fn filter(&self) -> &HookFilter {
        &self.filter
    }

    pub fn order(&self) -> i32 {
        self.order
    }

    pub fn action(&self) -> &HookAction {
        &self.action
    }

    pub fn timeout_ms(&self) -> u64 {
        self.timeout_ms
    }

    /// Whether the event `event_type` with `facts` triggers this hook:
    /// enabled, its trigger, its scope and its filter.
    pub fn matches(&self, event_type: &str, facts: &TriggerFacts) -> bool {
        self.enabled
            && self.trigger == event_type
            && self
                .scope
                .covers(facts.project_id.as_ref(), facts.agent_id.as_ref())
            && self.filter.holds(facts)
    }

    /// The origin the effects of this run carry, or why it must not run: the
    /// event was caused by this very hook (directly or through other hooks),
    /// or by a chain already [`MAX_HOOK_DEPTH`] long (TODO 11.2).
    pub fn admit(&self, cause: Option<&HookOrigin>) -> Result<HookOrigin, HookRefusal> {
        let chain = cause.map(|origin| origin.hooks.clone()).unwrap_or_default();
        if chain.contains(&self.name) {
            return Err(HookRefusal::Recursion { chain });
        }
        if chain.len() >= MAX_HOOK_DEPTH {
            return Err(HookRefusal::DepthExceeded { depth: chain.len() });
        }
        let mut hooks = chain;
        hooks.push(self.name.clone());
        Ok(HookOrigin { hooks })
    }
}

impl Named for HookDefinition {
    fn entry_name(&self) -> &str {
        &self.name
    }
}

/// The chain of hooks behind an effect, first to last: the mark of origin of
/// TODO 11.2. Its length is the depth.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookOrigin {
    hooks: Vec<String>,
}

impl HookOrigin {
    pub fn new(hooks: Vec<String>) -> Self {
        Self { hooks }
    }

    pub fn hooks(&self) -> &[String] {
        &self.hooks
    }

    pub fn depth(&self) -> usize {
        self.hooks.len()
    }

    /// `{"hooks": [...], "depth": n}`, as events carry it.
    pub fn to_json(&self) -> Value {
        json!({ "hooks": self.hooks, "depth": self.depth() })
    }

    /// The origin an event carries in `hook_origin`, if any; a malformed one
    /// counts as the deepest chain, so it can never start another.
    pub fn from_payload(payload: &Value) -> Option<Self> {
        let marked = payload.get("hook_origin")?;
        let hooks = marked
            .get("hooks")
            .and_then(Value::as_array)
            .and_then(|hooks| {
                hooks
                    .iter()
                    .map(|hook| hook.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()
            });
        Some(Self {
            hooks: hooks.unwrap_or_else(|| vec!["<unreadable>".to_owned(); MAX_HOOK_DEPTH]),
        })
    }
}

/// Why a triggered hook did not run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookRefusal {
    /// The hook is in the chain that caused the event.
    Recursion { chain: Vec<String> },
    /// The chain that caused the event is already [`MAX_HOOK_DEPTH`] long.
    DepthExceeded { depth: usize },
}

impl HookRefusal {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Recursion { .. } => "hook.recursion_blocked",
            Self::DepthExceeded { .. } => "hook.depth_exceeded",
        }
    }

    pub fn message(&self) -> String {
        match self {
            Self::Recursion { chain } => format!(
                "the event was caused by this hook (chain: {}); it does not run again",
                chain.join(" → ")
            ),
            Self::DepthExceeded { depth } => format!(
                "the event was caused by a chain of {depth} hooks, the most is {MAX_HOOK_DEPTH}"
            ),
        }
    }
}

/// What a hook may know about its event: typed facts the Application reads
/// from the event's payload and, when the payload lacks them, from the Agent
/// or the Task it names. Never a formatted text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TriggerFacts {
    pub project_id: Option<ProjectId>,
    pub agent_id: Option<AgentId>,
    pub runtime_id: Option<RuntimeId>,
    pub task_type: Option<TaskType>,
    pub failure_code: Option<String>,
    /// The chain of hooks that caused the event, if any.
    pub origin: Option<HookOrigin>,
}

/// The hooks read from `hooks.json`: the valid ones, ordered by `order` then
/// `name` (unique), so their order never depends on the file, and the invalid
/// entries, to be reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HookCatalog {
    hooks: Vec<HookDefinition>,
    invalid: Vec<InvalidEntry>,
}

impl HookCatalog {
    /// Validates every entry of the file's fields (`{"hooks": [...]}`, without
    /// `schema_version`, which the storage checked) on its own: a bad entry is
    /// reported and never runs, the others still do. Bad fields run nothing.
    pub fn parse(fields: &Value) -> Self {
        let entries = match document_entries(fields, "hooks") {
            Ok(entries) => entries,
            Err(problem) => return Self::unreadable(problem),
        };
        let mut invalid = Vec::new();
        let mut parsed = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            if index >= MAX_HOOKS {
                invalid.push(beyond_the_limit(
                    index,
                    entry_name(entry),
                    "hooks",
                    MAX_HOOKS,
                ));
                continue;
            }
            match parse_hook(entry) {
                Ok(hook) => parsed.push((index, hook)),
                Err(problem) => invalid.push(InvalidEntry {
                    index: Some(index),
                    name: entry_name(entry),
                    problem,
                }),
            }
        }
        let mut hooks: Vec<HookDefinition> = drop_duplicate_names(parsed, "hooks", &mut invalid)
            .into_iter()
            .map(|(_, hook)| hook)
            .collect();
        hooks.sort_by(|a, b| a.order.cmp(&b.order).then_with(|| a.name.cmp(&b.name)));
        Self { hooks, invalid }
    }

    /// A file that could not be read or parsed: no hook runs.
    pub fn unreadable(problem: impl Into<String>) -> Self {
        Self {
            hooks: Vec::new(),
            invalid: vec![InvalidEntry {
                index: None,
                name: None,
                problem: problem.into(),
            }],
        }
    }

    /// The valid hooks, in execution order.
    pub fn hooks(&self) -> &[HookDefinition] {
        &self.hooks
    }

    pub fn invalid(&self) -> &[InvalidEntry] {
        &self.invalid
    }

    /// Whether some enabled hook names `event_type`: the only events the
    /// engine looks at.
    pub fn listens_to(&self, event_type: &str) -> bool {
        self.hooks
            .iter()
            .any(|hook| hook.enabled && hook.trigger == event_type)
    }

    /// The hooks the event triggers, in execution order.
    pub fn triggered(&self, event_type: &str, facts: &TriggerFacts) -> Vec<&HookDefinition> {
        self.hooks
            .iter()
            .filter(|hook| hook.matches(event_type, facts))
            .collect()
    }
}

/// A hook as written. Unknown fields are refused, so a typo, a command or a
/// field Cortex would ignore is reported instead of silently dropped.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HookEntry {
    name: String,
    scope: Value,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    trigger: String,
    #[serde(default)]
    filter: Option<FilterEntry>,
    #[serde(default)]
    order: i32,
    action: ActionEntry,
    #[serde(default)]
    timeout_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FilterEntry {
    #[serde(default)]
    agent_id: Option<String>,
    #[serde(default)]
    runtime_id: Option<String>,
    #[serde(default)]
    task_type: Option<String>,
    #[serde(default)]
    failure_code: Option<String>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum ActionEntry {
    Notify {
        message: String,
    },
    SendMessage {
        agent_id: String,
        text: String,
    },
    CreateTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        task_type: Option<String>,
        #[serde(default)]
        priority: Option<String>,
        #[serde(default)]
        agent_id: Option<String>,
    },
}

fn parse_hook(entry: &Value) -> Result<HookDefinition, String> {
    let entry: HookEntry =
        serde_json::from_value(entry.clone()).map_err(|error| error.to_string())?;
    let name = parse_name(&entry.name)?;
    let scope = Scope::parse(&entry.scope)?;
    let trigger = TRIGGERS
        .into_iter()
        .find(|trigger| *trigger == entry.trigger)
        .ok_or_else(|| {
            format!(
                "`trigger` \"{}\" is not one a hook may name; the triggers are {}",
                entry.trigger,
                TRIGGERS.join(", ")
            )
        })?;
    let filter = match entry.filter {
        None => HookFilter::default(),
        Some(filter) => parse_filter(filter, trigger)?,
    };
    let timeout_ms = entry.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS);
    if !(TIMEOUT_RANGE_MS.0..=TIMEOUT_RANGE_MS.1).contains(&timeout_ms) {
        return Err(format!(
            "`timeout_ms` must be {} to {} milliseconds",
            TIMEOUT_RANGE_MS.0, TIMEOUT_RANGE_MS.1
        ));
    }
    Ok(HookDefinition {
        name,
        scope,
        enabled: entry.enabled,
        trigger,
        filter,
        order: entry.order,
        action: parse_action(entry.action)?,
        timeout_ms,
    })
}

fn parse_filter(filter: FilterEntry, trigger: &str) -> Result<HookFilter, String> {
    let task_trigger = trigger.starts_with("task.");
    if filter.task_type.is_some() && !task_trigger {
        return Err(format!(
            "`filter.task_type` applies only to task triggers, not to {trigger}"
        ));
    }
    if filter.failure_code.is_some() && !FAILURE_TRIGGERS.contains(&trigger) {
        return Err(format!(
            "`filter.failure_code` applies only to {}, not to {trigger}",
            FAILURE_TRIGGERS.join(", ")
        ));
    }
    let failure_code = filter
        .failure_code
        .map(|code| {
            let valid = !code.is_empty()
                && code.len() <= MAX_FAILURE_CODE_CHARS
                && code
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
            if valid {
                Ok(code)
            } else {
                Err(format!(
                    "`filter.failure_code` must have 1 to {MAX_FAILURE_CODE_CHARS} characters \
                     from letters, digits, '.', '_' and '-'"
                ))
            }
        })
        .transpose()?;
    Ok(HookFilter {
        agent_id: filter
            .agent_id
            .map(|id| parse_id(&id, "filter.agent_id").map(AgentId::from_string))
            .transpose()?,
        runtime_id: filter
            .runtime_id
            .map(|id| {
                RuntimeId::try_from(id).map_err(|problem| format!("`filter.runtime_id` {problem}"))
            })
            .transpose()?,
        task_type: filter
            .task_type
            .map(|name| parse_task_type(&name, "filter.task_type"))
            .transpose()?,
        failure_code,
    })
}

fn parse_action(action: ActionEntry) -> Result<HookAction, String> {
    match action {
        ActionEntry::Notify { message } => Ok(HookAction::Notify {
            message: parse_text(&message, "action.message")?,
        }),
        ActionEntry::SendMessage { agent_id, text } => Ok(HookAction::SendMessage {
            agent_id: AgentId::from_string(parse_id(&agent_id, "action.agent_id")?),
            text: parse_text(&text, "action.text")?,
        }),
        ActionEntry::CreateTask {
            title,
            description,
            task_type,
            priority,
            agent_id,
        } => {
            let title = title.trim();
            if title.is_empty()
                || title.chars().count() > MAX_TITLE_CHARS
                || has_control(title, false)
            {
                return Err(format!(
                    "`action.title` must have 1 to {MAX_TITLE_CHARS} characters and no control \
                     characters"
                ));
            }
            if description.chars().count() > MAX_DESCRIPTION_CHARS
                || has_control(&description, true)
            {
                return Err(format!(
                    "`action.description` must have at most {MAX_DESCRIPTION_CHARS} characters \
                     and no control characters other than line breaks and tabs"
                ));
            }
            Ok(HookAction::CreateTask {
                title: title.to_owned(),
                description,
                task_type: task_type
                    .map(|name| parse_task_type(&name, "action.task_type"))
                    .transpose()?
                    .unwrap_or_default(),
                priority: priority
                    .map(|name| {
                        TaskPriority::ALL
                            .into_iter()
                            .find(|priority| priority.as_str() == name)
                            .ok_or_else(|| {
                                format!(
                                    "`action.priority` \"{name}\" is not one of {}",
                                    TaskPriority::ALL.map(TaskPriority::as_str).join(", ")
                                )
                            })
                    })
                    .transpose()?
                    .unwrap_or_default(),
                agent_id: agent_id
                    .map(|id| parse_id(&id, "action.agent_id").map(AgentId::from_string))
                    .transpose()?,
            })
        }
    }
}

fn parse_text(raw: &str, field: &str) -> Result<String, String> {
    if raw.trim().is_empty() || raw.chars().count() > MAX_TEXT_CHARS || has_control(raw, true) {
        return Err(format!(
            "`{field}` must have 1 to {MAX_TEXT_CHARS} characters, at least one visible, and \
             no control characters other than line breaks and tabs"
        ));
    }
    Ok(raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog(hooks: Value) -> HookCatalog {
        HookCatalog::parse(&json!({ "hooks": hooks }))
    }

    fn notify(name: &str, trigger: &str, order: i32) -> Value {
        json!({
            "name": name, "scope": "global", "trigger": trigger, "order": order,
            "action": { "type": "notify", "message": format!("{name} ran") }
        })
    }

    fn names(hooks: &[&HookDefinition]) -> Vec<String> {
        hooks.iter().map(|hook| hook.name().to_owned()).collect()
    }

    fn task_facts(task_type: TaskType) -> TriggerFacts {
        TriggerFacts {
            project_id: Some(ProjectId::from_string("p1")),
            agent_id: Some(AgentId::from_string("a1")),
            runtime_id: Some(RuntimeId::try_from("claude-code".to_owned()).unwrap()),
            task_type: Some(task_type),
            ..TriggerFacts::default()
        }
    }

    #[test]
    fn hooks_of_one_trigger_run_by_order_then_name_whatever_the_order_of_the_file() {
        let entries = json!([
            notify("zeta", "task.completed", 1),
            notify("alpha", "task.completed", 5),
            notify("beta", "task.completed", 1),
            notify("other", "task.failed", 0),
            notify("first", "task.completed", -3)
        ]);
        let mut reversed = entries.as_array().unwrap().clone();
        reversed.reverse();

        for entries in [entries, Value::Array(reversed)] {
            let catalog = catalog(entries);
            let triggered = catalog.triggered("task.completed", &task_facts(TaskType::Test));
            assert_eq!(names(&triggered), ["first", "beta", "zeta", "alpha"]);
        }
    }

    #[test]
    fn a_filter_selects_on_the_typed_facts_and_a_missing_fact_never_matches() {
        let catalog = catalog(json!([
            { "name": "tests-only", "scope": "global", "trigger": "task.completed",
              "filter": { "task_type": "test", "runtime_id": "claude-code" },
              "action": { "type": "notify", "message": "a test passed" } },
            { "name": "codex-only", "scope": "global", "trigger": "task.completed",
              "filter": { "runtime_id": "codex" },
              "action": { "type": "notify", "message": "codex" } },
            { "name": "crash-code", "scope": "global", "trigger": "agent.crashed",
              "filter": { "failure_code": "runtime.exited_unexpectedly" },
              "action": { "type": "notify", "message": "crashed" } }
        ]));

        assert_eq!(
            names(&catalog.triggered("task.completed", &task_facts(TaskType::Test))),
            ["tests-only"]
        );
        assert!(
            catalog
                .triggered("task.completed", &task_facts(TaskType::Review))
                .is_empty()
        );
        let crashed = TriggerFacts {
            failure_code: Some("runtime.exited_unexpectedly".to_owned()),
            ..TriggerFacts::default()
        };
        assert_eq!(
            names(&catalog.triggered("agent.crashed", &crashed)),
            ["crash-code"]
        );
        assert!(
            catalog
                .triggered("agent.crashed", &TriggerFacts::default())
                .is_empty(),
            "an event without the code does not match a filter on it"
        );
    }

    #[test]
    fn a_disabled_or_out_of_scope_hook_does_not_run() {
        let catalog = catalog(json!([
            { "name": "off", "scope": "global", "enabled": false, "trigger": "agent.ready",
              "action": { "type": "notify", "message": "off" } },
            { "name": "other-project", "scope": { "project": "p2" }, "trigger": "agent.ready",
              "action": { "type": "notify", "message": "p2" } },
            { "name": "this-agent", "scope": { "agent": "a1" }, "trigger": "agent.ready",
              "action": { "type": "notify", "message": "a1" } }
        ]));
        let facts = task_facts(TaskType::Test);

        assert_eq!(
            names(&catalog.triggered("agent.ready", &facts)),
            ["this-agent"]
        );
        assert!(!catalog.listens_to("agent.created"));
        assert!(catalog.listens_to("agent.ready"));
        assert_eq!(catalog.hooks().len(), 3, "a disabled hook is kept");
    }

    #[test]
    fn untyped_or_arbitrary_definitions_are_rejected_and_never_run() {
        let catalog = catalog(json!([
            notify("good", "task.completed", 0),
            { "name": "shell", "scope": "global", "trigger": "task.completed",
              "action": { "type": "run_command", "command": "rm -rf /" } },
            { "name": "script", "scope": "global", "trigger": "task.completed",
              "action": { "type": "notify", "message": "x", "script": "x.ps1" } },
            { "name": "extra", "scope": "global", "trigger": "task.completed", "command": "x",
              "action": { "type": "notify", "message": "x" } },
            { "name": "unknown-trigger", "scope": "global", "trigger": "agent.started",
              "action": { "type": "notify", "message": "x" } },
            { "name": "audit-trigger", "scope": "global", "trigger": "hook.executed",
              "action": { "type": "notify", "message": "x" } },
            { "name": "task-filter-on-agent", "scope": "global", "trigger": "agent.ready",
              "filter": { "task_type": "test" }, "action": { "type": "notify", "message": "x" } },
            { "name": "code-filter", "scope": "global", "trigger": "task.completed",
              "filter": { "failure_code": "x" }, "action": { "type": "notify", "message": "x" } },
            { "name": "slow", "scope": "global", "trigger": "task.completed", "timeout_ms": 600000,
              "action": { "type": "notify", "message": "x" } },
            { "name": "empty", "scope": "global", "trigger": "task.completed",
              "action": { "type": "notify", "message": "   " } },
            { "name": "bad-type", "scope": "global", "trigger": "task.completed",
              "action": { "type": "create_task", "title": "x", "task_type": "deploy" } },
            { "name": "permissions", "scope": "global", "trigger": "task.completed",
              "permissions": ["git.force_push"], "action": { "type": "notify", "message": "x" } }
        ]));

        assert_eq!(
            catalog
                .hooks()
                .iter()
                .map(HookDefinition::name)
                .collect::<Vec<_>>(),
            ["good"]
        );
        assert_eq!(
            catalog
                .invalid()
                .iter()
                .map(|entry| entry.index)
                .collect::<Vec<_>>(),
            (1..=11).map(Some).collect::<Vec<_>>()
        );
        assert!(
            catalog.invalid()[0]
                .problem
                .contains("unknown variant `run_command`")
        );
        assert!(
            catalog.invalid()[1]
                .problem
                .contains("unknown field `script`")
        );
        assert!(
            catalog.invalid()[10]
                .problem
                .contains("unknown field `permissions`")
        );
    }

    #[test]
    fn a_valid_definition_keeps_its_typed_action_and_timeout() {
        let catalog = catalog(json!([
            { "name": "follow-up", "scope": { "project": "p1" }, "trigger": "task.failed",
              "action": { "type": "create_task", "title": "  Investigate  ",
                          "description": "Look at the failure", "task_type": "analysis",
                          "priority": "high", "agent_id": "a1" },
              "timeout_ms": 2500 },
            { "name": "ping", "scope": "global", "trigger": "agent.ready",
              "action": { "type": "send_message", "agent_id": "a1", "text": "hello" } }
        ]));

        let follow_up = &catalog.hooks()[0];
        assert_eq!(follow_up.timeout_ms(), 2500);
        assert_eq!(
            follow_up.action(),
            &HookAction::CreateTask {
                title: "Investigate".to_owned(),
                description: "Look at the failure".to_owned(),
                task_type: TaskType::Analysis,
                priority: TaskPriority::High,
                agent_id: Some(AgentId::from_string("a1")),
            }
        );
        assert_eq!(catalog.hooks()[1].timeout_ms(), DEFAULT_TIMEOUT_MS);
        assert_eq!(catalog.hooks()[1].action().kind(), "send_message");
    }

    #[test]
    fn a_hook_never_runs_again_for_an_event_its_own_action_caused() {
        let catalog = catalog(json!([notify("loop", "task.completed", 0)]));
        let hook = &catalog.hooks()[0];

        let first = hook.admit(None).unwrap();
        assert_eq!(first.hooks(), ["loop"]);
        assert_eq!(first.depth(), 1);

        assert_eq!(
            hook.admit(Some(&first)),
            Err(HookRefusal::Recursion {
                chain: vec!["loop".to_owned()]
            })
        );
        let through_others = HookOrigin::new(vec!["loop".to_owned(), "b".to_owned()]);
        assert_eq!(
            hook.admit(Some(&through_others)).unwrap_err().code(),
            "hook.recursion_blocked"
        );
    }

    #[test]
    fn a_chain_of_distinct_hooks_stops_at_the_maximum_depth() {
        let catalog = catalog(json!([
            notify("a", "task.completed", 0),
            notify("b", "task.completed", 0),
            notify("c", "task.completed", 0),
            notify("d", "task.completed", 0)
        ]));
        let hooks = catalog.hooks();

        let after_a = hooks[0].admit(None).unwrap();
        let after_b = hooks[1].admit(Some(&after_a)).unwrap();
        let after_c = hooks[2].admit(Some(&after_b)).unwrap();
        assert_eq!(after_c.depth(), MAX_HOOK_DEPTH);

        let refused = hooks[3].admit(Some(&after_c)).unwrap_err();
        assert_eq!(refused, HookRefusal::DepthExceeded { depth: 3 });
        assert_eq!(refused.code(), "hook.depth_exceeded");
    }

    #[test]
    fn the_mark_of_origin_round_trips_through_an_event_payload() {
        let origin = HookOrigin::new(vec!["a".to_owned(), "b".to_owned()]);
        let payload = json!({ "task_id": "t1", "hook_origin": origin.to_json() });

        assert_eq!(HookOrigin::from_payload(&payload), Some(origin));
        assert_eq!(HookOrigin::from_payload(&json!({ "task_id": "t1" })), None);
        let malformed = HookOrigin::from_payload(&json!({ "hook_origin": 7 })).unwrap();
        assert_eq!(
            malformed.depth(),
            MAX_HOOK_DEPTH,
            "a malformed mark starts nothing"
        );
    }

    #[test]
    fn hooks_past_the_limit_are_invalid_and_the_ones_before_still_run() {
        let entries: Vec<Value> = (0..=MAX_HOOKS)
            .map(|index| notify(&format!("h{index}"), "agent.created", 0))
            .collect();

        let catalog = catalog(Value::Array(entries));

        assert_eq!(catalog.hooks().len(), MAX_HOOKS);
        assert_eq!(catalog.invalid()[0].index, Some(MAX_HOOKS));
    }
}
