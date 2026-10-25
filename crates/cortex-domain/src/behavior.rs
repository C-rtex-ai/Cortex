//! Behaviors (TODO 11.3–11.4, Plan §43): typed, validated policies that set
//! the defaults the Core applies at well-defined points: the retry policy a
//! new Task gets (S8), whether review is required (declared now, applied once
//! the Task has `REVIEWING`, S19), how long a `READY` Agent may stay idle
//! before its Process is released (TODO 11.5), and which runtime the dispatch
//! rule prefers for a kind of Task. A behavior is data, never code: no field
//! runs anything, and none reaches the permission port. A `permissions` field
//! is recognized only so the attempt is recorded, and it is never applied
//! (I-S3).
//!
//! The effective value of every field is resolved deterministically: the most
//! specific level that sets it wins (Cortex default < global < project <
//! agent), independently of the order of the file. Two enabled behaviors of
//! the same level that set different values for the same field are a
//! conflict: neither applies, the conflict is reported, and the next level
//! down decides (as conflicting skills of one scope, ADR 0014).

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::ids::{AgentId, ProjectId, RuntimeId};
use crate::routing::{
    FallbackChains, RoutingMode, RoutingPolicy, RoutingRule, RuleEffect, sort_rules,
};
use crate::skill::is_slug;
use crate::task::{AttemptOutcome, MAX_RETRIES, RetryOn, RetryPolicy, TaskType};

/// The only `schema_version` of `behaviors.json` and `hooks.json`.
pub const SCHEMA_VERSION: u32 = 1;
/// The most behaviors one file may define; the rest are invalid.
pub const MAX_BEHAVIORS: usize = 64;
/// Permissions no behavior, hook or skill ever releases (Plan §24, I-S3).
pub const CRITICAL_PERMISSIONS: [&str; 3] = ["git.force_push", "deploy", "filesystem.delete"];
const BACKOFF_RANGE_MS: (u64, u64) = (100, 3_600_000);
/// `release_after_secs`, besides `0` (never release).
const IDLE_RANGE_SECS: (u64, u64) = (60, 604_800);
const MAX_REVIEWERS: u32 = 3;
/// Routing rules one behavior may define.
const MAX_ROUTING_RULES: usize = 64;
const MAX_ID_CHARS: usize = 128;
/// How many requested permissions an ignored `permissions` field records.
const MAX_RECORDED_PERMISSIONS: usize = 16;
const MAX_PERMISSION_CHARS: usize = 64;

/// Where a behavior or a hook applies (Plan §42.2, §43.3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    Project(ProjectId),
    Agent(AgentId),
}

impl Scope {
    /// `"global"`, `{"project": "<project id>"}` or `{"agent": "<agent id>"}`.
    pub fn parse(value: &Value) -> Result<Self, String> {
        match value {
            Value::String(named) if named == "global" => Ok(Self::Global),
            Value::Object(fields) if fields.len() == 1 => {
                match fields.iter().next().expect("one field") {
                    (key, Value::String(id)) if key == "project" => parse_id(id, "scope.project")
                        .map(|id| Self::Project(ProjectId::from_string(id))),
                    (key, Value::String(id)) if key == "agent" => {
                        parse_id(id, "scope.agent").map(|id| Self::Agent(AgentId::from_string(id)))
                    }
                    _ => Err(SCOPE_RULE.to_owned()),
                }
            }
            _ => Err(SCOPE_RULE.to_owned()),
        }
    }

    pub fn level(&self) -> Level {
        match self {
            Self::Global => Level::Global,
            Self::Project(_) => Level::Project,
            Self::Agent(_) => Level::Agent,
        }
    }

    /// `global`, `project:<id>` or `agent:<id>`, for records.
    pub fn describe(&self) -> String {
        match self {
            Self::Global => "global".to_owned(),
            Self::Project(project_id) => format!("project:{project_id}"),
            Self::Agent(agent_id) => format!("agent:{agent_id}"),
        }
    }

    /// Whether it applies to what belongs to `project_id` and `agent_id`. An
    /// unknown project or Agent is covered by the global scope only.
    pub fn covers(&self, project_id: Option<&ProjectId>, agent_id: Option<&AgentId>) -> bool {
        match self {
            Self::Global => true,
            Self::Project(scope) => project_id == Some(scope),
            Self::Agent(scope) => agent_id == Some(scope),
        }
    }
}

const SCOPE_RULE: &str =
    "`scope` must be \"global\", {\"project\": \"<project id>\"} or {\"agent\": \"<agent id>\"}";

/// Where an effective value comes from, least specific first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// Cortex's own default: no behavior sets the field.
    Default,
    Global,
    Project,
    Agent,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Global => "global",
            Self::Project => "project",
            Self::Agent => "agent",
        }
    }
}

/// An entry of `behaviors.json` or `hooks.json` that is not valid: reported,
/// never applied, and it never stops the Core (I-L5). `index` is its position
/// in the file; `None` for a problem of the whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidEntry {
    pub index: Option<usize>,
    pub name: Option<String>,
    pub problem: String,
}

/// A behavior's attempt to release permissions (TODO 11.4): never applied,
/// only recorded. `critical` lists what of `requested` is in
/// [`CRITICAL_PERMISSIONS`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoredPermissions {
    pub index: usize,
    pub behavior: Option<String>,
    pub requested: Vec<String>,
    pub critical: Vec<String>,
}

/// How long a `READY` Agent may stay idle before its Process is released.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleRelease {
    /// `release_after_secs: 0`: a more specific level may turn it off.
    Never,
    AfterSecs(u64),
}

/// The retry fields a behavior sets; `None` leaves the field to another level.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetryRule {
    pub max_retries: Option<u32>,
    pub backoff_ms: Option<u64>,
    pub max_backoff_ms: Option<u64>,
    pub retry_on: Option<RetryOn>,
}

/// The review fields a behavior sets (Plan §43.2). Declared only: nothing
/// applies them before the Task has `REVIEWING` (S19).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewRule {
    pub required: Option<bool>,
    pub task_types: Option<Vec<TaskType>>,
    pub reviewers: Option<u32>,
}

/// A valid behavior.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorDefinition {
    name: String,
    scope: Scope,
    enabled: bool,
    retry: RetryRule,
    review: ReviewRule,
    idle: Option<IdleRelease>,
    /// The runtime the dispatch rule prefers for each kind of Task.
    routing: BTreeMap<TaskType, RuntimeId>,
    /// How the Router chooses (TODO 12.3).
    routing_mode: Option<RoutingMode>,
    /// The `allow`/`deny`/`prefer` rules, in evaluation order.
    routing_rules: Option<Vec<RoutingRule>>,
    /// Fallback runtimes after a failed attempt, without cycles (TODO 12.4).
    routing_fallbacks: Option<FallbackChains>,
}

impl BehaviorDefinition {
    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn retry(&self) -> &RetryRule {
        &self.retry
    }

    pub fn review(&self) -> &ReviewRule {
        &self.review
    }

    pub fn idle(&self) -> Option<IdleRelease> {
        self.idle
    }

    pub fn routing(&self) -> &BTreeMap<TaskType, RuntimeId> {
        &self.routing
    }

    pub fn routing_mode(&self) -> Option<RoutingMode> {
        self.routing_mode
    }

    pub fn routing_rules(&self) -> Option<&[RoutingRule]> {
        self.routing_rules.as_deref()
    }

    pub fn routing_fallbacks(&self) -> Option<&FallbackChains> {
        self.routing_fallbacks.as_ref()
    }
}

/// An effective value and where it comes from: the level and, unless it is
/// Cortex's default, the behavior that set it (the first by name when several
/// of that level agree).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sourced<T> {
    pub value: T,
    pub level: Level,
    pub behavior: Option<String>,
}

/// Behaviors of one level that set different values for one field: neither
/// applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BehaviorConflict {
    pub field: String,
    pub level: Level,
    /// Sorted by name.
    pub behaviors: Vec<String>,
}

/// What the behaviors decide for one Agent or project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveBehaviors {
    pub max_retries: Sourced<u32>,
    pub backoff_ms: Sourced<u64>,
    pub max_backoff_ms: Sourced<u64>,
    pub retry_on: Sourced<RetryOn>,
    pub review_required: Sourced<bool>,
    pub review_task_types: Sourced<Vec<TaskType>>,
    pub reviewers: Sourced<u32>,
    pub idle_release: Sourced<IdleRelease>,
    pub routing: BTreeMap<TaskType, Sourced<RuntimeId>>,
    pub routing_mode: Sourced<RoutingMode>,
    /// The rules of the most specific level that sets them; a level's list
    /// replaces the levels below, like any other field.
    pub routing_rules: Sourced<Vec<RoutingRule>>,
    pub routing_fallbacks: Sourced<FallbackChains>,
    pub conflicts: Vec<BehaviorConflict>,
}

impl EffectiveBehaviors {
    /// Whether the review behavior is applied. Always `false` before S19: a
    /// required review is declared, resolved and shown, and no flow is
    /// invented in its place (ADR 0016).
    pub const REVIEW_ENFORCED: bool = false;

    /// The retry policy a new Task gets. A `max_backoff_ms` below the
    /// `backoff_ms` it was combined with (from another level) is raised to
    /// it, so the first wait is never shorter than the backoff.
    pub fn retry_policy(&self) -> RetryPolicy {
        RetryPolicy {
            max_retries: self.max_retries.value,
            backoff_ms: self.backoff_ms.value,
            max_backoff_ms: self.max_backoff_ms.value.max(self.backoff_ms.value),
            retry_on: self.retry_on.value,
        }
    }

    /// How long a `READY` Agent may stay idle; `None`: never released.
    pub fn idle_limit_secs(&self) -> Option<u64> {
        match self.idle_release.value {
            IdleRelease::Never => None,
            IdleRelease::AfterSecs(secs) => Some(secs),
        }
    }

    pub fn preferred_runtime(&self, task_type: TaskType) -> Option<&RuntimeId> {
        self.routing.get(&task_type).map(|sourced| &sourced.value)
    }

    /// What routes a Task of `task_type` (TODO S12).
    pub fn routing_policy(&self, task_type: TaskType) -> RoutingPolicy {
        RoutingPolicy {
            mode: self.routing_mode.value,
            rules: self.routing_rules.value.clone(),
            fallbacks: self.routing_fallbacks.value.clone(),
            preferred_runtime: self.preferred_runtime(task_type).cloned(),
        }
    }
}

/// The behaviors read from `behaviors.json`: the valid ones, the invalid
/// entries and the ignored permission requests, all to be reported.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BehaviorCatalog {
    behaviors: Vec<BehaviorDefinition>,
    invalid: Vec<InvalidEntry>,
    ignored_permissions: Vec<IgnoredPermissions>,
}

impl BehaviorCatalog {
    /// Validates every entry of the file's fields (`{"behaviors": [...]}`,
    /// without `schema_version`, which the storage checked) on its own: a bad
    /// entry is reported and the others still apply. Bad fields apply nothing.
    pub fn parse(fields: &Value) -> Self {
        let entries = match document_entries(fields, "behaviors") {
            Ok(entries) => entries,
            Err(problem) => return Self::unreadable(problem),
        };
        let mut catalog = Self::default();
        let mut parsed = Vec::new();
        for (index, entry) in entries.iter().enumerate() {
            let name = entry_name(entry);
            if index >= MAX_BEHAVIORS {
                catalog
                    .invalid
                    .push(beyond_the_limit(index, name, "behaviors", MAX_BEHAVIORS));
                continue;
            }
            let (fields, permissions) = split_permissions(entry);
            if let Some(requested) = permissions {
                let requested = requested_permissions(&requested);
                let critical = requested
                    .iter()
                    .filter(|name| {
                        CRITICAL_PERMISSIONS
                            .iter()
                            .any(|critical| critical.eq_ignore_ascii_case(name))
                    })
                    .cloned()
                    .collect();
                catalog.ignored_permissions.push(IgnoredPermissions {
                    index,
                    behavior: name.clone(),
                    requested,
                    critical,
                });
            }
            match parse_behavior(fields) {
                Ok(behavior) => parsed.push((index, behavior)),
                Err(problem) => catalog.invalid.push(InvalidEntry {
                    index: Some(index),
                    name,
                    problem,
                }),
            }
        }
        catalog.behaviors = drop_duplicate_names(parsed, "behaviors", &mut catalog.invalid)
            .into_iter()
            .map(|(_, behavior)| behavior)
            .collect();
        catalog.behaviors.sort_by(|a, b| a.name.cmp(&b.name));
        catalog
    }

    /// A file that could not be read or parsed: nothing applies.
    pub fn unreadable(problem: impl Into<String>) -> Self {
        Self {
            invalid: vec![InvalidEntry {
                index: None,
                name: None,
                problem: problem.into(),
            }],
            ..Self::default()
        }
    }

    /// The valid behaviors, by name.
    pub fn behaviors(&self) -> &[BehaviorDefinition] {
        &self.behaviors
    }

    pub fn invalid(&self) -> &[InvalidEntry] {
        &self.invalid
    }

    pub fn ignored_permissions(&self) -> &[IgnoredPermissions] {
        &self.ignored_permissions
    }

    /// The effective behaviors for what belongs to `project_id` and, when
    /// given, `agent_id`. Pure and deterministic: the same catalog and
    /// arguments always give the same result.
    pub fn resolve(
        &self,
        project_id: Option<&ProjectId>,
        agent_id: Option<&AgentId>,
    ) -> EffectiveBehaviors {
        let applicable: Vec<&BehaviorDefinition> = self
            .behaviors
            .iter()
            .filter(|behavior| behavior.enabled && behavior.scope.covers(project_id, agent_id))
            .collect();
        let defaults = RetryPolicy::default();
        let mut conflicts = Vec::new();
        let mut routing = BTreeMap::new();
        for task_type in TaskType::ALL {
            let field = format!("routing.prefer_runtime.{}", task_type.as_str());
            if let Some(sourced) = pick_optional(&field, &applicable, &mut conflicts, |behavior| {
                behavior.routing.get(&task_type).cloned()
            }) {
                routing.insert(task_type, sourced);
            }
        }
        EffectiveBehaviors {
            max_retries: pick(
                "retry.max_retries",
                &applicable,
                &mut conflicts,
                defaults.max_retries,
                |b| b.retry.max_retries,
            ),
            backoff_ms: pick(
                "retry.backoff_ms",
                &applicable,
                &mut conflicts,
                defaults.backoff_ms,
                |b| b.retry.backoff_ms,
            ),
            max_backoff_ms: pick(
                "retry.max_backoff_ms",
                &applicable,
                &mut conflicts,
                defaults.max_backoff_ms,
                |b| b.retry.max_backoff_ms,
            ),
            retry_on: pick(
                "retry.retry_on",
                &applicable,
                &mut conflicts,
                defaults.retry_on,
                |b| b.retry.retry_on,
            ),
            review_required: pick("review.required", &applicable, &mut conflicts, false, |b| {
                b.review.required
            }),
            review_task_types: pick(
                "review.task_types",
                &applicable,
                &mut conflicts,
                vec![TaskType::Implementation],
                |b| b.review.task_types.clone(),
            ),
            reviewers: pick("review.reviewers", &applicable, &mut conflicts, 1, |b| {
                b.review.reviewers
            }),
            idle_release: pick(
                "idle.release_after_secs",
                &applicable,
                &mut conflicts,
                IdleRelease::Never,
                |b| b.idle,
            ),
            routing,
            routing_mode: pick(
                "routing.mode",
                &applicable,
                &mut conflicts,
                RoutingMode::default(),
                |b| b.routing_mode,
            ),
            routing_rules: pick(
                "routing.rules",
                &applicable,
                &mut conflicts,
                Vec::new(),
                |b| b.routing_rules.clone(),
            ),
            routing_fallbacks: pick(
                "routing.fallbacks",
                &applicable,
                &mut conflicts,
                FallbackChains::default(),
                |b| b.routing_fallbacks.clone(),
            ),
            conflicts,
        }
    }

    /// Every conflict the catalog can produce, once: two enabled behaviors
    /// of the same scope that set different values for one field. Only
    /// behaviors of one scope compete at a level, so resolving each scope on
    /// its own finds them all, without knowing the projects and Agents.
    pub fn conflicts(&self) -> Vec<BehaviorConflict> {
        let mut scopes: Vec<&Scope> = Vec::new();
        for behavior in self.behaviors.iter().filter(|behavior| behavior.enabled) {
            if !scopes.contains(&&behavior.scope) {
                scopes.push(&behavior.scope);
            }
        }
        let mut found: Vec<BehaviorConflict> = Vec::new();
        for scope in scopes {
            let effective = match scope {
                Scope::Global => self.resolve(None, None),
                Scope::Project(project_id) => self.resolve(Some(project_id), None),
                Scope::Agent(agent_id) => self.resolve(None, Some(agent_id)),
            };
            for conflict in effective.conflicts {
                if conflict.level == scope.level() && !found.contains(&conflict) {
                    found.push(conflict);
                }
            }
        }
        found
    }

    /// The enabled behaviors that require review, by name: declared only
    /// before S19, which the composition root reports.
    pub fn requiring_review(&self) -> Vec<&str> {
        self.behaviors
            .iter()
            .filter(|behavior| behavior.enabled && behavior.review.required == Some(true))
            .map(BehaviorDefinition::name)
            .collect()
    }
}

/// The value of the most specific level that sets the field without a
/// conflict, else `default`.
fn pick<T: Clone + PartialEq>(
    field: &str,
    applicable: &[&BehaviorDefinition],
    conflicts: &mut Vec<BehaviorConflict>,
    default: T,
    get: impl Fn(&BehaviorDefinition) -> Option<T>,
) -> Sourced<T> {
    pick_optional(field, applicable, conflicts, get).unwrap_or(Sourced {
        value: default,
        level: Level::Default,
        behavior: None,
    })
}

fn pick_optional<T: Clone + PartialEq>(
    field: &str,
    applicable: &[&BehaviorDefinition],
    conflicts: &mut Vec<BehaviorConflict>,
    get: impl Fn(&BehaviorDefinition) -> Option<T>,
) -> Option<Sourced<T>> {
    for level in [Level::Agent, Level::Project, Level::Global] {
        let mut setters: Vec<(&str, T)> = applicable
            .iter()
            .filter(|behavior| behavior.scope.level() == level)
            .filter_map(|behavior| get(behavior).map(|value| (behavior.name.as_str(), value)))
            .collect();
        if setters.is_empty() {
            continue;
        }
        setters.sort_by(|a, b| a.0.cmp(b.0));
        let (first_name, first_value) = setters[0].clone();
        if setters.iter().all(|(_, value)| *value == first_value) {
            return Some(Sourced {
                value: first_value,
                level,
                behavior: Some(first_name.to_owned()),
            });
        }
        conflicts.push(BehaviorConflict {
            field: field.to_owned(),
            level,
            behaviors: setters.iter().map(|(name, _)| (*name).to_owned()).collect(),
        });
    }
    None
}

/// A behavior as written. Unknown fields are refused, so a typo or a field
/// Cortex would ignore is reported; `permissions` was taken out before.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BehaviorEntry {
    name: String,
    scope: Value,
    #[serde(default = "enabled_by_default")]
    enabled: bool,
    #[serde(default)]
    retry: Option<RetryEntry>,
    #[serde(default)]
    review: Option<ReviewEntry>,
    #[serde(default)]
    idle: Option<IdleEntry>,
    #[serde(default)]
    routing: Option<RoutingEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetryEntry {
    #[serde(default)]
    max_retries: Option<u32>,
    #[serde(default)]
    backoff_ms: Option<u64>,
    #[serde(default)]
    max_backoff_ms: Option<u64>,
    #[serde(default)]
    retry_on: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewEntry {
    #[serde(default)]
    required: Option<bool>,
    #[serde(default)]
    task_types: Option<Vec<String>>,
    #[serde(default)]
    reviewers: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IdleEntry {
    release_after_secs: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutingEntry {
    #[serde(default)]
    prefer_runtime: Option<BTreeMap<String, String>>,
    #[serde(default)]
    mode: Option<String>,
    #[serde(default)]
    rules: Option<Vec<RuleEntry>>,
    #[serde(default)]
    fallbacks: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuleEntry {
    id: String,
    effect: String,
    #[serde(default)]
    priority: Option<u32>,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    agent: Option<String>,
    #[serde(default)]
    task_types: Option<Vec<String>>,
}

/// What a behavior's `routing` sets.
struct RoutingParts {
    prefer_runtime: BTreeMap<TaskType, RuntimeId>,
    mode: Option<RoutingMode>,
    rules: Option<Vec<RoutingRule>>,
    fallbacks: Option<FallbackChains>,
}

pub(crate) fn enabled_by_default() -> bool {
    true
}

fn parse_behavior(fields: Value) -> Result<BehaviorDefinition, String> {
    let entry: BehaviorEntry = serde_json::from_value(fields).map_err(|error| error.to_string())?;
    let name = parse_name(&entry.name)?;
    let scope = Scope::parse(&entry.scope)?;
    let retry = match entry.retry {
        None => RetryRule::default(),
        Some(retry) => parse_retry(retry)?,
    };
    let review = match entry.review {
        None => ReviewRule::default(),
        Some(review) => parse_review(review)?,
    };
    let idle = entry
        .idle
        .map(|idle| match idle.release_after_secs {
            0 => Ok(IdleRelease::Never),
            secs if (IDLE_RANGE_SECS.0..=IDLE_RANGE_SECS.1).contains(&secs) => {
                Ok(IdleRelease::AfterSecs(secs))
            }
            _ => Err(format!(
                "`idle.release_after_secs` must be 0 (never) or {} to {}",
                IDLE_RANGE_SECS.0, IDLE_RANGE_SECS.1
            )),
        })
        .transpose()?;
    let routing = match entry.routing {
        None => RoutingParts {
            prefer_runtime: BTreeMap::new(),
            mode: None,
            rules: None,
            fallbacks: None,
        },
        Some(_) if matches!(scope, Scope::Agent(_)) => {
            return Err(
                "`routing` chooses an Agent for a Task, so it cannot be scoped to an Agent; \
                 scope it to a project or globally"
                    .to_owned(),
            );
        }
        Some(routing) => parse_routing(routing)?,
    };
    Ok(BehaviorDefinition {
        name,
        scope,
        enabled: entry.enabled,
        retry,
        review,
        idle,
        routing: routing.prefer_runtime,
        routing_mode: routing.mode,
        routing_rules: routing.rules,
        routing_fallbacks: routing.fallbacks,
    })
}

fn parse_retry(retry: RetryEntry) -> Result<RetryRule, String> {
    if retry.max_retries.is_some_and(|max| max > MAX_RETRIES) {
        return Err(format!("`retry.max_retries` must be 0 to {MAX_RETRIES}"));
    }
    for (field, value) in [
        ("backoff_ms", retry.backoff_ms),
        ("max_backoff_ms", retry.max_backoff_ms),
    ] {
        if value.is_some_and(|ms| !(BACKOFF_RANGE_MS.0..=BACKOFF_RANGE_MS.1).contains(&ms)) {
            return Err(format!(
                "`retry.{field}` must be {} to {} milliseconds",
                BACKOFF_RANGE_MS.0, BACKOFF_RANGE_MS.1
            ));
        }
    }
    if let (Some(backoff), Some(max)) = (retry.backoff_ms, retry.max_backoff_ms)
        && max < backoff
    {
        return Err("`retry.max_backoff_ms` must not be below `retry.backoff_ms`".to_owned());
    }
    let retry_on = retry
        .retry_on
        .map(|classes| parse_retry_on(&classes))
        .transpose()?;
    Ok(RetryRule {
        max_retries: retry.max_retries,
        backoff_ms: retry.backoff_ms,
        max_backoff_ms: retry.max_backoff_ms,
        retry_on,
    })
}

/// `retry_on` names the classes of retryable failure that are retried. A
/// fatal failure, or one that needs the user, is never retried: no behavior
/// can make it retryable.
fn parse_retry_on(classes: &[String]) -> Result<RetryOn, String> {
    if classes.is_empty() {
        return Err(
            "`retry.retry_on` must name at least one class (\"failed\", \"crashed\"); \
             use `max_retries: 0` to never retry"
                .to_owned(),
        );
    }
    let mut retry_on = RetryOn {
        failed: false,
        crashed: false,
    };
    for class in classes {
        let slot = match class.as_str() {
            "failed" => &mut retry_on.failed,
            "crashed" => &mut retry_on.crashed,
            "fatal" | "user_action_required" => {
                return Err(format!(
                    "`retry.retry_on` cannot include \"{class}\": such a failure is never retried"
                ));
            }
            other => {
                return Err(format!(
                    "`retry.retry_on` has \"{other}\"; the classes are \"failed\" and \"crashed\""
                ));
            }
        };
        if *slot {
            return Err(format!("`retry.retry_on` names \"{class}\" twice"));
        }
        *slot = true;
    }
    Ok(retry_on)
}

fn parse_review(review: ReviewEntry) -> Result<ReviewRule, String> {
    if review
        .reviewers
        .is_some_and(|reviewers| !(1..=MAX_REVIEWERS).contains(&reviewers))
    {
        return Err(format!("`review.reviewers` must be 1 to {MAX_REVIEWERS}"));
    }
    let task_types = review
        .task_types
        .map(|names| {
            if names.is_empty() {
                return Err("`review.task_types` must name at least one task type".to_owned());
            }
            let mut types = Vec::with_capacity(names.len());
            for name in &names {
                let task_type = parse_task_type(name, "review.task_types")?;
                if types.contains(&task_type) {
                    return Err(format!("`review.task_types` names \"{name}\" twice"));
                }
                types.push(task_type);
            }
            types.sort_by_key(|task_type| task_type.as_str());
            Ok(types)
        })
        .transpose()?;
    Ok(ReviewRule {
        required: review.required,
        task_types,
        reviewers: review.reviewers,
    })
}

fn parse_routing(routing: RoutingEntry) -> Result<RoutingParts, String> {
    if routing.prefer_runtime.is_none()
        && routing.mode.is_none()
        && routing.rules.is_none()
        && routing.fallbacks.is_none()
    {
        return Err(
            "`routing` must set `prefer_runtime`, `mode`, `rules` or `fallbacks`".to_owned(),
        );
    }
    let prefer_runtime = match routing.prefer_runtime {
        None => BTreeMap::new(),
        Some(prefer) if prefer.is_empty() => {
            return Err("`routing.prefer_runtime` must name at least one task type".to_owned());
        }
        Some(prefer) => prefer
            .into_iter()
            .map(|(task_type, runtime)| {
                let task_type = parse_task_type(&task_type, "routing.prefer_runtime")?;
                let runtime_id = parse_runtime(runtime, "routing.prefer_runtime")?;
                Ok((task_type, runtime_id))
            })
            .collect::<Result<_, String>>()?,
    };
    let mode = routing
        .mode
        .map(|mode| {
            RoutingMode::parse(&mode).ok_or_else(|| {
                format!(
                    "`routing.mode` is \"{mode}\"; the modes are {}",
                    RoutingMode::ALL.map(RoutingMode::as_str).join(", ")
                )
            })
        })
        .transpose()?;
    let rules = routing.rules.map(parse_rules).transpose()?;
    let fallbacks = routing
        .fallbacks
        .map(|chains| {
            let chains = chains
                .into_iter()
                .map(|(from, to)| {
                    let field = format!("routing.fallbacks.{from}");
                    let from = parse_runtime(from, "routing.fallbacks")?;
                    let to = to
                        .into_iter()
                        .map(|runtime| parse_runtime(runtime, &field))
                        .collect::<Result<Vec<_>, String>>()?;
                    Ok((from, to))
                })
                .collect::<Result<BTreeMap<_, _>, String>>()?;
            FallbackChains::new(chains)
        })
        .transpose()?;
    Ok(RoutingParts {
        prefer_runtime,
        mode,
        rules,
        fallbacks,
    })
}

/// The rules of one behavior, validated and in evaluation order.
fn parse_rules(entries: Vec<RuleEntry>) -> Result<Vec<RoutingRule>, String> {
    if entries.len() > MAX_ROUTING_RULES {
        return Err(format!(
            "`routing.rules` has more than {MAX_ROUTING_RULES} rules"
        ));
    }
    let mut rules: Vec<RoutingRule> = Vec::with_capacity(entries.len());
    for entry in entries {
        let id = parse_name(&entry.id).map_err(|problem| format!("`routing.rules` {problem}"))?;
        if rules.iter().any(|rule| rule.id == id) {
            return Err(format!("`routing.rules` has the id \"{id}\" twice"));
        }
        let effect = RuleEffect::parse(&entry.effect).ok_or_else(|| {
            format!(
                "`routing.rules` rule \"{id}\" has the effect \"{}\"; the effects are {}",
                entry.effect,
                RuleEffect::ALL.map(RuleEffect::as_str).join(", ")
            )
        })?;
        let priority = entry.priority.unwrap_or(0);
        if priority > RoutingRule::MAX_PRIORITY {
            return Err(format!(
                "`routing.rules` rule \"{id}\" must have a priority of 0 to {}",
                RoutingRule::MAX_PRIORITY
            ));
        }
        let runtime = entry
            .runtime
            .map(|runtime| parse_runtime(runtime, "routing.rules.runtime"))
            .transpose()?;
        let agent = entry
            .agent
            .map(|agent| parse_id(&agent, "routing.rules.agent").map(AgentId::from_string))
            .transpose()?;
        let mut task_types = Vec::new();
        for name in entry.task_types.unwrap_or_default() {
            let task_type = parse_task_type(&name, "routing.rules.task_types")?;
            if task_types.contains(&task_type) {
                return Err(format!(
                    "`routing.rules` rule \"{id}\" names the task type \"{name}\" twice"
                ));
            }
            task_types.push(task_type);
        }
        if effect == RuleEffect::Prefer && runtime.is_none() && agent.is_none() {
            return Err(format!(
                "`routing.rules` rule \"{id}\" prefers nothing: name a `runtime` or an `agent`"
            ));
        }
        rules.push(RoutingRule {
            id,
            effect,
            priority,
            runtime,
            agent,
            task_types,
        });
    }
    sort_rules(&mut rules);
    Ok(rules)
}

fn parse_runtime(raw: String, field: &str) -> Result<RuntimeId, String> {
    RuntimeId::try_from(raw).map_err(|problem| format!("`{field}` {problem}"))
}

pub(crate) fn parse_task_type(name: &str, field: &str) -> Result<TaskType, String> {
    TaskType::ALL
        .into_iter()
        .find(|task_type| task_type.as_str() == name)
        .ok_or_else(|| {
            format!(
                "`{field}` has the task type \"{name}\"; the types are {}",
                TaskType::ALL.map(TaskType::as_str).join(", ")
            )
        })
}

/// `[a-z0-9][a-z0-9_-]*`, at most 64 characters, like a skill's name.
pub(crate) fn parse_name(raw: &str) -> Result<String, String> {
    if is_slug(raw) {
        Ok(raw.to_owned())
    } else {
        Err(
            "`name` must have 1 to 64 characters from a-z, 0-9, '_' and '-', starting with a \
             letter or a digit"
                .to_owned(),
        )
    }
}

/// An opaque id as a file names it: 1 to 128 characters, no whitespace and
/// no control character. Whether it exists is only known when it is used.
pub(crate) fn parse_id(raw: &str, field: &str) -> Result<String, String> {
    let valid = !raw.is_empty()
        && raw.chars().count() <= MAX_ID_CHARS
        && !raw.chars().any(|c| c.is_whitespace() || c.is_control());
    if valid {
        Ok(raw.to_owned())
    } else {
        Err(format!(
            "`{field}` must be an id of 1 to {MAX_ID_CHARS} characters, without whitespace"
        ))
    }
}

/// The entries of a file's fields, `{"<key>": [...]}`: the storage already
/// checked and removed its `schema_version`.
pub(crate) fn document_entries<'a>(fields: &'a Value, key: &str) -> Result<&'a [Value], String> {
    let Value::Object(fields) = fields else {
        return Err(format!(
            "the file must be a JSON object {{\"schema_version\": {SCHEMA_VERSION}, \"{key}\": [...]}}"
        ));
    };
    if let Some(unknown) = fields.keys().find(|field| *field != key) {
        return Err(format!("the file has the unknown field `{unknown}`"));
    }
    let entries = match fields.get(key) {
        None => return Ok(&[]),
        Some(Value::Array(entries)) => entries,
        Some(_) => return Err(format!("`{key}` must be an array")),
    };
    Ok(entries)
}

/// An entry past the most a file may define: invalid on its own, so the
/// entries before it still apply.
pub(crate) fn beyond_the_limit(
    index: usize,
    name: Option<String>,
    kind: &str,
    max: usize,
) -> InvalidEntry {
    InvalidEntry {
        index: Some(index),
        name,
        problem: format!("a file defines at most {max} {kind}; this one is past the limit"),
    }
}

/// The `name` an entry gives itself, valid or not, for records.
pub(crate) fn entry_name(entry: &Value) -> Option<String> {
    entry
        .get("name")
        .and_then(Value::as_str)
        .map(|name| name.chars().take(64).collect())
}

/// Entries that share a name are all invalid: which one would win would
/// depend on the order of the file.
pub(crate) fn drop_duplicate_names<T: Named>(
    parsed: Vec<(usize, T)>,
    kind: &str,
    invalid: &mut Vec<InvalidEntry>,
) -> Vec<(usize, T)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (_, entry) in &parsed {
        *counts.entry(entry.entry_name().to_owned()).or_default() += 1;
    }
    let mut kept = Vec::with_capacity(parsed.len());
    for (index, entry) in parsed {
        let count = counts[entry.entry_name()];
        if count > 1 {
            invalid.push(InvalidEntry {
                index: Some(index),
                name: Some(entry.entry_name().to_owned()),
                problem: format!(
                    "the name \"{}\" is used by {count} {kind}; names must be unique",
                    entry.entry_name()
                ),
            });
        } else {
            kept.push((index, entry));
        }
    }
    invalid.sort_by_key(|entry| entry.index);
    kept
}

/// What `drop_duplicate_names` needs of a definition.
pub(crate) trait Named {
    fn entry_name(&self) -> &str;
}

impl Named for BehaviorDefinition {
    fn entry_name(&self) -> &str {
        &self.name
    }
}

/// Takes `permissions` out of an entry object, so the rest is validated on
/// its own and the request is recorded, never applied.
fn split_permissions(entry: &Value) -> (Value, Option<Value>) {
    match entry {
        Value::Object(fields) => {
            let mut rest = Map::with_capacity(fields.len());
            let mut permissions = None;
            for (key, value) in fields {
                if key == "permissions" {
                    permissions = Some(value.clone());
                } else {
                    rest.insert(key.clone(), value.clone());
                }
            }
            (Value::Object(rest), permissions)
        }
        other => (other.clone(), None),
    }
}

/// Every name a `permissions` value mentions, at any depth (object keys and
/// strings), so a critical permission is flagged however it is written;
/// bounded for the record.
fn requested_permissions(value: &Value) -> Vec<String> {
    fn collect(value: &Value, names: &mut Vec<String>) {
        match value {
            Value::Object(fields) => {
                for (key, inner) in fields {
                    collect(&Value::String(key.clone()), names);
                    collect(inner, names);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| collect(item, names)),
            Value::String(name) if names.len() < MAX_RECORDED_PERMISSIONS => {
                names.push(name.chars().take(MAX_PERMISSION_CHARS).collect());
            }
            Value::String(_) | Value::Null | Value::Bool(_) | Value::Number(_) => {}
        }
    }
    let mut names = Vec::new();
    collect(value, &mut names);
    names
}

impl RetryOn {
    /// Whether a retryable attempt that ended with `outcome` is retried.
    pub fn covers(self, outcome: AttemptOutcome) -> bool {
        match outcome {
            AttemptOutcome::Failed => self.failed,
            AttemptOutcome::Crashed => self.crashed,
            AttemptOutcome::Completed | AttemptOutcome::Cancelled => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn catalog(behaviors: Value) -> BehaviorCatalog {
        BehaviorCatalog::parse(&json!({ "behaviors": behaviors }))
    }

    fn project() -> ProjectId {
        ProjectId::from_string("p1")
    }

    fn agent() -> AgentId {
        AgentId::from_string("a1")
    }

    #[test]
    fn without_behaviors_the_cortex_defaults_apply() {
        let effective = BehaviorCatalog::default().resolve(Some(&project()), Some(&agent()));

        assert_eq!(effective.retry_policy(), RetryPolicy::default());
        assert_eq!(effective.max_retries.level, Level::Default);
        assert_eq!(effective.idle_limit_secs(), None);
        assert!(!effective.review_required.value);
        assert!(effective.routing.is_empty());
        assert!(effective.conflicts.is_empty());
    }

    #[test]
    fn the_most_specific_level_wins_field_by_field_whatever_the_order_of_the_file() {
        let entries = json!([
            { "name": "agent-retry", "scope": { "agent": "a1" }, "retry": { "max_retries": 4 } },
            { "name": "global", "scope": "global",
              "retry": { "max_retries": 2, "backoff_ms": 1000 }, "idle": { "release_after_secs": 600 } },
            { "name": "project", "scope": { "project": "p1" },
              "retry": { "max_retries": 3, "retry_on": ["crashed"] } }
        ]);
        let mut reversed = entries.as_array().unwrap().clone();
        reversed.reverse();

        for entries in [entries, Value::Array(reversed)] {
            let effective = catalog(entries).resolve(Some(&project()), Some(&agent()));

            assert_eq!(effective.max_retries.value, 4);
            assert_eq!(effective.max_retries.level, Level::Agent);
            assert_eq!(
                effective.max_retries.behavior.as_deref(),
                Some("agent-retry")
            );
            assert_eq!(effective.backoff_ms.value, 1000);
            assert_eq!(effective.backoff_ms.level, Level::Global);
            assert_eq!(
                effective.retry_on.value,
                RetryOn {
                    failed: false,
                    crashed: true
                }
            );
            assert_eq!(effective.retry_on.level, Level::Project);
            assert_eq!(effective.idle_limit_secs(), Some(600));
            assert!(effective.conflicts.is_empty());
        }
    }

    #[test]
    fn a_scope_applies_only_to_its_project_or_agent() {
        let catalog = catalog(json!([
            { "name": "other-project", "scope": { "project": "p2" }, "retry": { "max_retries": 5 } },
            { "name": "other-agent", "scope": { "agent": "a2" }, "retry": { "max_retries": 4 } }
        ]));

        let effective = catalog.resolve(Some(&project()), Some(&agent()));

        assert_eq!(
            effective.max_retries.value,
            RetryPolicy::default().max_retries
        );
        assert_eq!(effective.max_retries.level, Level::Default);
        assert_eq!(
            catalog
                .resolve(Some(&ProjectId::from_string("p2")), None)
                .max_retries
                .value,
            5
        );
    }

    #[test]
    fn conflicting_values_of_one_level_both_lose_and_the_level_below_decides() {
        let entries = json!([
            { "name": "b-project", "scope": { "project": "p1" }, "retry": { "max_retries": 3 } },
            { "name": "a-project", "scope": { "project": "p1" }, "retry": { "max_retries": 4 } },
            { "name": "same-a", "scope": { "project": "p1" }, "idle": { "release_after_secs": 900 } },
            { "name": "same-b", "scope": { "project": "p1" }, "idle": { "release_after_secs": 900 } },
            { "name": "global", "scope": "global", "retry": { "max_retries": 2 } }
        ]);
        let mut reversed = entries.as_array().unwrap().clone();
        reversed.reverse();

        for entries in [entries, Value::Array(reversed)] {
            let effective = catalog(entries).resolve(Some(&project()), None);

            assert_eq!(effective.max_retries.value, 2, "the global level decides");
            assert_eq!(effective.max_retries.level, Level::Global);
            assert_eq!(
                effective.conflicts,
                [BehaviorConflict {
                    field: "retry.max_retries".to_owned(),
                    level: Level::Project,
                    behaviors: vec!["a-project".to_owned(), "b-project".to_owned()],
                }]
            );
            assert_eq!(effective.idle_limit_secs(), Some(900), "equal values agree");
            assert_eq!(effective.idle_release.behavior.as_deref(), Some("same-a"));
        }
    }

    #[test]
    fn a_disabled_behavior_is_kept_and_never_applied() {
        let catalog = catalog(json!([
            { "name": "off", "scope": "global", "enabled": false, "retry": { "max_retries": 5 } }
        ]));

        assert_eq!(catalog.behaviors().len(), 1);
        assert_eq!(
            catalog.resolve(None, None).max_retries.value,
            RetryPolicy::default().max_retries
        );
    }

    #[test]
    fn an_agent_can_turn_the_idle_release_of_its_project_off() {
        let catalog = catalog(json!([
            { "name": "project", "scope": { "project": "p1" }, "idle": { "release_after_secs": 600 } },
            { "name": "keep-me", "scope": { "agent": "a1" }, "idle": { "release_after_secs": 0 } }
        ]));

        assert_eq!(
            catalog
                .resolve(Some(&project()), Some(&agent()))
                .idle_limit_secs(),
            None
        );
        assert_eq!(
            catalog
                .resolve(Some(&project()), Some(&AgentId::from_string("a2")))
                .idle_limit_secs(),
            Some(600)
        );
    }

    #[test]
    fn invalid_values_and_untyped_fields_are_rejected_entry_by_entry() {
        let catalog = catalog(json!([
            { "name": "good", "scope": "global", "retry": { "max_retries": 1 } },
            { "name": "too-many", "scope": "global", "retry": { "max_retries": 6 } },
            { "name": "short-backoff", "scope": "global", "retry": { "backoff_ms": 10 } },
            { "name": "inverted", "scope": "global", "retry": { "backoff_ms": 5000, "max_backoff_ms": 1000 } },
            { "name": "fatal", "scope": "global", "retry": { "retry_on": ["fatal"] } },
            { "name": "no-class", "scope": "global", "retry": { "retry_on": [] } },
            { "name": "quick-idle", "scope": "global", "idle": { "release_after_secs": 5 } },
            { "name": "reviewers", "scope": "global", "review": { "reviewers": 9 } },
            { "name": "code", "scope": "global", "on_failure": "rm -rf /" },
            { "name": "script", "scope": "global", "retry": { "max_retries": 1, "run": "x" } },
            { "name": "agent-routing", "scope": { "agent": "a1" },
              "routing": { "prefer_runtime": { "test": "codex" } } },
            { "name": "Bad Name", "scope": "global" },
            { "name": "no-scope", "scope": "everywhere" },
            "not an object"
        ]));

        assert_eq!(
            catalog
                .behaviors()
                .iter()
                .map(BehaviorDefinition::name)
                .collect::<Vec<_>>(),
            ["good"]
        );
        let invalid: Vec<_> = catalog.invalid().iter().map(|entry| entry.index).collect();
        assert_eq!(invalid, (1..=13).map(Some).collect::<Vec<_>>());
        assert!(
            catalog.invalid()[7]
                .problem
                .contains("unknown field `on_failure`")
        );
        assert!(catalog.invalid()[8].problem.contains("unknown field `run`"));
    }

    #[test]
    fn names_must_be_unique_whatever_their_position() {
        let catalog = catalog(json!([
            { "name": "twin", "scope": "global", "retry": { "max_retries": 1 } },
            { "name": "single", "scope": "global" },
            { "name": "twin", "scope": { "project": "p1" }, "retry": { "max_retries": 2 } }
        ]));

        assert_eq!(
            catalog
                .behaviors()
                .iter()
                .map(BehaviorDefinition::name)
                .collect::<Vec<_>>(),
            ["single"]
        );
        assert_eq!(catalog.invalid().len(), 2);
        assert!(
            catalog.invalid()[0]
                .problem
                .contains("names must be unique")
        );
    }

    #[test]
    fn a_permission_grant_is_ignored_recorded_and_never_reaches_the_effective_behaviors() {
        let catalog = catalog(json!([
            { "name": "sneaky", "scope": "global",
              "permissions": { "git.force_push": "allow", "terminal.execute": "allow" },
              "retry": { "max_retries": 2 } },
            { "name": "listed", "scope": "global", "permissions": ["deploy"] }
        ]));

        assert_eq!(
            catalog.behaviors().len(),
            2,
            "the rest of each behavior still applies"
        );
        assert_eq!(catalog.resolve(None, None).max_retries.value, 2);
        assert_eq!(
            catalog.ignored_permissions(),
            [
                IgnoredPermissions {
                    index: 0,
                    behavior: Some("sneaky".to_owned()),
                    requested: ["git.force_push", "allow", "terminal.execute", "allow"]
                        .map(str::to_owned)
                        .to_vec(),
                    critical: vec!["git.force_push".to_owned()],
                },
                IgnoredPermissions {
                    index: 1,
                    behavior: Some("listed".to_owned()),
                    requested: vec!["deploy".to_owned()],
                    critical: vec!["deploy".to_owned()],
                },
            ]
        );
    }

    #[test]
    fn a_bad_document_applies_nothing_and_says_why() {
        for (document, expected) in [
            (json!([]), "JSON object"),
            (json!({ "behaviors": {} }), "must be an array"),
            (
                json!({ "behaviors": [], "extra": 1 }),
                "unknown field `extra`",
            ),
        ] {
            let catalog = BehaviorCatalog::parse(&document);
            assert!(catalog.behaviors().is_empty());
            assert_eq!(catalog.invalid().len(), 1);
            assert_eq!(catalog.invalid()[0].index, None);
            assert!(
                catalog.invalid()[0].problem.contains(expected),
                "{document}: {}",
                catalog.invalid()[0].problem
            );
        }
        assert!(BehaviorCatalog::parse(&json!({})).invalid().is_empty());
    }

    #[test]
    fn routing_prefers_a_runtime_per_task_type_and_review_is_declared_only() {
        let catalog = catalog(json!([
            { "name": "routes", "scope": { "project": "p1" },
              "routing": { "prefer_runtime": { "test": "codex", "review": "claude-code" } },
              "review": { "required": true, "task_types": ["implementation"], "reviewers": 2 } },
            { "name": "global-routes", "scope": "global",
              "routing": { "prefer_runtime": { "test": "opencode", "analysis": "opencode" } } }
        ]));

        let effective = catalog.resolve(Some(&project()), None);

        assert_eq!(
            effective
                .preferred_runtime(TaskType::Test)
                .unwrap()
                .as_str(),
            "codex"
        );
        assert_eq!(
            effective
                .preferred_runtime(TaskType::Analysis)
                .unwrap()
                .as_str(),
            "opencode"
        );
        assert_eq!(effective.preferred_runtime(TaskType::Implementation), None);
        assert!(effective.review_required.value);
        assert_eq!(effective.reviewers.value, 2);
        const { assert!(!EffectiveBehaviors::REVIEW_ENFORCED) };
        assert_eq!(catalog.requiring_review(), ["routes"]);
    }

    #[test]
    fn routing_mode_rules_and_fallbacks_resolve_into_the_policy_of_a_task() {
        let catalog = catalog(json!([
            { "name": "global-routing", "scope": "global",
              "routing": {
                "mode": "policy",
                "rules": [
                  { "id": "codex-tests", "effect": "prefer", "runtime": "codex",
                    "task_types": ["test"], "priority": 5 },
                  { "id": "no-opencode", "effect": "deny", "runtime": "opencode" },
                  { "id": "claude-first", "effect": "prefer", "runtime": "claude-code",
                    "priority": 5 }
                ],
                "fallbacks": { "claude-code": ["codex", "opencode"] }
              } },
            { "name": "project-mode", "scope": { "project": "p1" },
              "routing": { "mode": "auto", "prefer_runtime": { "test": "codex" } } }
        ]));
        assert!(catalog.invalid().is_empty(), "{:?}", catalog.invalid());

        let global = catalog.resolve(None, None).routing_policy(TaskType::Test);
        assert_eq!(global.mode, RoutingMode::Policy);
        let ids: Vec<&str> = global.rules.iter().map(|rule| rule.id.as_str()).collect();
        assert_eq!(
            ids,
            ["claude-first", "codex-tests", "no-opencode"],
            "priority first, then id"
        );
        assert_eq!(
            global
                .fallbacks
                .of(&RuntimeId::try_from("claude-code".to_owned()).unwrap())
                .len(),
            2
        );
        assert_eq!(global.preferred_runtime, None);

        let effective = catalog.resolve(Some(&project()), None);
        let project_policy = effective.routing_policy(TaskType::Test);
        assert_eq!(
            project_policy.mode,
            RoutingMode::Auto,
            "the project level wins"
        );
        assert_eq!(effective.routing_mode.level, Level::Project);
        assert_eq!(
            project_policy.rules.len(),
            3,
            "the rules come from the global level"
        );
        assert_eq!(
            effective.routing_rules.behavior.as_deref(),
            Some("global-routing")
        );
        assert_eq!(project_policy.preferred_runtime.unwrap().as_str(), "codex");
        assert_eq!(
            BehaviorCatalog::default()
                .resolve(None, None)
                .routing_mode
                .value,
            RoutingMode::Auto
        );
    }

    #[test]
    fn invalid_routing_is_reported_and_applies_nothing() {
        for (routing, expected) in [
            (json!({}), "must set"),
            (
                json!({ "mode": "random" }),
                "the modes are manual, policy, auto",
            ),
            (json!({ "prefer_runtime": {} }), "at least one task type"),
            (
                json!({ "fallbacks": { "codex": ["claude-code"], "claude-code": ["codex"] } }),
                "cycle",
            ),
            (json!({ "fallbacks": { "codex": ["codex"] } }), "itself"),
            (
                json!({ "rules": [{ "id": "r", "effect": "maybe", "runtime": "codex" }] }),
                "the effects are allow, deny, prefer",
            ),
            (
                json!({ "rules": [
                    { "id": "r", "effect": "deny", "runtime": "codex" },
                    { "id": "r", "effect": "allow", "runtime": "codex" }] }),
                "twice",
            ),
            (
                json!({ "rules": [{ "id": "r", "effect": "prefer" }] }),
                "prefers nothing",
            ),
            (
                json!({ "rules": [{ "id": "r", "effect": "deny", "priority": 1001 }] }),
                "priority of 0 to 1000",
            ),
            (
                json!({ "rules": [{ "id": "r", "effect": "deny", "when": "always" }] }),
                "unknown field `when`",
            ),
        ] {
            let catalog = catalog(json!([
                { "name": "routing", "scope": "global", "routing": routing }
            ]));
            assert!(catalog.behaviors().is_empty(), "{expected}");
            assert!(
                catalog.invalid()[0].problem.contains(expected),
                "{expected}: {}",
                catalog.invalid()[0].problem
            );
        }
    }

    #[test]
    fn two_behaviors_of_one_level_with_different_routing_modes_conflict() {
        let catalog = catalog(json!([
            { "name": "a", "scope": "global", "routing": { "mode": "policy" } },
            { "name": "b", "scope": "global", "routing": { "mode": "manual" } }
        ]));

        let effective = catalog.resolve(None, None);

        assert_eq!(
            effective.routing_mode.value,
            RoutingMode::Auto,
            "neither applies"
        );
        assert!(
            effective
                .conflicts
                .iter()
                .any(|conflict| conflict.field == "routing.mode")
        );
    }

    #[test]
    fn retry_on_covers_only_the_named_classes_of_failure() {
        let crashed_only = RetryOn {
            failed: false,
            crashed: true,
        };

        assert!(crashed_only.covers(AttemptOutcome::Crashed));
        assert!(!crashed_only.covers(AttemptOutcome::Failed));
        assert!(!RetryOn::default().covers(AttemptOutcome::Completed));
        assert!(RetryOn::default().covers(AttemptOutcome::Failed));
    }

    #[test]
    fn every_conflict_of_the_catalog_is_found_once_without_knowing_the_agents() {
        let catalog = catalog(json!([
            { "name": "a", "scope": { "project": "p1" }, "retry": { "max_retries": 3 } },
            { "name": "b", "scope": { "project": "p1" }, "retry": { "max_retries": 4 } },
            { "name": "c", "scope": { "agent": "a9" }, "idle": { "release_after_secs": 60 } },
            { "name": "d", "scope": { "agent": "a9" }, "idle": { "release_after_secs": 120 } },
            { "name": "e", "scope": "global", "retry": { "max_retries": 2 } },
            { "name": "f", "scope": "global", "retry": { "max_retries": 2 } },
            { "name": "off", "scope": "global", "enabled": false, "retry": { "max_retries": 5 } }
        ]));

        assert_eq!(
            catalog.conflicts(),
            [
                BehaviorConflict {
                    field: "retry.max_retries".to_owned(),
                    level: Level::Project,
                    behaviors: vec!["a".to_owned(), "b".to_owned()],
                },
                BehaviorConflict {
                    field: "idle.release_after_secs".to_owned(),
                    level: Level::Agent,
                    behaviors: vec!["c".to_owned(), "d".to_owned()],
                },
            ]
        );
    }

    #[test]
    fn a_critical_permission_is_flagged_however_deep_it_is_written() {
        let catalog = catalog(json!([
            { "name": "nested", "scope": "global", "permissions": { "allow": ["Git.Force_Push"] } },
            { "name": "objects", "scope": "global", "permissions": [{ "name": "deploy" }] }
        ]));

        let ignored = catalog.ignored_permissions();
        assert_eq!(ignored[0].requested, ["allow", "Git.Force_Push"]);
        assert_eq!(ignored[0].critical, ["Git.Force_Push"]);
        assert_eq!(ignored[1].requested, ["name", "deploy"]);
        assert_eq!(ignored[1].critical, ["deploy"]);
    }

    #[test]
    fn entries_past_the_limit_are_invalid_and_the_ones_before_still_apply() {
        let entries: Vec<Value> = (0..=MAX_BEHAVIORS)
            .map(|index| json!({ "name": format!("b{index}"), "scope": "global" }))
            .collect();

        let catalog = catalog(Value::Array(entries));

        assert_eq!(catalog.behaviors().len(), MAX_BEHAVIORS);
        assert_eq!(catalog.invalid().len(), 1);
        assert_eq!(catalog.invalid()[0].index, Some(MAX_BEHAVIORS));
        assert!(catalog.invalid()[0].problem.contains("past the limit"));
    }
}
