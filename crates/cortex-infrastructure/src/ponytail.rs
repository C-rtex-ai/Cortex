//! Ponytail on this machine (WIT-59, ADR 0058): the `PonytailPort` over the
//! files each runtime keeps its plugins in, Ponytail's mode flag and config,
//! and the band ledger. Files only, never a process: the Ponytail page asks
//! every few seconds.
//!
//! Each runtime is read where its own CLI writes:
//! - Claude Code: `~/.claude/plugins/installed_plugins.json` (version) and
//!   `~/.claude/settings.json` (`enabledPlugins`); hooks run `node`.
//! - Codex: `~/.codex/config.toml` (`[plugins."ponytail@ponytail"]`, and the
//!   hooks a person trusted in `/hooks` under `[hooks.state]`), the version
//!   from its plugin cache.
//! - OpenCode and Kilo: their global config names the npm plugin.
//! - Cursor: `~/.cursor/hooks.json` holds Ponytail's hooks.
//! - Antigravity: `~/.gemini/config/config.json` lists the plugin.
//!
//! Cortex installs it with each runtime's own plugin command, never by
//! editing a runtime's files; Cursor's hooks need a checkout of Ponytail, so
//! a person installs them by hand.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::ponytail::{
    HookState, Integration, Ledger, LedgerProject, LedgerTask, LedgerTotals, MAX_RECENT_TASKS,
    Mechanism, PonytailPort, PonytailReport,
};
use cortex_domain::setup::{CommandSpec, ExecutableLocator, KnownFolder, find_in_dirs};
use serde_json::Value;

const PLUGIN_ID: &str = "ponytail@ponytail";
const MARKETPLACE: &str = "DietrichGebert/ponytail";
const NPM_PLUGIN: &str = "@dietrichgebert/ponytail";
const REPOSITORY: &str = "https://github.com/DietrichGebert/ponytail";
/// A plugin command clones or downloads a small repository.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(5 * 60);

const CLAUDE_MANUAL: &str =
    "claude plugin marketplace add DietrichGebert/ponytail && claude plugin install ponytail@ponytail";
const CODEX_MANUAL: &str = "codex plugin marketplace add DietrichGebert/ponytail && codex plugin add ponytail@ponytail, then trust its two hooks in codex /hooks";
const OPENCODE_MANUAL: &str = "opencode plugin add @dietrichgebert/ponytail";
const KILO_MANUAL: &str = "kilo plugin @dietrichgebert/ponytail --global";
const CURSOR_MANUAL: &str = "git clone https://github.com/DietrichGebert/ponytail && node ponytail/scripts/cursor-hooks.js install";
const ANTIGRAVITY_MANUAL: &str = "agy plugin install https://github.com/DietrichGebert/ponytail";

pub struct PonytailFiles {
    locator: Arc<dyn ExecutableLocator>,
    /// `XDG_CONFIG_HOME`, which Ponytail prefers to `~/.config`.
    xdg_config_home: Option<PathBuf>,
    /// `PONYTAIL_DEFAULT_MODE`.
    default_mode: Option<String>,
}

impl PonytailFiles {
    /// The files of this Windows user, with this process's environment.
    pub fn new(locator: Arc<dyn ExecutableLocator>) -> Self {
        Self::with_environment(
            locator,
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
            std::env::var("PONYTAIL_DEFAULT_MODE").ok(),
        )
    }

    pub fn with_environment(
        locator: Arc<dyn ExecutableLocator>,
        xdg_config_home: Option<PathBuf>,
        default_mode: Option<String>,
    ) -> Self {
        Self {
            locator,
            xdg_config_home,
            default_mode,
        }
    }

    fn home(&self) -> PathBuf {
        self.locator
            .known_folder(KnownFolder::UserProfile)
            .unwrap_or_default()
    }

    fn config_home(&self) -> PathBuf {
        self.xdg_config_home
            .clone()
            .unwrap_or_else(|| self.home().join(".config"))
    }

    /// Ponytail's hooks run `node`.
    fn node_hooks(&self) -> HookState {
        if find_in_dirs(&self.locator.search_path(), "node.exe").is_some() {
            HookState::Active
        } else {
            HookState::NodeMissing
        }
    }

    /// Claude Code keeps one entry per scope: `user`, `managed`, or
    /// `project`/`local` with the `projectPath` whose settings turn it on.
    /// Only a user or managed install reaches every project Cortex runs
    /// agents in, so only it makes the integration `enabled`.
    fn claude_code(&self) -> Integration {
        let mut found = integration("claude-code", Mechanism::Plugin, CLAUDE_MANUAL, true);
        let plugins = self.home().join(".claude/plugins/installed_plugins.json");
        let entries = match read_json(&plugins) {
            Ok(json) => json
                .and_then(|json| json["plugins"][PLUGIN_ID].as_array().cloned())
                .unwrap_or_default(),
            Err(problem) => {
                found.problem = Some(problem);
                return found;
            }
        };
        for entry in &entries {
            let scope = entry["scope"].as_str().unwrap_or("user");
            let project = entry["projectPath"].as_str().map(Path::new);
            let settings = match (scope, project) {
                ("managed", _) => None,
                ("project", Some(project)) => Some(project.join(".claude/settings.json")),
                ("local", Some(project)) => Some(project.join(".claude/settings.local.json")),
                _ => Some(self.home().join(".claude/settings.json")),
            };
            let on = match settings.map(|file| read_json(&file)) {
                // A managed install is turned on by the organization's policy.
                None => true,
                Some(Ok(json)) => json.is_some_and(|json| json["enabledPlugins"][PLUGIN_ID] == true),
                Some(Err(problem)) => {
                    found.problem = Some(problem);
                    false
                }
            };
            let version = entry["version"].as_str().map(str::to_owned);
            if matches!(scope, "user" | "managed") {
                found.enabled |= on;
                found.version = version.or(found.version.take());
            } else if found.version.is_none() {
                found.version = version;
            }
            let place = match project {
                Some(project) if !matches!(scope, "user" | "managed") => format!("{scope} {}", project.display()),
                _ => scope.to_owned(),
            };
            found.scopes.push(if on { place } else { format!("{place} (disabled)") });
        }
        found.installed = !entries.is_empty();
        if found.installed {
            found.hooks = self.node_hooks();
        }
        found
    }

    fn codex(&self) -> Integration {
        let mut found = integration("codex", Mechanism::Plugin, CODEX_MANUAL, true);
        let config = match read_text(&self.home().join(".codex/config.toml")) {
            Ok(config) => config.unwrap_or_default(),
            Err(problem) => {
                found.problem = Some(problem);
                return found;
            }
        };
        if let Some(enabled) = toml_bool(&config, &format!("plugins.\"{PLUGIN_ID}\""), "enabled") {
            found.installed = true;
            found.enabled = enabled;
            found.version = newest_dir(&self.home().join(".codex/plugins/cache/ponytail/ponytail"));
            found.hooks = if codex_hooks_trusted(&config) {
                self.node_hooks()
            } else {
                HookState::Untrusted
            };
        }
        found
    }

    fn npm_plugin(&self, runtime_id: &'static str, manual: &'static str, files: &[PathBuf]) -> Integration {
        let mut found = integration(runtime_id, Mechanism::Plugin, manual, true);
        for file in files {
            match read_text(file) {
                // shortcut: a text search, since the configs are JSONC; a
                // commented-out entry would count as installed.
                Ok(Some(text)) if text.contains(NPM_PLUGIN) => {
                    found.installed = true;
                    found.enabled = true;
                }
                Ok(_) => {}
                Err(problem) => found.problem = Some(problem),
            }
        }
        found
    }

    fn cursor(&self) -> Integration {
        let mut found = integration("cursor", Mechanism::Hooks, CURSOR_MANUAL, false);
        match read_text(&self.home().join(".cursor/hooks.json")) {
            Ok(Some(text)) if text.contains("ponytail") => {
                found.installed = true;
                found.enabled = true;
                found.hooks = self.node_hooks();
            }
            Ok(_) => {}
            Err(problem) => found.problem = Some(problem),
        }
        found
    }

    fn antigravity(&self) -> Integration {
        let mut found = integration("antigravity", Mechanism::Skills, ANTIGRAVITY_MANUAL, true);
        let config = self.home().join(".gemini/config");
        // `agy plugin install <url>` clones into plugins/ponytail and lists
        // nothing in config.json; a marketplace install lists it there.
        let folder = config.join("plugins/ponytail");
        let listed = match read_json(&config.join("config.json")) {
            Ok(json) => json.is_some_and(|json| json["plugins"]["ponytail"].is_object()),
            Err(problem) => {
                found.problem = Some(problem);
                false
            }
        };
        if listed || folder.join("plugin.json").is_file() {
            found.installed = true;
            found.enabled = true;
            let version = |manifest: &str| {
                read_json(&folder.join(manifest))
                    .ok()
                    .flatten()
                    .and_then(|plugin| plugin["version"].as_str().map(str::to_owned))
            };
            found.version = version("plugin.json").or_else(|| version(".claude-plugin/plugin.json"));
        }
        found
    }

    fn integrations(&self) -> Vec<Integration> {
        let config = self.config_home();
        vec![
            self.claude_code(),
            self.codex(),
            self.npm_plugin(
                "opencode",
                OPENCODE_MANUAL,
                &[
                    config.join("opencode/opencode.json"),
                    config.join("opencode/opencode.jsonc"),
                ],
            ),
            self.npm_plugin(
                "kilo",
                KILO_MANUAL,
                // `kilo plugin --global` writes kilo/opencode.json.
                &[
                    config.join("kilo/opencode.json"),
                    config.join("kilo/opencode.jsonc"),
                    config.join("kilo/kilo.json"),
                    config.join("kilo/kilo.jsonc"),
                ],
            ),
            self.cursor(),
            self.antigravity(),
        ]
    }

    fn active_mode(&self) -> Option<String> {
        read_text(&self.home().join(".claude/.ponytail-active"))
            .ok()
            .flatten()
            .map(|mode| mode.trim().to_owned())
            .filter(|mode| !mode.is_empty())
    }

    fn default_mode(&self) -> String {
        let from_file = |path: PathBuf| {
            read_json(&path)
                .ok()
                .flatten()
                .and_then(|json| json["defaultMode"].as_str().map(str::to_owned))
        };
        self.default_mode
            .clone()
            .filter(|mode| !mode.trim().is_empty())
            .or_else(|| {
                self.locator
                    .known_folder(KnownFolder::RoamingAppData)
                    .and_then(|appdata| from_file(appdata.join("ponytail/config.json")))
            })
            .or_else(|| from_file(self.config_home().join("ponytail/config.json")))
            .unwrap_or_else(|| "full".to_owned())
    }

    fn ledger(&self) -> Ledger {
        let dir = self.config_home().join("ponytail").join("band");
        let mut ledger = Ledger {
            found: dir.is_dir(),
            dir: dir.clone(),
            ..Ledger::default()
        };
        let Ok(entries) = fs::read_dir(&dir) else {
            return ledger;
        };
        let mut tasks: HashMap<String, LedgerTask> = HashMap::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "csv") {
                continue;
            }
            match fs::read_to_string(&path) {
                Ok(text) => {
                    for task in ledger_tasks(&text) {
                        tasks.insert(task.key.clone(), task);
                    }
                }
                Err(error) => ledger.problems.push(format!("{}: {error}", path.display())),
            }
        }
        let mut projects: HashMap<String, LedgerTotals> = HashMap::new();
        for task in tasks.values() {
            ledger.totals.add(task);
            projects.entry(task.project.clone()).or_default().add(task);
        }
        ledger.projects = projects
            .into_iter()
            .map(|(project, totals)| LedgerProject { project, totals })
            .collect();
        ledger
            .projects
            .sort_by(|a, b| b.totals.last_started.cmp(&a.totals.last_started));
        let mut recent: Vec<LedgerTask> = tasks.into_values().collect();
        recent.sort_by(|a, b| b.started.cmp(&a.started).then_with(|| a.key.cmp(&b.key)));
        recent.truncate(MAX_RECENT_TASKS);
        ledger.recent = recent;
        ledger
    }
}

impl PonytailPort for PonytailFiles {
    fn report(&self) -> PonytailReport {
        let mut integrations = self.integrations();
        for integration in &mut integrations {
            integration.can_install = !self.commands_for(integration, Path::new("")).is_empty();
        }
        PonytailReport {
            integrations,
            active_mode: self.active_mode(),
            default_mode: self.default_mode(),
            ledger: self.ledger(),
        }
    }

    fn install_commands(&self, runtime_id: &str, executable: &Path) -> Vec<CommandSpec> {
        self.integrations()
            .iter()
            .find(|integration| integration.runtime_id == runtime_id)
            .map(|integration| self.commands_for(integration, executable))
            .unwrap_or_default()
    }
}

impl PonytailFiles {
    /// The runtime CLI's commands for what `found` is missing: an install, an
    /// update to `PONYTAIL_VERSION` or turning it on; none when nothing is
    /// missing or Cortex has no command for it.
    fn commands_for(&self, found: &Integration, executable: &Path) -> Vec<CommandSpec> {
        let command = |args: &[&str]| CommandSpec::new(executable, args, COMMAND_TIMEOUT);
        let home = self.home();
        match found.runtime_id {
            "claude-code" => {
                // Always the user scope: a project install reaches one project.
                let user = found
                    .scopes
                    .iter()
                    .any(|scope| scope.starts_with("user") || scope.starts_with("managed"));
                let known = read_json(&home.join(".claude/plugins/known_marketplaces.json"))
                    .ok()
                    .flatten()
                    .is_some_and(|json| json["ponytail"].is_object());
                let mut commands = Vec::new();
                if !user || found.outdated() {
                    if !known {
                        commands.push(command(&["plugin", "marketplace", "add", MARKETPLACE, "--scope", "user"]));
                    } else if found.outdated() {
                        commands.push(command(&["plugin", "marketplace", "update", "ponytail"]));
                    }
                }
                if !user {
                    commands.push(command(&["plugin", "install", PLUGIN_ID, "--scope", "user"]));
                } else if found.outdated() {
                    commands.push(command(&["plugin", "update", PLUGIN_ID, "--scope", "user"]));
                } else if !found.enabled {
                    commands.push(command(&["plugin", "enable", PLUGIN_ID, "--scope", "user"]));
                }
                commands
            }
            "codex" if !found.installed || found.outdated() => {
                let config = read_text(&home.join(".codex/config.toml"))
                    .ok()
                    .flatten()
                    .unwrap_or_default();
                let mut commands = Vec::new();
                if config.contains("[marketplaces.ponytail]") {
                    commands.push(command(&["plugin", "marketplace", "upgrade", "ponytail"]));
                } else {
                    commands.push(command(&["plugin", "marketplace", "add", MARKETPLACE]));
                }
                commands.push(command(&["plugin", "add", PLUGIN_ID]));
                commands
            }
            "opencode" if !found.installed => vec![command(&["plugin", "add", NPM_PLUGIN])],
            "kilo" if !found.installed => vec![command(&["plugin", NPM_PLUGIN, "--global"])],
            "antigravity" if !found.installed => vec![command(&["plugin", "install", REPOSITORY])],
            _ => Vec::new(),
        }
    }
}

fn integration(
    runtime_id: &'static str,
    mechanism: Mechanism,
    manual_install: &'static str,
    can_install: bool,
) -> Integration {
    Integration {
        runtime_id,
        mechanism,
        installed: false,
        enabled: false,
        version: None,
        hooks: HookState::None,
        problem: None,
        scopes: Vec::new(),
        manual_install,
        can_install,
    }
}

/// The file's text; `None` when it does not exist.
fn read_text(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{} could not be read: {error}", path.display())),
    }
}

fn read_json(path: &Path) -> Result<Option<Value>, String> {
    let Some(text) = read_text(path)? else {
        return Ok(None);
    };
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map(Some)
        .map_err(|error| format!("{} is not valid JSON: {error}", path.display()))
}

/// The value of `key = true|false` in the TOML table `[table]`.
// shortcut: a line scan, enough for the tables Codex writes; a real TOML
// parser if Codex ever writes inline tables there.
fn toml_bool(text: &str, table: &str, key: &str) -> Option<bool> {
    let header = format!("[{table}]");
    let mut inside = false;
    let mut present = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            if inside {
                break;
            }
            inside = line == header;
            present |= inside;
            continue;
        }
        if inside
            && let Some((name, value)) = line.split_once('=')
            && name.trim() == key
        {
            return Some(value.trim() == "true");
        }
    }
    // A table with no `enabled` line is an enabled plugin.
    present.then_some(true)
}

/// Whether a hook of Ponytail appears among the hooks a person trusted in
/// Codex's `/hooks` (the `[hooks.state…]` tables of `config.toml`).
fn codex_hooks_trusted(text: &str) -> bool {
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line.starts_with("[hooks.state");
            if inside && line.contains("ponytail") {
                return true;
            }
            continue;
        }
        if inside && line.contains("ponytail") {
            return true;
        }
    }
    false
}

/// The greatest folder name in `dir` (Codex keeps one folder per version).
fn newest_dir(dir: &Path) -> Option<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by(|a, b| {
        let key = |name: &str| -> Vec<u64> { name.split('.').filter_map(|part| part.parse().ok()).collect() };
        key(a).cmp(&key(b))
    });
    names.pop()
}

/// The tasks of one ledger file (header `key,started,project,name,…`).
fn ledger_tasks(text: &str) -> Vec<LedgerTask> {
    let mut rows = parse_csv(text).into_iter();
    let Some(header) = rows.next() else {
        return Vec::new();
    };
    let column = |name: &str| header.iter().position(|title| title == name);
    let at = |row: &[String], index: Option<usize>| -> String {
        index.and_then(|index| row.get(index)).cloned().unwrap_or_default()
    };
    let (key, started, project, name) = (column("key"), column("started"), column("project"), column("name"));
    let (cost, turns, minutes) = (column("cost_usd"), column("turns"), column("agent_minutes"));
    let (tokens, output) = (column("tokens_total"), column("tokens_output"));
    let (tests, level, model) = (column("tests"), column("level"), column("model"));
    rows.filter(|row| !at(row, key).is_empty())
        .map(|row| LedgerTask {
            key: at(&row, key),
            started: at(&row, started),
            project: at(&row, project),
            name: at(&row, name),
            cost_usd: at(&row, cost).parse().unwrap_or(0.0),
            turns: at(&row, turns).parse().unwrap_or(0),
            agent_minutes: at(&row, minutes).parse().unwrap_or(0.0),
            tokens_total: at(&row, tokens).parse().unwrap_or(0),
            tokens_output: at(&row, output).parse().unwrap_or(0),
            tests: at(&row, tests),
            level: at(&row, level),
            model: at(&row, model),
        })
        .collect()
}

/// RFC 4180 rows: quoted fields may hold commas, doubled quotes and newlines.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.trim_start_matches('\u{feff}').chars().peekable();
    while let Some(c) = chars.next() {
        match (quoted, c) {
            (true, '"') if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            (true, '"') => quoted = false,
            (true, c) => field.push(c),
            (false, '"') => quoted = true,
            (false, ',') => row.push(std::mem::take(&mut field)),
            (false, '\r') => {}
            (false, '\n') => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            (false, c) => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests;
