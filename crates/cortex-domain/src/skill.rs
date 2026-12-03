//! Skills (Plan §41, TODO S10, ADR 0014): versioned guidance an Agent's runtime
//! is told about. A skill is a folder with a manifest ([`MANIFEST_FILE`]) and
//! its content (Markdown). Cortex finds them in the global skills directory
//! and in each Project's `.cortex/skills`, and, as plain `SKILL.md` folders
//! (ADR 0043), in the `.claude`, `.agents`, `.codex` and `.opencode` skills
//! folders of each Project and of the user's home. It never copies them, and gives a
//! runtime that declares `skills` only the references ([`SkillRef`]) of the
//! active ones. A skill only guides: it carries no permission and changes none.
//!
//! - Origin: where the folder was found ([`SkillSource`]). The id is the source
//!   and the folder's name, so two folders never share one.
//! - Scope: whom it applies to ([`SkillScope`]): every Agent, the Agents of one
//!   runtime, those of the Project it was found in, or one Agent. Precedence
//!   global < runtime < project < agent: the more specific refines.
//! - State: a skill nobody enabled is disabled. Enabling approves its current
//!   version and fingerprint (manifest and content); disabling keeps the
//!   folder and the approval. A skill whose fingerprint changed since it was
//!   enabled is `changed` and is not delivered until it is enabled again: an
//!   update is always explicit.
//! - Effective set of an Agent ([`resolve`]): every skill that applies to it,
//!   each with its status. Among the enabled skills with one name, the one of
//!   the most specific scope is delivered and the others are `overridden`; two
//!   of that same scope (from different origins) are `ambiguous`, and nothing
//!   of that name is delivered until the user disables one. Nothing is decided
//!   by the order skills were found in.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ids::{AgentId, ProjectId, RuntimeId};
use crate::name::is_bidirectional_control;
use crate::time::Timestamp;

/// The manifest of a skill folder.
pub const MANIFEST_FILE: &str = "skill.json";
/// The content file of a manifest without `content`.
pub const DEFAULT_CONTENT_FILE: &str = "SKILL.md";
/// Skills delivered to one Agent at most; the rest are `over_limit`.
pub const MAX_SKILLS_PER_AGENT: usize = 32;
/// Characters of the index at most, so that it fits a Windows command line
/// (32 767) even after a runtime escapes it; skills beyond are `over_limit`.
pub const MAX_INDEX_CHARS: usize = 12_000;
const INDEX_HEADER: &str = "Cortex skills active for this agent. A skill is guidance only: it \
     grants no permission and changes none. Before work that matches a skill's description, \
     read its file.";
const MAX_NAME_CHARS: usize = 64;
const MAX_VERSION_CHARS: usize = 64;
const MAX_DESCRIPTION_CHARS: usize = 300;
const MAX_FILE_NAME_CHARS: usize = 128;
const MAX_AGENT_ID_CHARS: usize = 128;

/// `global/<folder>` or `project/<project_id>/<folder>`: stable while the
/// folder keeps its name and place.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SkillId(String);

impl SkillId {
    pub fn new(source: &SkillSource, folder: &str) -> Self {
        match source {
            SkillSource::Global => Self(format!("global/{folder}")),
            SkillSource::Project(project_id) => Self(format!("project/{project_id}/{folder}")),
        }
    }

    pub fn from_string(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for SkillId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Where a skill folder was found (its origin).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillSource {
    /// The global skills directory, in Cortex's data directory.
    Global,
    /// The `.cortex/skills` folder of a Project.
    Project(ProjectId),
}

impl SkillSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Project(_) => "project",
        }
    }

    pub fn project_id(&self) -> Option<&ProjectId> {
        match self {
            Self::Global => None,
            Self::Project(project_id) => Some(project_id),
        }
    }
}

/// Whom a skill applies to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum SkillScope {
    Global,
    Runtime(RuntimeId),
    /// The Project the skill was found in.
    Project(ProjectId),
    Agent(AgentId),
}

impl SkillScope {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Global => "global",
            Self::Runtime(_) => "runtime",
            Self::Project(_) => "project",
            Self::Agent(_) => "agent",
        }
    }

    /// The runtime, Project or Agent the scope names; `None` for `global`.
    pub fn target(&self) -> Option<&str> {
        match self {
            Self::Global => None,
            Self::Runtime(runtime_id) => Some(runtime_id.as_str()),
            Self::Project(project_id) => Some(project_id.as_str()),
            Self::Agent(agent_id) => Some(agent_id.as_str()),
        }
    }

    /// Precedence: the higher, the more specific.
    fn rank(&self) -> u8 {
        match self {
            Self::Global => 0,
            Self::Runtime(_) => 1,
            Self::Project(_) => 2,
            Self::Agent(_) => 3,
        }
    }
}

/// A `skill.json` as written. Unknown fields are refused: a manifest carries
/// nothing Cortex would ignore, and no permission at all.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillManifest {
    pub name: String,
    /// `MAJOR.MINOR.PATCH`, optionally with a `-pre-release`.
    pub version: String,
    /// One line, shown to people and to the runtime.
    pub description: String,
    /// `"global"`, `"project"`, `{"runtime": "<runtime id>"}` or
    /// `{"agent": "<agent id>"}`.
    pub scope: Value,
    /// The content file, in the skill's folder; [`DEFAULT_CONTENT_FILE`] when
    /// absent.
    #[serde(default)]
    pub content: Option<String>,
    /// The runtimes the skill is written for; empty means any.
    #[serde(default)]
    pub runtimes: Vec<String>,
}

impl SkillManifest {
    /// The content file's name, refused unless it is a plain file name in the
    /// skill's folder: letters, digits, `.`, `_` and `-`, not starting with
    /// `.` (so no separator, no `..` and nothing a runtime reads as a pattern).
    pub fn content_file(&self) -> Result<&str, String> {
        let file = self.content.as_deref().unwrap_or(DEFAULT_CONTENT_FILE);
        let plain = !file.is_empty()
            && file.len() <= MAX_FILE_NAME_CHARS
            && !file.starts_with('.')
            && file
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'));
        if plain {
            Ok(file)
        } else {
            Err(format!(
                "`content` must be the name of a file in the skill's folder: at most \
                 {MAX_FILE_NAME_CHARS} letters, digits, '.', '_' or '-', not starting with '.'; \
                 got {file:?}"
            ))
        }
    }

    fn scope(&self, source: &SkillSource) -> Result<SkillScope, String> {
        let scope = match &self.scope {
            Value::String(named) if named == "global" => SkillScope::Global,
            Value::String(named) if named == "project" => match source {
                SkillSource::Project(project_id) => SkillScope::Project(project_id.clone()),
                SkillSource::Global => {
                    return Err(
                        "`scope` \"project\" is only valid in a Project's .cortex/skills folder"
                            .to_owned(),
                    );
                }
            },
            Value::Object(fields) if fields.len() == 1 => {
                match fields.iter().next().expect("one field") {
                    (key, Value::String(runtime)) if key == "runtime" => {
                        let runtime_id = RuntimeId::try_from(runtime.clone())
                            .map_err(|problem| format!("`scope.runtime` {problem}"))?;
                        SkillScope::Runtime(runtime_id)
                    }
                    (key, Value::String(agent)) if key == "agent" => {
                        let valid = !agent.is_empty()
                            && agent.chars().count() <= MAX_AGENT_ID_CHARS
                            && !agent.chars().any(|c| c.is_whitespace() || c.is_control());
                        if !valid {
                            return Err(format!(
                                "`scope.agent` must be an Agent id (1 to {MAX_AGENT_ID_CHARS} \
                                 characters, no whitespace)"
                            ));
                        }
                        SkillScope::Agent(AgentId::from_string(agent.clone()))
                    }
                    _ => return Err(scope_rule()),
                }
            }
            _ => return Err(scope_rule()),
        };
        match (&scope, source) {
            (SkillScope::Global, SkillSource::Project(_)) => Err(
                "`scope` \"global\" is only valid in the global skills folder; use \"project\""
                    .to_owned(),
            ),
            (SkillScope::Runtime(_), SkillSource::Project(_)) => Err(
                "`scope.runtime` is only valid in the global skills folder; a Project's skill \
                 can name its runtimes in `runtimes`"
                    .to_owned(),
            ),
            _ => Ok(scope),
        }
    }
}

fn scope_rule() -> String {
    "`scope` must be \"global\", \"project\", {\"runtime\": \"<runtime id>\"} or \
     {\"agent\": \"<agent id>\"}"
        .to_owned()
}

/// What a plain `SKILL.md` says about itself (its front matter).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundSkill {
    pub name: String,
    pub version: Option<String>,
    pub description: String,
}

/// A valid skill as found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillDefinition {
    skill_id: SkillId,
    source: SkillSource,
    folder_path: PathBuf,
    name: String,
    version: String,
    description: String,
    scope: SkillScope,
    runtimes: Vec<RuntimeId>,
    content_path: PathBuf,
    fingerprint: String,
}

impl SkillDefinition {
    /// Validates `manifest`, read from `folder_path` in `source`. The caller
    /// read the content file ([`SkillManifest::content_file`]) and computed
    /// `fingerprint` over the manifest and that content.
    pub fn new(
        source: SkillSource,
        folder_path: PathBuf,
        manifest: SkillManifest,
        fingerprint: String,
    ) -> Result<Self, String> {
        let folder = folder_path
            .file_name()
            .and_then(|folder| folder.to_str())
            .filter(|folder| is_slug(folder))
            .ok_or_else(|| {
                format!(
                    "the folder name must have 1 to {MAX_NAME_CHARS} characters from a-z, 0-9, \
                     '_' and '-', starting with a letter or digit"
                )
            })?
            .to_owned();
        if !is_slug(&manifest.name) {
            return Err(format!(
                "`name` must have 1 to {MAX_NAME_CHARS} characters from a-z, 0-9, '_' and '-', \
                 starting with a letter or digit"
            ));
        }
        if !is_version(&manifest.version) {
            return Err(
                "`version` must be MAJOR.MINOR.PATCH (numbers without leading zeros), optionally \
                 followed by -PRE-RELEASE"
                    .to_owned(),
            );
        }
        let description = manifest.description.trim();
        // It becomes one line of the index: no line or paragraph separator,
        // and no other whitespace than the plain space.
        if description.is_empty()
            || description.chars().count() > MAX_DESCRIPTION_CHARS
            || description.chars().any(|c| {
                c.is_control() || is_bidirectional_control(c) || (c.is_whitespace() && c != ' ')
            })
        {
            return Err(format!(
                "`description` must be one line of 1 to {MAX_DESCRIPTION_CHARS} characters, \
                 without control or text-direction characters and with no whitespace but spaces"
            ));
        }
        let scope = manifest.scope(&source)?;
        let mut runtimes = Vec::with_capacity(manifest.runtimes.len());
        for runtime in &manifest.runtimes {
            let runtime_id = RuntimeId::try_from(runtime.clone())
                .map_err(|problem| format!("`runtimes` entry {runtime:?} {problem}"))?;
            if runtimes.contains(&runtime_id) {
                return Err(format!("`runtimes` repeats {runtime:?}"));
            }
            runtimes.push(runtime_id);
        }
        if let SkillScope::Runtime(runtime_id) = &scope
            && !runtimes.is_empty()
            && !runtimes.contains(runtime_id)
        {
            return Err(format!(
                "`runtimes` must include the scope's runtime \"{runtime_id}\" or be left out"
            ));
        }
        let content_path = folder_path.join(manifest.content_file()?);
        Ok(Self {
            skill_id: SkillId::new(&source, &folder),
            source,
            folder_path,
            name: manifest.name,
            version: manifest.version,
            description: description.to_owned(),
            scope,
            runtimes,
            content_path,
            fingerprint,
        })
    }

    /// A skill found as a plain `SKILL.md` (ADR 0043): the convention of
    /// `.claude/skills`, `.agents/skills` and the like, with no `skill.json`.
    /// What the file says is read leniently (a name is any word, a long
    /// description is clipped, a missing version is `0.0.0`) because Cortex does
    /// not own that format; its scope is the one of where it was found.
    /// `id_folder` makes the id: it keeps `.claude/skills/x` and
    /// `.agents/skills/x` apart.
    pub fn found(
        source: SkillSource,
        folder_path: PathBuf,
        id_folder: &str,
        found: FoundSkill,
        fingerprint: String,
    ) -> Result<Self, String> {
        let name = found.name.trim();
        if name.is_empty()
            || name.chars().count() > MAX_NAME_CHARS
            || name
                .chars()
                .any(|c| c.is_whitespace() || c.is_control() || is_bidirectional_control(c))
        {
            return Err(format!(
                "the skill name must be one word of 1 to {MAX_NAME_CHARS} characters"
            ));
        }
        let description: String = found
            .description
            .chars()
            .filter(|c| !c.is_control() && !is_bidirectional_control(*c))
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let description = if description.is_empty() {
            "No description".to_owned()
        } else if description.chars().count() > MAX_DESCRIPTION_CHARS {
            let clipped: String = description.chars().take(MAX_DESCRIPTION_CHARS - 1).collect();
            format!("{}…", clipped.trim_end())
        } else {
            description
        };
        let version = found
            .version
            .filter(|version| is_version(version))
            .unwrap_or_else(|| "0.0.0".to_owned());
        let scope = match &source {
            SkillSource::Global => SkillScope::Global,
            SkillSource::Project(project_id) => SkillScope::Project(project_id.clone()),
        };
        Ok(Self {
            skill_id: SkillId::new(&source, id_folder),
            content_path: folder_path.join(DEFAULT_CONTENT_FILE),
            source,
            folder_path,
            name: name.to_owned(),
            version,
            description,
            scope,
            runtimes: Vec::new(),
            fingerprint,
        })
    }

    pub fn skill_id(&self) -> &SkillId {
        &self.skill_id
    }

    pub fn source(&self) -> &SkillSource {
        &self.source
    }

    pub fn folder_path(&self) -> &Path {
        &self.folder_path
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn version(&self) -> &str {
        &self.version
    }

    pub fn description(&self) -> &str {
        &self.description
    }

    pub fn scope(&self) -> &SkillScope {
        &self.scope
    }

    /// The runtimes the skill is written for; empty means any.
    pub fn runtimes(&self) -> &[RuntimeId] {
        &self.runtimes
    }

    pub fn content_path(&self) -> &Path {
        &self.content_path
    }

    /// Identifies the manifest and content approved by enabling the skill.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    fn applies_to(&self, target: &SkillTarget<'_>) -> bool {
        match (&self.scope, &self.source) {
            (SkillScope::Global, _) => true,
            (SkillScope::Runtime(runtime_id), _) => runtime_id == target.runtime_id,
            (SkillScope::Project(project_id), _) => project_id == target.project_id,
            (SkillScope::Agent(agent_id), SkillSource::Global) => agent_id == target.agent_id,
            (SkillScope::Agent(agent_id), SkillSource::Project(project_id)) => {
                agent_id == target.agent_id && project_id == target.project_id
            }
        }
    }

    fn reference(&self) -> SkillRef {
        SkillRef {
            name: self.name.clone(),
            version: self.version.clone(),
            description: self.description.clone(),
            content_path: self.content_path.clone(),
        }
    }
}

/// A skill folder that cannot be used, and why: shown to the user, never
/// delivered and never enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidSkill {
    pub skill_id: SkillId,
    pub source: SkillSource,
    pub folder_path: PathBuf,
    pub problem: String,
}

/// Every skill folder found, valid or not, in a stable order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SkillCatalog {
    pub skills: Vec<SkillDefinition>,
    pub invalid: Vec<InvalidSkill>,
}

/// The user's decision about one skill, persisted in the Domain State. Kept
/// when the skill is disabled, so its definition and history stay.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkillApproval {
    pub skill_id: SkillId,
    pub enabled: bool,
    /// The version and fingerprint the last enable approved.
    pub version: String,
    pub fingerprint: String,
    pub changed_at: Timestamp,
}

/// Whether a skill is in use, as the user decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkillState {
    Disabled,
    Enabled,
    /// Enabled, but its manifest or content changed since: not delivered until
    /// it is enabled again.
    Changed {
        approved_version: String,
    },
}

impl SkillState {
    pub fn of(definition: &SkillDefinition, approval: Option<&SkillApproval>) -> Self {
        match approval {
            Some(approval) if approval.enabled => {
                if approval.fingerprint == definition.fingerprint {
                    Self::Enabled
                } else {
                    Self::Changed {
                        approved_version: approval.version.clone(),
                    }
                }
            }
            Some(_) => Self::Disabled,
            // Skills are on until the person turns one off (WIT-61): a skill folder is the person's own choice.
            None => Self::Enabled,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Enabled => "enabled",
            Self::Changed { .. } => "changed",
        }
    }
}

/// The Agent an effective set is resolved for.
#[derive(Debug, Clone, Copy)]
pub struct SkillTarget<'a> {
    pub agent_id: &'a AgentId,
    pub project_id: &'a ProjectId,
    pub runtime_id: &'a RuntimeId,
}

/// What a skill that applies to an Agent is to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectiveStatus {
    Delivered,
    Disabled,
    Changed,
    /// Its `runtimes` do not include the Agent's runtime.
    IncompatibleRuntime,
    /// A skill with the same name and a more specific scope is used instead.
    Overridden {
        by: Vec<SkillId>,
    },
    /// Other skills with the same name and scope come from other origins:
    /// none of them is delivered until the user disables all but one.
    Ambiguous {
        with: Vec<SkillId>,
    },
    /// Beyond [`MAX_SKILLS_PER_AGENT`] or [`MAX_INDEX_CHARS`], in name order.
    OverLimit,
    /// It would be delivered, but the Agent's runtime does not declare
    /// `skills`.
    RuntimeUnsupported,
}

impl EffectiveStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Delivered => "delivered",
            Self::Disabled => "disabled",
            Self::Changed => "changed",
            Self::IncompatibleRuntime => "incompatible_runtime",
            Self::Overridden { .. } => "overridden",
            Self::Ambiguous { .. } => "ambiguous",
            Self::OverLimit => "over_limit",
            Self::RuntimeUnsupported => "runtime_unsupported",
        }
    }

    /// The other skills the status refers to (`overridden`, `ambiguous`).
    pub fn related(&self) -> &[SkillId] {
        match self {
            Self::Overridden { by } => by,
            Self::Ambiguous { with } => with,
            _ => &[],
        }
    }
}

/// One skill that applies to an Agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveSkill {
    pub skill_id: SkillId,
    pub name: String,
    pub version: String,
    pub scope: SkillScope,
    pub status: EffectiveStatus,
}

/// The skills that apply to one Agent, by name then precedence, and the
/// references its runtime gets.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EffectiveSkills {
    pub entries: Vec<EffectiveSkill>,
    pub delivered: Vec<SkillRef>,
}

/// What a runtime receives for one active skill: a reference to its content,
/// never the content.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillRef {
    pub name: String,
    pub version: String,
    pub description: String,
    /// Absolute path of the content file.
    pub content_path: PathBuf,
}

/// The effective set of `target`: deterministic for the same skills and
/// approvals, whatever order they come in.
pub fn resolve(
    target: &SkillTarget<'_>,
    skills: &[SkillDefinition],
    approvals: &[SkillApproval],
    runtime_takes_skills: bool,
) -> EffectiveSkills {
    let approvals: BTreeMap<&SkillId, &SkillApproval> = approvals
        .iter()
        .map(|approval| (&approval.skill_id, approval))
        .collect();
    let mut applicable: Vec<&SkillDefinition> = skills
        .iter()
        .filter(|definition| definition.applies_to(target))
        .collect();
    applicable.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then(b.scope.rank().cmp(&a.scope.rank()))
            .then(a.skill_id.cmp(&b.skill_id))
    });
    let mut statuses: Vec<Option<EffectiveStatus>> = applicable
        .iter()
        .map(|definition| {
            match SkillState::of(definition, approvals.get(&definition.skill_id).copied()) {
                SkillState::Disabled => Some(EffectiveStatus::Disabled),
                SkillState::Changed { .. } => Some(EffectiveStatus::Changed),
                SkillState::Enabled
                    if !definition.runtimes.is_empty()
                        && !definition.runtimes.contains(target.runtime_id) =>
                {
                    Some(EffectiveStatus::IncompatibleRuntime)
                }
                // A candidate, decided by name below.
                SkillState::Enabled => None,
            }
        })
        .collect();
    let mut by_name: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (index, definition) in applicable.iter().enumerate() {
        if statuses[index].is_none() {
            by_name.entry(&definition.name).or_default().push(index);
        }
    }
    let mut delivered_count = 0;
    let mut index_chars = INDEX_HEADER.chars().count();
    for candidates in by_name.values() {
        // Sorted by precedence, most specific first.
        let top_rank = applicable[candidates[0]].scope.rank();
        let (top, lower): (Vec<usize>, Vec<usize>) = candidates
            .iter()
            .partition(|&&index| applicable[index].scope.rank() == top_rank);
        let top_ids: Vec<SkillId> = top
            .iter()
            .map(|&index| applicable[index].skill_id.clone())
            .collect();
        if let [winner] = top[..] {
            let line_chars = index_line(&applicable[winner].reference()).chars().count();
            statuses[winner] = Some(if !runtime_takes_skills {
                EffectiveStatus::RuntimeUnsupported
            } else if delivered_count >= MAX_SKILLS_PER_AGENT
                || index_chars + line_chars > MAX_INDEX_CHARS
            {
                EffectiveStatus::OverLimit
            } else {
                delivered_count += 1;
                index_chars += line_chars;
                EffectiveStatus::Delivered
            });
        } else {
            for &index in &top {
                let with = top_ids
                    .iter()
                    .filter(|id| **id != applicable[index].skill_id)
                    .cloned()
                    .collect();
                statuses[index] = Some(EffectiveStatus::Ambiguous { with });
            }
        }
        for index in lower {
            statuses[index] = Some(EffectiveStatus::Overridden {
                by: top_ids.clone(),
            });
        }
    }
    let mut effective = EffectiveSkills::default();
    for (definition, status) in applicable.into_iter().zip(statuses) {
        let status = status.expect("every applicable skill has a status");
        if status == EffectiveStatus::Delivered {
            effective.delivered.push(definition.reference());
        }
        effective.entries.push(EffectiveSkill {
            skill_id: definition.skill_id.clone(),
            name: definition.name.clone(),
            version: definition.version.clone(),
            scope: definition.scope.clone(),
            status,
        });
    }
    effective
}

/// Skills with one name that meet in the effective set of some Agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ConflictKind {
    /// Different scopes: the most specific one is delivered.
    Override,
    /// The same scope from different origins: none is delivered.
    Ambiguous,
}

impl ConflictKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Override => "override",
            Self::Ambiguous => "ambiguous",
        }
    }
}

/// A name conflict presented to the user, with the Agents it affects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkillConflict {
    pub name: String,
    pub kind: ConflictKind,
    /// The enabled skills with that name, by id.
    pub skills: Vec<SkillId>,
    pub agents: Vec<AgentId>,
}

/// The name conflicts found in the effective sets of `agents`, by name.
pub fn conflicts<'a>(
    agents: impl IntoIterator<Item = (&'a AgentId, &'a EffectiveSkills)>,
) -> Vec<SkillConflict> {
    let mut found: BTreeMap<(String, ConflictKind, Vec<SkillId>), Vec<AgentId>> = BTreeMap::new();
    for (agent_id, effective) in agents {
        let mut by_name: BTreeMap<&str, Vec<&EffectiveSkill>> = BTreeMap::new();
        for entry in &effective.entries {
            if !matches!(
                entry.status,
                EffectiveStatus::Disabled
                    | EffectiveStatus::Changed
                    | EffectiveStatus::IncompatibleRuntime
            ) {
                by_name.entry(&entry.name).or_default().push(entry);
            }
        }
        for (name, entries) in by_name {
            if entries.len() < 2 {
                continue;
            }
            let kind = if entries
                .iter()
                .any(|entry| matches!(entry.status, EffectiveStatus::Ambiguous { .. }))
            {
                ConflictKind::Ambiguous
            } else {
                ConflictKind::Override
            };
            let mut skills: Vec<SkillId> =
                entries.iter().map(|entry| entry.skill_id.clone()).collect();
            skills.sort();
            found
                .entry((name.to_owned(), kind, skills))
                .or_default()
                .push(agent_id.clone());
        }
    }
    found
        .into_iter()
        .map(|((name, kind, skills), mut agents)| {
            agents.sort_by(|a, b| a.as_str().cmp(b.as_str()));
            SkillConflict {
                name,
                kind,
                skills,
                agents,
            }
        })
        .collect()
}

/// The text a runtime adds to its instructions for `skills`: one line per
/// skill with the path of its content, which the agent reads when the work
/// matches. `None` when there is no skill.
pub fn skill_index(skills: &[SkillRef]) -> Option<String> {
    if skills.is_empty() {
        return None;
    }
    let mut index = String::from(INDEX_HEADER);
    for skill in skills {
        index.push_str(&index_line(skill));
    }
    Some(index)
}

fn index_line(skill: &SkillRef) -> String {
    format!(
        "\n- {} {}: {} File: {}",
        skill.name,
        skill.version,
        skill.description,
        skill.content_path.display()
    )
}

/// `[a-z0-9][a-z0-9_-]*`, at most [`MAX_NAME_CHARS`].
pub(crate) fn is_slug(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    let is_slug_char = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    (1..=MAX_NAME_CHARS).contains(&bytes.len())
        && is_slug_char(bytes[0])
        && bytes
            .iter()
            .all(|&byte| is_slug_char(byte) || byte == b'_' || byte == b'-')
}

/// `MAJOR.MINOR.PATCH` without leading zeros, optionally `-PRE-RELEASE` with
/// dot-separated identifiers of `[0-9A-Za-z-]`.
fn is_version(raw: &str) -> bool {
    if raw.len() > MAX_VERSION_CHARS {
        return false;
    }
    let (core, pre_release) = match raw.split_once('-') {
        Some((core, pre_release)) => (core, Some(pre_release)),
        None => (raw, None),
    };
    let numbers: Vec<&str> = core.split('.').collect();
    let numeric = |part: &&str| {
        !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'))
    };
    numbers.len() == 3
        && numbers.iter().all(numeric)
        && pre_release.is_none_or(|pre_release| {
            pre_release.split('.').all(|identifier| {
                !identifier.is_empty()
                    && identifier
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            })
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn manifest(value: Value) -> SkillManifest {
        serde_json::from_value(value).expect("the manifest parses")
    }

    fn base(scope: Value) -> Value {
        json!({
            "name": "review",
            "version": "1.0.0",
            "description": "Review checklist",
            "scope": scope,
        })
    }

    fn project(id: &str) -> SkillSource {
        SkillSource::Project(ProjectId::from_string(id))
    }

    fn definition(
        source: SkillSource,
        folder: &str,
        value: Value,
        fingerprint: &str,
    ) -> SkillDefinition {
        let root = match &source {
            SkillSource::Global => PathBuf::from("C:/data/skills"),
            SkillSource::Project(id) => PathBuf::from(format!("C:/{id}/.cortex/skills")),
        };
        SkillDefinition::new(
            source,
            root.join(folder),
            manifest(value),
            fingerprint.to_owned(),
        )
        .expect("the definition is valid")
    }

    fn enabled(definition: &SkillDefinition) -> SkillApproval {
        SkillApproval {
            skill_id: definition.skill_id().clone(),
            enabled: true,
            version: definition.version().to_owned(),
            fingerprint: definition.fingerprint().to_owned(),
            changed_at: Timestamp::from_unix_millis(1),
        }
    }

    struct Agent {
        agent_id: AgentId,
        project_id: ProjectId,
        runtime_id: RuntimeId,
    }

    impl Agent {
        fn new(agent: &str, project: &str, runtime: &str) -> Self {
            Self {
                agent_id: AgentId::from_string(agent),
                project_id: ProjectId::from_string(project),
                runtime_id: RuntimeId::try_from(runtime.to_owned()).unwrap(),
            }
        }

        fn target(&self) -> SkillTarget<'_> {
            SkillTarget {
                agent_id: &self.agent_id,
                project_id: &self.project_id,
                runtime_id: &self.runtime_id,
            }
        }
    }

    fn statuses(effective: &EffectiveSkills) -> Vec<(&str, &str)> {
        effective
            .entries
            .iter()
            .map(|entry| (entry.skill_id.as_str(), entry.status.as_str()))
            .collect()
    }

    #[test]
    fn a_valid_manifest_defines_a_skill_whose_content_defaults_to_skill_md() {
        let skill = definition(SkillSource::Global, "review", base(json!("global")), "f1");

        assert_eq!(skill.skill_id().as_str(), "global/review");
        assert_eq!(skill.scope(), &SkillScope::Global);
        assert_eq!(
            skill.content_path(),
            Path::new("C:/data/skills/review/SKILL.md")
        );
        let in_project = definition(project("p1"), "review", base(json!("project")), "f2");
        assert_eq!(in_project.skill_id().as_str(), "project/p1/review");
        assert_eq!(
            in_project.scope(),
            &SkillScope::Project(ProjectId::from_string("p1"))
        );
    }

    #[test]
    fn invalid_manifests_are_refused_with_the_problem() {
        let invalid = |source: SkillSource, folder: &str, change: fn(&mut Value)| {
            let mut value = base(json!("global"));
            change(&mut value);
            SkillDefinition::new(
                source,
                PathBuf::from("C:/skills").join(folder),
                manifest(value),
                "f".to_owned(),
            )
            .unwrap_err()
        };
        assert!(invalid(SkillSource::Global, "Bad Folder", |_| {}).contains("folder name"));
        assert!(
            invalid(SkillSource::Global, "r", |v| v["name"] = json!("Review")).contains("`name`")
        );
        assert!(
            invalid(SkillSource::Global, "r", |v| v["version"] = json!("x")).contains("`version`")
        );
        for version in ["1.0", "01.0.0", "1.0.0-", "v1.0.0", "1.0.0-a..b"] {
            let mut value = base(json!("global"));
            value["version"] = json!(version);
            assert!(
                SkillDefinition::new(
                    SkillSource::Global,
                    PathBuf::from("C:/skills/r"),
                    manifest(value),
                    "f".to_owned()
                )
                .is_err(),
                "{version} is refused"
            );
        }
        assert!(
            invalid(SkillSource::Global, "r", |v| v["description"] = json!("  "))
                .contains("`description`")
        );
        assert!(
            invalid(SkillSource::Global, "r", |v| v["description"] =
                json!("two\nlines"))
            .contains("`description`")
        );
        for separator in ['\u{2028}', '\u{2029}', '\u{00A0}'] {
            let mut value = base(json!("global"));
            value["description"] = json!(format!("one{separator}two"));
            assert!(
                SkillDefinition::new(
                    SkillSource::Global,
                    PathBuf::from("C:/skills/r"),
                    manifest(value),
                    "f".to_owned()
                )
                .is_err(),
                "{separator:?} is refused"
            );
        }
        assert!(
            invalid(SkillSource::Global, "r", |v| v["scope"] = json!("project"))
                .contains("\"project\"")
        );
        assert!(invalid(project("p1"), "r", |_| {}).contains("\"global\""));
        assert!(
            invalid(project("p1"), "r", |v| v["scope"] =
                json!({"runtime": "codex"}))
            .contains("scope.runtime")
        );
        assert!(
            invalid(SkillSource::Global, "r", |v| v["scope"] =
                json!({"runtime": "codex", "agent": "a"}))
            .contains("`scope` must be")
        );
        assert!(
            invalid(SkillSource::Global, "r", |v| {
                v["scope"] = json!({"runtime": "codex"});
                v["runtimes"] = json!(["claude-code"]);
            })
            .contains("must include the scope's runtime")
        );
        assert!(
            invalid(SkillSource::Global, "r", |v| v["runtimes"] =
                json!(["codex", "codex"]))
            .contains("repeats")
        );
        for content in [
            "../secret.md",
            "C:x.md",
            "sub/x.md",
            ".hidden",
            "",
            "*.md",
            "a b.md",
        ] {
            let mut value = base(json!("global"));
            value["content"] = json!(content);
            assert!(
                manifest(value).content_file().is_err(),
                "{content:?} is refused"
            );
        }
    }

    #[test]
    fn a_manifest_with_an_unknown_field_such_as_a_permission_does_not_parse() {
        let mut value = base(json!("global"));
        value["allowed_tools"] = json!(["Bash"]);

        let error = serde_json::from_value::<SkillManifest>(value).unwrap_err();

        assert!(error.to_string().contains("unknown field `allowed_tools`"));
    }

    #[test]
    fn only_enabled_skills_with_the_approved_fingerprint_are_delivered() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let style = definition(
            SkillSource::Global,
            "style",
            json!({"name": "style", "version": "1.0.0", "description": "Style", "scope": "global"}),
            "s1",
        );
        let review = definition(SkillSource::Global, "review", base(json!("global")), "r2");
        let tests = definition(
            SkillSource::Global,
            "tests",
            json!({"name": "tests", "version": "1.0.0", "description": "Tests", "scope": "global"}),
            "t1",
        );
        let mut changed = enabled(&review);
        changed.fingerprint = "r1".to_owned();
        let mut disabled = enabled(&tests);
        disabled.enabled = false;

        let effective = resolve(
            &agent.target(),
            &[tests.clone(), review.clone(), style.clone()],
            &[enabled(&style), changed, disabled],
            true,
        );

        assert_eq!(
            statuses(&effective),
            [
                ("global/review", "changed"),
                ("global/style", "delivered"),
                ("global/tests", "disabled"),
            ]
        );
        assert_eq!(effective.delivered.len(), 1);
        assert_eq!(effective.delivered[0].name, "style");
        assert_eq!(
            effective.delivered[0].content_path,
            Path::new("C:/data/skills/style/SKILL.md")
        );
        assert_eq!(
            SkillState::of(&review, Some(&enabled(&review))),
            SkillState::Enabled
        );
    }

    #[test]
    fn the_same_name_in_distinct_scopes_is_an_explicit_conflict_won_by_the_most_specific() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let global = definition(SkillSource::Global, "review", base(json!("global")), "g");
        let runtime = definition(
            SkillSource::Global,
            "review-claude",
            base(json!({"runtime": "claude-code"})),
            "r",
        );
        let in_project = definition(project("p1"), "review", base(json!("project")), "p");
        let approvals = [enabled(&global), enabled(&runtime), enabled(&in_project)];

        let effective = resolve(
            &agent.target(),
            &[global.clone(), runtime.clone(), in_project.clone()],
            &approvals,
            true,
        );

        assert_eq!(
            statuses(&effective),
            [
                ("project/p1/review", "delivered"),
                ("global/review-claude", "overridden"),
                ("global/review", "overridden"),
            ]
        );
        assert_eq!(
            effective.entries[2].status.related(),
            [SkillId::from_string("project/p1/review")]
        );
        let found = conflicts([(&agent.agent_id, &effective)]);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].name, "review");
        assert_eq!(found[0].kind, ConflictKind::Override);
        assert_eq!(found[0].skills.len(), 3);
        assert_eq!(found[0].agents, std::slice::from_ref(&agent.agent_id));
    }

    #[test]
    fn the_same_name_and_scope_from_two_origins_delivers_neither_until_one_is_disabled() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let first = definition(SkillSource::Global, "review-a", base(json!("global")), "a");
        let second = definition(SkillSource::Global, "review-b", base(json!("global")), "b");
        let skills = [first.clone(), second.clone()];

        let effective = resolve(
            &agent.target(),
            &skills,
            &[enabled(&first), enabled(&second)],
            true,
        );

        assert_eq!(
            statuses(&effective),
            [
                ("global/review-a", "ambiguous"),
                ("global/review-b", "ambiguous")
            ]
        );
        assert!(effective.delivered.is_empty());
        assert_eq!(
            conflicts([(&agent.agent_id, &effective)])[0].kind,
            ConflictKind::Ambiguous
        );

        let mut off = enabled(&second);
        off.enabled = false;
        let resolved = resolve(&agent.target(), &skills, &[enabled(&first), off], true);
        assert_eq!(
            statuses(&resolved),
            [
                ("global/review-a", "delivered"),
                ("global/review-b", "disabled")
            ]
        );
        assert!(conflicts([(&agent.agent_id, &resolved)]).is_empty());
    }

    #[test]
    fn an_ambiguous_top_scope_also_holds_back_the_less_specific_skill() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let global = definition(SkillSource::Global, "review", base(json!("global")), "g");
        let first = definition(
            SkillSource::Global,
            "review-a1",
            base(json!({"agent": "a1"})),
            "x",
        );
        let second = definition(
            project("p1"),
            "review-a1",
            base(json!({"agent": "a1"})),
            "y",
        );

        let effective = resolve(
            &agent.target(),
            &[global.clone(), first.clone(), second.clone()],
            &[enabled(&global), enabled(&first), enabled(&second)],
            true,
        );

        assert!(effective.delivered.is_empty());
        assert_eq!(
            statuses(&effective),
            [
                ("global/review-a1", "ambiguous"),
                ("project/p1/review-a1", "ambiguous"),
                ("global/review", "overridden"),
            ]
        );
    }

    #[test]
    fn a_skill_applies_only_to_the_agents_its_scope_names() {
        let skills = [
            definition(
                SkillSource::Global,
                "codex-only",
                json!({"name": "codex-only", "version": "1.0.0", "description": "C",
                       "scope": {"runtime": "codex"}}),
                "c",
            ),
            definition(
                SkillSource::Global,
                "for-a2",
                json!({"name": "for-a2", "version": "1.0.0", "description": "A",
                       "scope": {"agent": "a2"}}),
                "a",
            ),
            definition(
                project("p2"),
                "other-project",
                json!({"name": "other-project", "version": "1.0.0", "description": "O",
                       "scope": "project"}),
                "o",
            ),
            definition(
                SkillSource::Global,
                "pinned",
                json!({"name": "pinned", "version": "1.0.0", "description": "P",
                       "scope": "global", "runtimes": ["opencode"]}),
                "n",
            ),
        ];
        let approvals: Vec<SkillApproval> = skills.iter().map(enabled).collect();
        let agent = Agent::new("a1", "p1", "claude-code");

        let effective = resolve(&agent.target(), &skills, &approvals, true);

        assert_eq!(
            statuses(&effective),
            [("global/pinned", "incompatible_runtime")]
        );
        let codex = Agent::new("a2", "p2", "codex");
        assert_eq!(
            statuses(&resolve(&codex.target(), &skills, &approvals, true)),
            [
                ("global/codex-only", "delivered"),
                ("global/for-a2", "delivered"),
                ("project/p2/other-project", "delivered"),
                ("global/pinned", "incompatible_runtime"),
            ]
        );
    }

    #[test]
    fn a_runtime_without_skills_gets_none_and_the_reason_is_explicit() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let skill = definition(SkillSource::Global, "review", base(json!("global")), "g");

        let effective = resolve(
            &agent.target(),
            std::slice::from_ref(&skill),
            &[enabled(&skill)],
            false,
        );

        assert_eq!(
            statuses(&effective),
            [("global/review", "runtime_unsupported")]
        );
        assert!(effective.delivered.is_empty());
    }

    #[test]
    fn the_effective_set_is_the_same_whatever_order_skills_are_found_in() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let mut skills = vec![
            definition(SkillSource::Global, "review-b", base(json!("global")), "b"),
            definition(project("p1"), "review", base(json!("project")), "p"),
            definition(SkillSource::Global, "review-a", base(json!("global")), "a"),
        ];
        let approvals: Vec<SkillApproval> = skills.iter().map(enabled).collect();

        let first = resolve(&agent.target(), &skills, &approvals, true);
        skills.reverse();
        let mut reversed_approvals = approvals.clone();
        reversed_approvals.reverse();
        let second = resolve(&agent.target(), &skills, &reversed_approvals, true);

        assert_eq!(first, second);
        assert_eq!(
            statuses(&first),
            [
                ("project/p1/review", "delivered"),
                ("global/review-a", "overridden"),
                ("global/review-b", "overridden"),
            ]
        );
    }

    #[test]
    fn skills_beyond_the_limit_are_not_delivered_and_say_so() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let skills: Vec<SkillDefinition> = (0..=MAX_SKILLS_PER_AGENT)
            .map(|n| {
                let name = format!("skill-{n:02}");
                definition(
                    SkillSource::Global,
                    &name,
                    json!({"name": name, "version": "1.0.0", "description": "S", "scope": "global"}),
                    "f",
                )
            })
            .collect();
        let approvals: Vec<SkillApproval> = skills.iter().map(enabled).collect();

        let effective = resolve(&agent.target(), &skills, &approvals, true);

        assert_eq!(effective.delivered.len(), MAX_SKILLS_PER_AGENT);
        assert_eq!(
            effective.entries.last().unwrap().status,
            EffectiveStatus::OverLimit
        );
    }

    #[test]
    fn skills_beyond_the_index_budget_are_not_delivered_and_say_so() {
        let agent = Agent::new("a1", "p1", "claude-code");
        let long = "d".repeat(MAX_DESCRIPTION_CHARS);
        let skills: Vec<SkillDefinition> = (0..MAX_SKILLS_PER_AGENT)
            .map(|n| {
                let name = format!("{n:02}-{}", "n".repeat(MAX_NAME_CHARS - 3));
                definition(
                    SkillSource::Global,
                    &name,
                    json!({"name": name, "version": "1.0.0", "description": long,
                           "scope": "global"}),
                    "f",
                )
            })
            .collect();
        let approvals: Vec<SkillApproval> = skills.iter().map(enabled).collect();

        let effective = resolve(&agent.target(), &skills, &approvals, true);

        let index = skill_index(&effective.delivered).unwrap();
        assert!(index.chars().count() <= MAX_INDEX_CHARS);
        assert!(effective.delivered.len() < MAX_SKILLS_PER_AGENT);
        let first_cut = effective.delivered.len();
        assert!(
            effective.entries[first_cut..]
                .iter()
                .all(|entry| entry.status == EffectiveStatus::OverLimit)
        );
    }

    #[test]
    fn the_index_lists_each_reference_and_is_absent_without_skills() {
        assert_eq!(skill_index(&[]), None);
        let index = skill_index(&[SkillRef {
            name: "review".to_owned(),
            version: "1.2.0".to_owned(),
            description: "Review checklist".to_owned(),
            content_path: PathBuf::from("C:/skills/review/SKILL.md"),
        }])
        .unwrap();

        assert!(index.contains("grants no permission"));
        assert!(
            index.ends_with("\n- review 1.2.0: Review checklist File: C:/skills/review/SKILL.md")
        );
    }
}
