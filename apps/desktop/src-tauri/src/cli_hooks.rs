//! The hooks of the agent CLIs (WIT-61), read from their own settings files, global and per project. Turning one off
//! moves its entry out of the CLI's file into Cortex's keeping (`cli-hooks-off.json` in the data directory); turning it
//! on puts the entry back. Cortex's own hooks are not here. The files are rewritten with their keys in the order they
//! had, so a settings file stays as the person wrote it but for the entry.

use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::ser::{SerializeMap, SerializeSeq, Serializer};
use serde::{Deserialize, Serialize};

use crate::dto::{ErrorCategoryDto, ErrorDto};

/// One change at a time: a turn-off reads, then writes two files.
static EDITING: Mutex<()> = Mutex::new(());

const STORE: &str = "cli-hooks-off.json";

/// JSON whose objects keep the order of their keys, so a rewritten settings file reads as it did.
#[derive(Debug, Clone, PartialEq)]
enum Json {
    Null,
    Bool(bool),
    Number(serde_json::Number),
    String(String),
    Array(Vec<Json>),
    Object(Vec<(String, Json)>),
}

impl Json {
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Object(fields) => fields.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Object(fields) => fields.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    /// The field `key` of an object, added empty at its end when missing.
    fn field(&mut self, key: &str, empty: Json) -> Option<&mut Json> {
        let Json::Object(fields) = self else { return None };
        if !fields.iter().any(|(name, _)| name == key) {
            fields.push((key.to_owned(), empty));
        }
        fields.iter_mut().find(|(name, _)| name == key).map(|(_, value)| value)
    }

    fn remove(&mut self, key: &str) {
        if let Json::Object(fields) = self {
            fields.retain(|(name, _)| name != key);
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Json::String(text) => Some(text),
            _ => None,
        }
    }

    fn compact(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    fn pretty(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

impl Serialize for Json {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Json::Null => serializer.serialize_unit(),
            Json::Bool(value) => serializer.serialize_bool(*value),
            Json::Number(value) => value.serialize(serializer),
            Json::String(value) => serializer.serialize_str(value),
            Json::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Json::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (name, value) in fields {
                    map.serialize_entry(name, value)?;
                }
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Json {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct JsonVisitor;
        impl<'de> Visitor<'de> for JsonVisitor {
            type Value = Json;
            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("JSON")
            }
            fn visit_unit<E: de::Error>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_none<E: de::Error>(self) -> Result<Json, E> {
                Ok(Json::Null)
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Json, E> {
                Ok(Json::Bool(value))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<Json, E> {
                Ok(Json::Number(value.into()))
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<Json, E> {
                Ok(serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<Json, E> {
                Ok(Json::String(value.to_owned()))
            }
            fn visit_string<E: de::Error>(self, value: String) -> Result<Json, E> {
                Ok(Json::String(value))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Json, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Json::Array(items))
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Json, A::Error> {
                let mut fields = Vec::new();
                while let Some((name, value)) = map.next_entry::<String, Json>()? {
                    fields.push((name, value));
                }
                Ok(Json::Object(fields))
            }
        }
        deserializer.deserialize_any(JsonVisitor)
    }
}

/// A settings file of one CLI that can hold hooks.
#[derive(Debug, Clone)]
pub struct HookFile {
    pub runtime: &'static str,
    pub path: PathBuf,
    /// The Project it belongs to; `None` for the person's global file.
    pub project: Option<String>,
}

/// The files each CLI reads its hooks from: the person's global one, then each Project's.
pub fn hook_files(home: &Path, projects: &[(String, PathBuf)]) -> Vec<HookFile> {
    const GLOBAL: [(&str, &str); 4] = [
        ("claude-code", ".claude/settings.json"),
        ("codex", ".codex/hooks.json"),
        ("cursor", ".cursor/hooks.json"),
        ("antigravity", ".gemini/settings.json"),
    ];
    const PROJECT: [(&str, &str); 5] = [
        ("claude-code", ".claude/settings.json"),
        ("claude-code", ".claude/settings.local.json"),
        ("codex", ".codex/hooks.json"),
        ("cursor", ".cursor/hooks.json"),
        ("antigravity", ".gemini/settings.json"),
    ];
    let mut files: Vec<HookFile> = GLOBAL
        .iter()
        .map(|(runtime, file)| HookFile { runtime, path: home.join(file), project: None })
        .collect();
    for (name, root) in projects {
        files.extend(PROJECT.iter().map(|(runtime, file)| HookFile {
            runtime,
            path: root.join(file),
            project: Some(name.clone()),
        }));
    }
    files
}

#[derive(Debug, Clone, Serialize)]
pub struct CliHookDto {
    pub id: String,
    pub runtime: String,
    pub project: Option<String>,
    pub file: String,
    pub event: String,
    pub matcher: Option<String>,
    pub commands: Vec<String>,
    pub enabled: bool,
    /// The entry as the CLI's file holds it.
    pub preview: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct CliHookProblemDto {
    pub file: String,
    pub problem: String,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CliHooksDto {
    pub hooks: Vec<CliHookDto>,
    pub problems: Vec<CliHookProblemDto>,
}

/// An entry Cortex keeps while it is off.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeptEntry {
    runtime: String,
    project: Option<String>,
    file: String,
    event: String,
    entry: Json,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct Store {
    entries: Vec<KeptEntry>,
}

fn id_of(file: &str, event: &str, entry: &Json) -> String {
    let mut hasher = DefaultHasher::new();
    (file, event, entry.compact()).hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// `{matcher, hooks: [{command}]}` (Claude Code, Codex, Gemini) or `{command}` (Cursor).
fn describe(entry: &Json) -> (Option<String>, Vec<String>) {
    let matcher = entry.get("matcher").and_then(Json::as_str).filter(|text| !text.is_empty()).map(str::to_owned);
    let mut commands: Vec<String> = match entry.get("hooks") {
        Some(Json::Array(hooks)) => hooks
            .iter()
            .filter_map(|hook| hook.get("command").and_then(Json::as_str).map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    };
    if let Some(command) = entry.get("command").and_then(Json::as_str) {
        commands.push(command.to_owned());
    }
    (matcher, commands)
}

fn hook(runtime: &str, project: &Option<String>, file: &str, event: &str, entry: &Json, enabled: bool) -> CliHookDto {
    let (matcher, commands) = describe(entry);
    CliHookDto {
        id: id_of(file, event, entry),
        runtime: runtime.to_owned(),
        project: project.clone(),
        file: file.to_owned(),
        event: event.to_owned(),
        matcher,
        commands,
        enabled,
        preview: entry.pretty(),
    }
}

fn error(code: &'static str, message: String) -> ErrorDto {
    ErrorDto {
        code,
        category: if code == "cli_hook.io" { ErrorCategoryDto::Integration } else { ErrorCategoryDto::User },
        message,
        remediation: None,
        causes: Vec::new(),
        correlation_id: String::new(),
    }
}

fn read_json(path: &Path) -> Result<Option<Json>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) if text.trim().is_empty() => Ok(None),
        Ok(text) => serde_json::from_str(text.trim_start_matches('\u{feff}')).map(Some).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.to_string()),
    }
}

/// Writes through a temporary file, so a failure never leaves half a settings file.
fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), ErrorDto> {
    let io = |error: std::io::Error| error_io(path, error);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(io)?;
    }
    let text = format!("{}\n", serde_json::to_string_pretty(value).unwrap_or_default());
    let temporary = path.with_extension("cortex-tmp");
    std::fs::write(&temporary, text).map_err(io)?;
    std::fs::rename(&temporary, path).map_err(io)
}

fn error_io(path: &Path, failure: std::io::Error) -> ErrorDto {
    error("cli_hook.io", format!("Could not write {}: {failure}", path.display()))
}

/// What Cortex keeps turned off. A store it cannot read is an error, never an empty one: writing over it would lose
/// the entries it holds.
fn read_store(data_dir: &Path) -> Result<Store, String> {
    match std::fs::read_to_string(data_dir.join(STORE)) {
        Ok(text) => serde_json::from_str(&text).map_err(|error| error.to_string()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Store::default()),
        Err(error) => Err(error.to_string()),
    }
}

fn store_unreadable(data_dir: &Path, problem: String) -> ErrorDto {
    error("cli_hook.unreadable", format!("{} cannot be read: {problem}", data_dir.join(STORE).display()))
}

/// Every hook of the CLIs' files, then the ones Cortex keeps turned off.
pub fn list(files: &[HookFile], data_dir: &Path) -> CliHooksDto {
    let mut view = CliHooksDto::default();
    for file in files {
        let shown = file.path.to_string_lossy().into_owned();
        let json = match read_json(&file.path) {
            Ok(Some(json)) => json,
            Ok(None) => continue,
            Err(problem) => {
                view.problems.push(CliHookProblemDto { file: shown, problem });
                continue;
            }
        };
        let Some(Json::Object(events)) = json.get("hooks") else { continue };
        for (event, entries) in events {
            let Json::Array(entries) = entries else { continue };
            for entry in entries {
                view.hooks.push(hook(file.runtime, &file.project, &shown, event, entry, true));
            }
        }
    }
    match read_store(data_dir) {
        Ok(store) => {
            for kept in store.entries {
                view.hooks.push(hook(&kept.runtime, &kept.project, &kept.file, &kept.event, &kept.entry, false));
            }
        }
        Err(problem) => view.problems.push(CliHookProblemDto { file: data_dir.join(STORE).to_string_lossy().into_owned(), problem }),
    }
    view
}

/// The entries of `event` in the settings `json`, created when missing.
fn event_entries<'a>(json: &'a mut Json, event: &str) -> Option<&'a mut Vec<Json>> {
    match json.field("hooks", Json::Object(Vec::new()))?.field(event, Json::Array(Vec::new()))? {
        Json::Array(entries) => Some(entries),
        _ => None,
    }
}

/// Takes the entry `id` out of its CLI file and returns where it was.
fn take_from_file(files: &[HookFile], id: &str) -> Result<Option<KeptEntry>, ErrorDto> {
    for file in files {
        let shown = file.path.to_string_lossy().into_owned();
        let Ok(Some(mut json)) = read_json(&file.path) else { continue };
        let Some(Json::Object(events)) = json.get("hooks") else { continue };
        let found = events.iter().find_map(|(event, entries)| match entries {
            Json::Array(entries) => entries
                .iter()
                .position(|entry| id_of(&shown, event, entry) == id)
                .map(|index| (event.clone(), index)),
            _ => None,
        });
        let Some((event, index)) = found else { continue };
        let hooks = json.get_mut("hooks").expect("hooks was just read");
        let Some(Json::Array(entries)) = hooks.get_mut(&event) else { continue };
        let entry = entries.remove(index);
        if entries.is_empty() {
            hooks.remove(&event);
        }
        write_json(&file.path, &json)?;
        return Ok(Some(KeptEntry { runtime: file.runtime.to_owned(), project: file.project.clone(), file: shown, event, entry }));
    }
    Ok(None)
}

fn not_found(id: &str) -> ErrorDto {
    error("cli_hook.not_found", format!("No hook {id}: the list may be out of date, read it again"))
}

/// Turns the hook `id` off (its entry moves into Cortex's keeping) or back on (it returns to its file).
pub fn set_enabled(files: &[HookFile], data_dir: &Path, id: &str, enabled: bool) -> Result<CliHooksDto, ErrorDto> {
    let _editing = EDITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let store_path = data_dir.join(STORE);
    let mut store = read_store(data_dir).map_err(|problem| store_unreadable(data_dir, problem))?;
    if enabled {
        let index = store
            .entries
            .iter()
            .position(|kept| id_of(&kept.file, &kept.event, &kept.entry) == id)
            .ok_or_else(|| not_found(id))?;
        let kept = store.entries.remove(index);
        let path = PathBuf::from(&kept.file);
        let mut json = match read_json(&path) {
            Ok(Some(json)) => json,
            Ok(None) => Json::Object(Vec::new()),
            Err(problem) => return Err(error("cli_hook.unreadable", format!("{} cannot be read: {problem}", kept.file))),
        };
        event_entries(&mut json, &kept.event)
            .ok_or_else(|| error("cli_hook.unreadable", format!("The hooks of {} are not a list", kept.file)))?
            .push(kept.entry.clone());
        write_json(&path, &json)?;
        write_json(&store_path, &store)?;
    } else {
        let kept = take_from_file(files, id)?.ok_or_else(|| not_found(id))?;
        store.entries.push(kept.clone());
        if let Err(failure) = write_json(&store_path, &store) {
            // The entry is out of its file: put it back rather than lose it.
            let path = PathBuf::from(&kept.file);
            if let Ok(Some(mut json)) = read_json(&path) {
                if let Some(entries) = event_entries(&mut json, &kept.event) {
                    entries.push(kept.entry);
                    let _ = write_json(&path, &json);
                }
            }
            return Err(failure);
        }
    }
    Ok(list(files, data_dir))
}

/// Deletes the hook `id`: from its CLI file when on, from Cortex's keeping when off.
pub fn remove(files: &[HookFile], data_dir: &Path, id: &str) -> Result<CliHooksDto, ErrorDto> {
    let _editing = EDITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut store = read_store(data_dir).map_err(|problem| store_unreadable(data_dir, problem))?;
    if let Some(index) = store.entries.iter().position(|kept| id_of(&kept.file, &kept.event, &kept.entry) == id) {
        store.entries.remove(index);
        write_json(&data_dir.join(STORE), &store)?;
    } else if take_from_file(files, id)?.is_none() {
        return Err(not_found(id));
    }
    Ok(list(files, data_dir))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAUDE: &str = r#"{
  "permissions": { "allow": ["Bash(npm test)"] },
  "model": "opus",
  "hooks": {
    "PreToolUse": [
      { "matcher": "Bash", "hooks": [{ "type": "command", "command": "guard.sh" }] }
    ],
    "Stop": [
      { "hooks": [{ "type": "command", "command": "notify.sh" }] }
    ]
  },
  "statusLine": { "type": "command", "command": "line.sh" }
}"#;

    fn setup() -> (tempfile::TempDir, Vec<HookFile>, PathBuf) {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join(".claude")).unwrap();
        std::fs::write(home.path().join(".claude/settings.json"), CLAUDE).unwrap();
        std::fs::create_dir_all(home.path().join(".cursor")).unwrap();
        std::fs::write(
            home.path().join(".cursor/hooks.json"),
            r#"{"version":1,"hooks":{"beforeShellExecution":[{"command":"check.sh"}]}}"#,
        )
        .unwrap();
        let data = home.path().join("data");
        std::fs::create_dir_all(&data).unwrap();
        let files = hook_files(home.path(), &[]);
        (home, files, data)
    }

    #[test]
    fn the_hooks_of_each_cli_are_read_with_their_event_matcher_and_commands() {
        let (_home, files, data) = setup();
        let view = list(&files, &data);
        let seen: Vec<_> = view
            .hooks
            .iter()
            .map(|hook| (hook.runtime.as_str(), hook.event.as_str(), hook.matcher.as_deref(), hook.commands.join(",")))
            .collect();
        assert_eq!(
            seen,
            [
                ("claude-code", "PreToolUse", Some("Bash"), "guard.sh".to_owned()),
                ("claude-code", "Stop", None, "notify.sh".to_owned()),
                ("cursor", "beforeShellExecution", None, "check.sh".to_owned()),
            ]
        );
        assert!(view.hooks.iter().all(|hook| hook.enabled));
    }

    #[test]
    fn turning_a_hook_off_keeps_a_copy_and_on_again_puts_it_back_without_touching_the_rest() {
        let (home, files, data) = setup();
        let settings = home.path().join(".claude/settings.json");
        let id = list(&files, &data).hooks[0].id.clone();

        let off = set_enabled(&files, &data, &id, false).unwrap();
        let text = std::fs::read_to_string(&settings).unwrap();
        assert!(!text.contains("guard.sh"));
        assert!(!text.contains("PreToolUse"), "an emptied event goes with its last entry");
        let order: Vec<_> = ["permissions", "model", "hooks", "statusLine"].iter().map(|key| text.find(key).unwrap()).collect();
        assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "the keys keep their order: {text}");
        let kept = off.hooks.iter().find(|hook| !hook.enabled).unwrap();
        assert_eq!(kept.commands, ["guard.sh"]);

        let on = set_enabled(&files, &data, &kept.id, true).unwrap();
        assert!(on.hooks.iter().all(|hook| hook.enabled));
        assert!(std::fs::read_to_string(&settings).unwrap().contains("guard.sh"));
    }

    #[test]
    fn removing_deletes_an_entry_on_or_off() {
        let (home, files, data) = setup();
        let ids: Vec<_> = list(&files, &data).hooks.iter().map(|hook| hook.id.clone()).collect();
        let off = set_enabled(&files, &data, &ids[1], false).unwrap();
        let kept = off.hooks.iter().find(|hook| !hook.enabled).unwrap().id.clone();

        remove(&files, &data, &kept).unwrap();
        let after = remove(&files, &data, &ids[2]).unwrap();

        assert_eq!(after.hooks.len(), 1);
        assert_eq!(after.hooks[0].commands, ["guard.sh"]);
        assert!(!std::fs::read_to_string(home.path().join(".cursor/hooks.json")).unwrap().contains("check.sh"));
        assert_eq!(remove(&files, &data, "missing").unwrap_err().code, "cli_hook.not_found");
    }

    #[test]
    fn an_unreadable_file_is_reported_and_the_others_still_listed() {
        let (home, files, data) = setup();
        std::fs::write(home.path().join(".cursor/hooks.json"), "{ not json").unwrap();
        let view = list(&files, &data);
        assert_eq!(view.hooks.len(), 2);
        assert_eq!(view.problems.len(), 1);
    }
}
