//! Skill folders on disk (ADR 0014): the global skills directory and the
//! `.cortex/skills` folder of each Project. Skills of other tools (ADR 0043:
//! `.claude/skills`, `.agents/skills`, `.codex/skills`, `.opencode/skills` of a
//! Project and of the user's home) are plain `SKILL.md` folders, found at any
//! depth up to three; their name and description come from the front matter
//! and the approval covers every file of the folder tree. Each child folder of
//! Cortex's own folders is one skill:
//! only regular files, among them its manifest and its content, and the
//! fingerprint covers every one of them, so nothing reaches an Agent from a
//! skill folder that the user did not approve. Links are not followed: a
//! skills folder, a skill folder or a file that is a link is reported, never
//! read, so a skill's files always live in its own folder. Nothing here writes
//! to a skill.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use cortex_domain::ports::SkillSourcePort;
use cortex_domain::project::Project;
use cortex_domain::skill::{
    DEFAULT_CONTENT_FILE, FoundSkill, InvalidSkill, MANIFEST_FILE, SkillCatalog, SkillDefinition,
    SkillId, SkillManifest, SkillSource,
};
use sha2::{Digest, Sha256};

/// Where a Project keeps its skills, under its root.
pub const PROJECT_SKILLS_DIR: [&str; 2] = [".cortex", "skills"];
/// Skill folders read per skills folder; the rest are reported, not read.
const MAX_SKILL_FOLDERS: usize = 256;
/// Files of one skill folder at most, and their bytes in all.
const MAX_FILES_PER_SKILL: usize = 32;
const MAX_SKILL_BYTES: u64 = 1024 * 1024;
const MAX_MANIFEST_BYTES: usize = 64 * 1024;
const MAX_CONTENT_BYTES: usize = 256 * 1024;
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// The skills folders of other tools (ADR 0043), as `(id tag, folder under the
/// root)`; a root is a Project's or the user's home. The tag keeps
/// `.claude/skills/x` and `.agents/skills/x` apart in the ids.
const FOUND_ROOTS: [(&str, &[&str]); 4] = [
    ("claude", &[".claude", "skills"]),
    ("agents", &[".agents", "skills"]),
    ("codex", &[".codex", "skills"]),
    ("opencode", &[".opencode", "skills"]),
];
/// The one skills folder that is only in the user's home.
const USER_ONLY_ROOT: (&str, &[&str]) = ("opencode-config", &[".config", "opencode", "skills"]);
/// How deep a skill may sit below its skills folder (`synced/<id>/<skill>`).
const MAX_FOUND_DEPTH: usize = 3;
/// A found skill's whole tree is hashed: files and bytes at most.
const MAX_FOUND_FILES: usize = 2_000;
const MAX_FOUND_BYTES: u64 = 32 * 1024 * 1024;
const MAX_TREE_DEPTH: usize = 8;

pub struct FileSkillSource {
    global_dir: PathBuf,
    user_home: Option<PathBuf>,
}

impl FileSkillSource {
    /// `global_dir` holds the global skills (`<data dir>/skills`).
    pub fn new(global_dir: PathBuf) -> Self {
        Self {
            global_dir,
            user_home: None,
        }
    }

    /// Also reads the skills folders of the user's home (`~/.claude/skills`
    /// and the like) as global skills.
    pub fn with_user_home(mut self, home: Option<PathBuf>) -> Self {
        self.user_home = home;
        self
    }
}

fn found_dirs(root: &Path, parts: &[&str]) -> Vec<PathBuf> {
    let mut dir = root.to_path_buf();
    parts
        .iter()
        .map(|part| {
            dir = dir.join(part);
            dir.clone()
        })
        .collect()
}

impl SkillSourcePort for FileSkillSource {
    fn discover(&self, projects: &[Project]) -> SkillCatalog {
        let mut catalog = SkillCatalog::default();
        read_source(
            std::slice::from_ref(&self.global_dir),
            &SkillSource::Global,
            Layout::Cortex,
            &mut catalog,
        );
        let mut user_dirs = Vec::new();
        if let Some(home) = &self.user_home {
            for (tag, parts) in FOUND_ROOTS.into_iter().chain([USER_ONLY_ROOT]) {
                let dirs = found_dirs(home, parts);
                user_dirs.extend(dirs.last().cloned());
                read_source(&dirs, &SkillSource::Global, Layout::Found(tag), &mut catalog);
            }
        }
        for project in projects {
            let source = SkillSource::Project(project.project_id().clone());
            // `.cortex` and `.cortex/skills`: neither may be a link.
            let dirs = found_dirs(project.root_path(), &PROJECT_SKILLS_DIR);
            // A Project rooted at the workspace's own data directory shares its
            // skills folder with the global skills: listed once, as global.
            if dirs.last() != Some(&self.global_dir) {
                read_source(&dirs, &source, Layout::Cortex, &mut catalog);
            }
            for (tag, parts) in FOUND_ROOTS {
                let dirs = found_dirs(project.root_path(), parts);
                // A Project rooted at the home folder shares the user's folders.
                if dirs.last().is_some_and(|last| user_dirs.contains(last)) {
                    continue;
                }
                read_source(&dirs, &source, Layout::Found(tag), &mut catalog);
            }
        }
        catalog
    }
}

/// How the folders of one skills folder are read.
#[derive(Clone, Copy)]
enum Layout<'a> {
    /// Cortex's own folder: each child is a skill, by `skill.json`.
    Cortex,
    /// A folder of another tool, under this tag: skills are the folders with a
    /// `SKILL.md`, at any depth up to [`MAX_FOUND_DEPTH`].
    Found(&'a str),
}

/// Adds the skills of the last of `dirs`. A missing folder has none; one that
/// is a link (any of `dirs`) is reported and not read.
fn read_source(dirs: &[PathBuf], source: &SkillSource, layout: Layout<'_>, catalog: &mut SkillCatalog) {
    let dir = dirs.last().expect("a skills folder");
    let report = |problem: String, catalog: &mut SkillCatalog| {
        let all = match layout {
            Layout::Cortex => "*".to_owned(),
            Layout::Found(tag) => format!("{tag}/*"),
        };
        catalog.invalid.push(InvalidSkill {
            skill_id: SkillId::new(source, &all),
            source: source.clone(),
            folder_path: dir.clone(),
            problem,
        });
    };
    if let Some(link) = dirs.iter().find(|dir| is_link(dir)) {
        return report(
            format!("{} is a link; links are not followed", link.display()),
            catalog,
        );
    }
    if let Layout::Found(tag) = layout {
        let mut count = 0;
        if let Err(problem) = walk_found(dir, &mut Vec::new(), tag, source, catalog, &mut count) {
            report(problem, catalog);
        }
        return;
    }
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            return report(
                format!("the skills folder cannot be read: {error}"),
                catalog,
            );
        }
    };
    let mut folders = Vec::new();
    for entry in entries {
        match entry.and_then(|entry| Ok((entry.file_type()?, entry.path()))) {
            Ok((file_type, path)) if file_type.is_dir() || file_type.is_symlink() => {
                folders.push((path, file_type.is_symlink()));
            }
            // Loose files of the skills folder are not skills.
            Ok(_) => {}
            Err(error) => {
                return report(
                    format!("the skills folder cannot be read: {error}"),
                    catalog,
                );
            }
        }
    }
    folders.sort();
    if folders.len() > MAX_SKILL_FOLDERS {
        report(
            format!(
                "the skills folder has {} entries; only the first {MAX_SKILL_FOLDERS} are read",
                folders.len()
            ),
            catalog,
        );
        folders.truncate(MAX_SKILL_FOLDERS);
    }
    for (folder, link) in folders {
        let read = if link {
            Err("the skill folder is a link; links are not followed".to_owned())
        } else {
            read_folder(&folder, source)
        };
        match read {
            Ok(definition) => catalog.skills.push(definition),
            Err(problem) => catalog.invalid.push(InvalidSkill {
                skill_id: SkillId::new(
                    source,
                    &folder
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
                source: source.clone(),
                folder_path: folder,
                problem,
            }),
        }
    }
}

/// A folder of Cortex's own skills folders: a skill by `skill.json`, or, with
/// no manifest but a `SKILL.md`, a plain skill of the other tools' convention.
fn read_folder(folder: &Path, source: &SkillSource) -> Result<SkillDefinition, String> {
    if !folder.join(MANIFEST_FILE).exists() && folder.join(DEFAULT_CONTENT_FILE).is_file() {
        return read_found(folder, source, &folder_name(folder));
    }
    read_skill(folder, source)
}

fn folder_name(folder: &Path) -> String {
    folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Adds the skills below `dir`: each folder that holds a `SKILL.md` is one (and
/// is not entered); the others are entered down to [`MAX_FOUND_DEPTH`]. A link
/// to a folder is reported, never followed. Fails only when `dir` itself
/// cannot be read; a missing one has no skills.
fn walk_found(
    dir: &Path,
    rel: &mut Vec<String>,
    tag: &str,
    source: &SkillSource,
    catalog: &mut SkillCatalog,
    count: &mut usize,
) -> Result<(), String> {
    let unreadable = |error: io::Error| format!("the skills folder cannot be read: {error}");
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(unreadable(error)),
    };
    let mut folders = Vec::new();
    for entry in entries {
        let entry = entry.map_err(unreadable)?;
        let file_type = entry.file_type().map_err(unreadable)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let path = entry.path();
        let is_folder = file_type.is_dir() || (file_type.is_symlink() && path.is_dir());
        if is_folder && !matches!(name.as_str(), ".git" | "node_modules") {
            folders.push((name, path, file_type.is_symlink()));
        }
    }
    folders.sort();
    for (name, folder, link) in folders {
        rel.push(name);
        let id_folder = format!("{tag}/{}", rel.join("/"));
        let read = if link {
            Err("the skill folder is a link; links are not followed".to_owned())
        } else if fs::symlink_metadata(folder.join(DEFAULT_CONTENT_FILE)).is_ok() {
            if *count == MAX_SKILL_FOLDERS {
                rel.pop();
                return Err(format!(
                    "more than {MAX_SKILL_FOLDERS} skills here; the rest are not read"
                ));
            }
            *count += 1;
            read_found(&folder, source, &id_folder)
        } else {
            // Not a skill: a folder of skills, entered unless it is too deep.
            if rel.len() < MAX_FOUND_DEPTH
                && let Err(problem) = walk_found(&folder, rel, tag, source, catalog, count)
            {
                catalog.invalid.push(InvalidSkill {
                    skill_id: SkillId::new(source, &format!("{id_folder}/*")),
                    source: source.clone(),
                    folder_path: folder.clone(),
                    problem,
                });
            }
            rel.pop();
            continue;
        };
        match read {
            Ok(definition) => catalog.skills.push(definition),
            Err(problem) => catalog.invalid.push(InvalidSkill {
                skill_id: SkillId::new(source, &id_folder),
                source: source.clone(),
                folder_path: folder,
                problem,
            }),
        }
        rel.pop();
    }
    Ok(())
}

/// A plain `SKILL.md` skill: its name, version and description from the front
/// matter, and a fingerprint of the whole folder, which no link may enter.
fn read_found(
    folder: &Path,
    source: &SkillSource,
    id_folder: &str,
) -> Result<SkillDefinition, String> {
    let content_path = folder.join(DEFAULT_CONTENT_FILE);
    if is_link(&content_path) {
        return Err(format!(
            "{DEFAULT_CONTENT_FILE} is a link; links are not followed"
        ));
    }
    let mut bytes = Vec::new();
    fs::File::open(&content_path)
        .and_then(|file| {
            file.take(MAX_CONTENT_BYTES as u64 + 1)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("{DEFAULT_CONTENT_FILE} cannot be read: {error}"))?;
    if bytes.len() > MAX_CONTENT_BYTES {
        return Err(too_large(DEFAULT_CONTENT_FILE, MAX_CONTENT_BYTES));
    }
    let text = std::str::from_utf8(bytes.strip_prefix(UTF8_BOM).unwrap_or(&bytes))
        .map_err(|_| format!("{DEFAULT_CONTENT_FILE} is not UTF-8 text"))?;
    let front = front_matter(text);
    let fingerprint = fingerprint_tree(folder)?;
    SkillDefinition::found(
        source.clone(),
        folder.to_path_buf(),
        id_folder,
        FoundSkill {
            name: front.name.unwrap_or_else(|| folder_name(folder)),
            version: front.version,
            description: front.description.unwrap_or_else(|| first_line(text)),
        },
        fingerprint,
    )
}

/// The first line of the body that says something: not blank, not a heading.
fn first_line(text: &str) -> String {
    let body = match front_matter_end(text) {
        Some(end) => &text[end..],
        None => text,
    };
    body.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .unwrap_or_default()
        .to_owned()
}

#[derive(Debug, Default, PartialEq, Eq)]
struct FrontMatter {
    name: Option<String>,
    version: Option<String>,
    description: Option<String>,
}

/// Where the body begins when `text` opens with a `---` front matter.
fn front_matter_end(text: &str) -> Option<usize> {
    let mut lines = text.split_inclusive('\n');
    if lines.next()?.trim_end() != "---" {
        return None;
    }
    let mut at = text.find('\n')? + 1;
    for line in lines {
        at += line.len();
        if matches!(line.trim_end(), "---" | "...") {
            return Some(at);
        }
    }
    None
}

/// The `name`, `description` and `version` (or `metadata.version`) of a
/// `---` front matter: the YAML of a skill is flat text, so a small reader
/// does (plain, quoted and `>`/`|` block values, continued on indented lines).
fn front_matter(text: &str) -> FrontMatter {
    let Some(end) = front_matter_end(text) else {
        return FrontMatter::default();
    };
    let block = &text[..end];
    // Top-level `key: value` lines, each with the indented lines after it.
    let mut entries: Vec<(&str, &str, Vec<&str>)> = Vec::new();
    for line in block.lines().skip(1) {
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            if let Some(last) = entries.last_mut() {
                last.2.push(line.trim());
            }
        } else if let Some((key, rest)) = line.split_once(':') {
            entries.push((key.trim(), rest.trim(), Vec::new()));
        }
    }
    let value = |key: &str| {
        entries
            .iter()
            .find(|(name, ..)| *name == key)
            .map(|(_, first, rest)| scalar(first, rest))
            .filter(|value| !value.is_empty())
    };
    let nested_version = entries
        .iter()
        .find(|(name, ..)| *name == "metadata")
        .and_then(|(_, _, rest)| {
            rest.iter()
                .find_map(|line| line.strip_prefix("version:"))
                .map(|version| scalar(version.trim(), &[]))
        });
    FrontMatter {
        name: value("name"),
        version: value("version").or(nested_version),
        description: value("description"),
    }
}

/// A YAML scalar: `first` is what follows the key, `rest` its continuation.
fn scalar(first: &str, rest: &[&str]) -> String {
    let joined = std::iter::once(first)
        .chain(rest.iter().copied())
        .collect::<Vec<_>>()
        .join(" ");
    let block = first.starts_with(['|', '>']);
    let text = if block { rest.join(" ") } else { joined };
    let text = text.trim();
    if let Some(quoted) = text.strip_prefix('"') {
        let mut value = String::new();
        let mut chars = quoted.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') | Some('t') => value.push(' '),
                    Some(other) => value.push(other),
                    None => {}
                },
                '"' => break,
                other => value.push(other),
            }
        }
        return value;
    }
    if let Some(quoted) = text.strip_prefix('\'') {
        let mut value = String::new();
        let mut chars = quoted.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                    value.push('\'');
                    continue;
                }
                break;
            }
            value.push(c);
        }
        return value;
    }
    text.to_owned()
}

/// SHA-256 of a whole skill folder: each file's relative path, length and
/// bytes, in name order. Links are refused, so what is hashed is what a
/// runtime reads; `.git` and `node_modules` are not part of a skill.
fn fingerprint_tree(folder: &Path) -> Result<String, String> {
    let mut hasher = Sha256::new();
    let (mut files, mut budget) = (0, MAX_FOUND_BYTES);
    hash_dir(folder, "", 0, &mut hasher, &mut files, &mut budget)?;
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn hash_dir(
    dir: &Path,
    prefix: &str,
    depth: usize,
    hasher: &mut Sha256,
    files: &mut usize,
    budget: &mut u64,
) -> Result<(), String> {
    if depth > MAX_TREE_DEPTH {
        return Err(format!(
            "the skill folder is nested more than {MAX_TREE_DEPTH} levels deep"
        ));
    }
    let unreadable = |error: io::Error| format!("the skill folder cannot be read: {error}");
    let mut entries = Vec::new();
    for entry in fs::read_dir(dir).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("{} is not a valid file name", name.to_string_lossy()))?;
        entries.push((name, entry.path(), entry.file_type().map_err(unreadable)?));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    for (name, path, file_type) in entries {
        let rel = format!("{prefix}{name}");
        if file_type.is_symlink() {
            return Err(format!("{rel} is a link; links are not followed"));
        }
        if file_type.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules") {
                continue;
            }
            hasher.update(b"d");
            hasher.update((rel.len() as u64).to_le_bytes());
            hasher.update(rel.as_bytes());
            hash_dir(&path, &format!("{rel}/"), depth + 1, hasher, files, budget)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        *files += 1;
        if *files > MAX_FOUND_FILES {
            return Err(format!(
                "the skill folder has more than {MAX_FOUND_FILES} files"
            ));
        }
        let mut file = fs::File::open(&path).map_err(unreadable)?;
        let length = file.metadata().map_err(unreadable)?.len();
        *budget = budget.checked_sub(length).ok_or_else(|| {
            format!(
                "the skill folder holds more than {} MiB",
                MAX_FOUND_BYTES / (1024 * 1024)
            )
        })?;
        hasher.update(b"f");
        hasher.update((rel.len() as u64).to_le_bytes());
        hasher.update(rel.as_bytes());
        hasher.update(length.to_le_bytes());
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = file
                .read(&mut buffer)
                .map_err(|error| format!("{rel} cannot be read: {error}"))?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
    }
    Ok(())
}

fn read_skill(folder: &Path, source: &SkillSource) -> Result<SkillDefinition, String> {
    let files = read_files(folder)?;
    let manifest_bytes = files
        .get(MANIFEST_FILE)
        .ok_or_else(|| format!("{MANIFEST_FILE} is missing"))?;
    if manifest_bytes.len() > MAX_MANIFEST_BYTES {
        return Err(too_large(MANIFEST_FILE, MAX_MANIFEST_BYTES));
    }
    let json = manifest_bytes
        .strip_prefix(UTF8_BOM)
        .unwrap_or(manifest_bytes);
    let manifest: SkillManifest = serde_path_to_error::deserialize(
        &mut serde_json::Deserializer::from_slice(json),
    )
    .map_err(|error| {
        format!(
            "{MANIFEST_FILE} is not valid: {}: {}",
            error.path(),
            error.inner()
        )
    })?;
    let content_file = manifest.content_file()?;
    let content = files
        .get(content_file)
        .ok_or_else(|| format!("{content_file} is missing"))?;
    if content.len() > MAX_CONTENT_BYTES {
        return Err(too_large(content_file, MAX_CONTENT_BYTES));
    }
    if std::str::from_utf8(content).is_err() {
        return Err(format!("{content_file} is not UTF-8 text"));
    }
    let fingerprint = fingerprint(&files);
    SkillDefinition::new(source.clone(), folder.to_path_buf(), manifest, fingerprint)
}

/// Every file of a skill folder by name: regular files only (a folder or a
/// link inside is refused), at most [`MAX_FILES_PER_SKILL`] and
/// [`MAX_SKILL_BYTES`] in all.
fn read_files(folder: &Path) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let unreadable = |error: io::Error| format!("the skill folder cannot be read: {error}");
    let mut files = BTreeMap::new();
    let mut budget = MAX_SKILL_BYTES;
    for entry in fs::read_dir(folder).map_err(unreadable)? {
        let entry = entry.map_err(unreadable)?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|name| format!("{} is not a valid file name", name.to_string_lossy()))?;
        let file_type = entry.file_type().map_err(unreadable)?;
        if file_type.is_symlink() {
            return Err(format!("{name} is a link; links are not followed"));
        }
        if !file_type.is_file() {
            return Err(format!(
                "{name} is a folder; a skill folder holds only files"
            ));
        }
        if files.len() == MAX_FILES_PER_SKILL {
            return Err(format!(
                "the skill folder has more than {MAX_FILES_PER_SKILL} files"
            ));
        }
        let mut bytes = Vec::new();
        fs::File::open(entry.path())
            .and_then(|file| file.take(budget + 1).read_to_end(&mut bytes))
            .map_err(|error| format!("{name} cannot be read: {error}"))?;
        budget = budget.checked_sub(bytes.len() as u64).ok_or_else(|| {
            format!(
                "the skill folder holds more than {} KiB",
                MAX_SKILL_BYTES / 1024
            )
        })?;
        files.insert(name, bytes);
    }
    Ok(files)
}

fn is_link(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink())
}

fn too_large(name: &str, limit: usize) -> String {
    format!("{name} is larger than {} KiB", limit / 1024)
}

/// SHA-256 of every file of the skill folder, by name: each name and content
/// with its length first, in hex.
fn fingerprint(files: &BTreeMap<String, Vec<u8>>) -> String {
    let mut hasher = Sha256::new();
    for (name, bytes) in files {
        hasher.update((name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update((bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    }
    hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use cortex_domain::ids::ProjectId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::skill::SkillScope;
    use cortex_domain::time::Timestamp;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;

    fn write_skill(dir: &Path, folder: &str, manifest: &serde_json::Value, content: &str) {
        let folder = dir.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join(MANIFEST_FILE), manifest.to_string()).unwrap();
        fs::write(folder.join("SKILL.md"), content).unwrap();
    }

    fn manifest(name: &str, scope: serde_json::Value) -> serde_json::Value {
        json!({"name": name, "version": "1.0.0", "description": "Guidance", "scope": scope})
    }

    fn project(root: &Path) -> Project {
        Project::new(
            ProjectId::from_string("p1"),
            DisplayName::try_from("Project".to_owned()).unwrap(),
            root.to_path_buf(),
            Timestamp::from_unix_millis(1),
        )
    }

    fn project_skills(root: &Path) -> PathBuf {
        root.join(".cortex").join("skills")
    }

    #[test]
    fn a_project_at_the_workspace_data_dir_lists_its_skills_once_as_global() {
        let root = TempDir::new().unwrap();
        let skills = root.path().join(".cortex").join("skills");
        write_skill(
            &skills,
            "style",
            &manifest("style", json!("global")),
            "# Style",
        );

        let catalog = FileSkillSource::new(skills).discover(&[project(root.path())]);

        assert!(catalog.invalid.is_empty(), "{:?}", catalog.invalid);
        let ids: Vec<&str> = catalog
            .skills
            .iter()
            .map(|skill| skill.skill_id().as_str())
            .collect();
        assert_eq!(ids, ["global/style"]);
    }

    #[test]
    fn finds_global_and_project_skills_in_folder_order() {
        let data = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write_skill(
            data.path(),
            "style",
            &manifest("style", json!("global")),
            "# Style",
        );
        write_skill(
            data.path(),
            "review",
            &manifest("review", json!("global")),
            "# Review",
        );
        write_skill(
            &project_skills(root.path()),
            "review",
            &manifest("review", json!("project")),
            "# Project review",
        );
        fs::write(data.path().join("notes.txt"), "not a skill").unwrap();

        let catalog =
            FileSkillSource::new(data.path().to_path_buf()).discover(&[project(root.path())]);

        assert!(catalog.invalid.is_empty(), "{:?}", catalog.invalid);
        let ids: Vec<&str> = catalog
            .skills
            .iter()
            .map(|skill| skill.skill_id().as_str())
            .collect();
        assert_eq!(ids, ["global/review", "global/style", "project/p1/review"]);
        assert_eq!(
            catalog.skills[2].scope(),
            &SkillScope::Project(ProjectId::from_string("p1"))
        );
        assert_eq!(
            catalog.skills[0].content_path(),
            data.path().join("review").join("SKILL.md")
        );
        assert_eq!(catalog.skills[0].fingerprint().len(), 64);
    }

    #[test]
    fn missing_skill_folders_have_no_skills() {
        let data = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();

        let catalog = FileSkillSource::new(data.path().join("skills"))
            .discover(&[project(&root.path().join("gone"))]);

        assert_eq!(catalog, SkillCatalog::default());
    }

    #[test]
    fn a_folder_that_is_not_a_valid_skill_is_reported_and_never_fails_the_catalog() {
        let data = TempDir::new().unwrap();
        write_skill(
            data.path(),
            "good",
            &manifest("good", json!("global")),
            "# Good",
        );
        write_skill(data.path(), "bad-json", &json!("x"), "");
        fs::write(
            data.path().join("bad-json").join(MANIFEST_FILE),
            "{ not json",
        )
        .unwrap();
        let mut with_permission = manifest("perm", json!("global"));
        with_permission["permissions"] = json!(["git.force_push"]);
        write_skill(data.path(), "perm", &with_permission, "# Perm");
        write_skill(
            data.path(),
            "no-content",
            &manifest("nc", json!("global")),
            "",
        );
        fs::remove_file(data.path().join("no-content").join("SKILL.md")).unwrap();
        write_skill(data.path(), "huge", &manifest("huge", json!("global")), "");
        fs::write(
            data.path().join("huge").join("SKILL.md"),
            "x".repeat(MAX_CONTENT_BYTES + 1),
        )
        .unwrap();
        write_skill(
            data.path(),
            "Bad Name",
            &manifest("bad", json!("global")),
            "# Bad",
        );
        fs::create_dir_all(data.path().join("empty")).unwrap();

        let catalog = FileSkillSource::new(data.path().to_path_buf()).discover(&[]);

        assert_eq!(catalog.skills.len(), 1);
        let problems: Vec<(&str, &str)> = catalog
            .invalid
            .iter()
            .map(|invalid| (invalid.skill_id.as_str(), invalid.problem.as_str()))
            .collect();
        let problem = |id: &str| {
            problems
                .iter()
                .find(|(found, _)| *found == id)
                .unwrap_or_else(|| panic!("{id} is reported: {problems:?}"))
                .1
        };
        assert!(problem("global/bad-json").starts_with("skill.json is not valid"));
        assert!(problem("global/perm").contains("unknown field `permissions`"));
        assert_eq!(problem("global/no-content"), "SKILL.md is missing");
        assert!(problem("global/huge").contains("larger than 256 KiB"));
        assert!(problem("global/Bad Name").contains("folder name"));
        assert_eq!(problem("global/empty"), "skill.json is missing");
    }

    #[test]
    fn the_fingerprint_follows_the_content_and_a_bom_is_accepted() {
        let data = TempDir::new().unwrap();
        write_skill(
            data.path(),
            "review",
            &manifest("review", json!("global")),
            "v1",
        );
        let source = FileSkillSource::new(data.path().to_path_buf());
        let first = source.discover(&[]).skills[0].fingerprint().to_owned();

        fs::write(data.path().join("review").join("SKILL.md"), "v2").unwrap();
        let mut with_bom = UTF8_BOM.to_vec();
        with_bom.extend(manifest("review", json!("global")).to_string().bytes());
        fs::write(data.path().join("review").join(MANIFEST_FILE), with_bom).unwrap();
        let catalog = source.discover(&[]);

        assert!(catalog.invalid.is_empty(), "{:?}", catalog.invalid);
        assert_ne!(catalog.skills[0].fingerprint(), first);
    }

    #[test]
    fn every_file_of_the_folder_is_approved_with_it_and_nothing_else_may_live_there() {
        let data = TempDir::new().unwrap();
        write_skill(
            data.path(),
            "review",
            &manifest("review", json!("global")),
            "# Review",
        );
        write_skill(
            data.path(),
            "nested",
            &manifest("nested", json!("global")),
            "# N",
        );
        fs::create_dir_all(data.path().join("nested").join("scripts")).unwrap();
        let source = FileSkillSource::new(data.path().to_path_buf());
        let first = source.discover(&[]).skills[0].fingerprint().to_owned();

        fs::write(data.path().join("review").join("notes.txt"), "added later").unwrap();
        let catalog = source.discover(&[]);

        assert_ne!(
            catalog.skills[0].fingerprint(),
            first,
            "a file added after the approval changes the skill"
        );
        assert_eq!(catalog.invalid.len(), 1);
        assert_eq!(catalog.invalid[0].skill_id.as_str(), "global/nested");
        assert_eq!(
            catalog.invalid[0].problem,
            "scripts is a folder; a skill folder holds only files"
        );
    }

    #[test]
    fn linked_skills_and_skills_folders_are_reported_and_never_read() {
        let junction = |link: &Path, target: &Path| {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .unwrap();
            assert!(made.status.success(), "{made:?}");
        };
        let data = TempDir::new().unwrap();
        let elsewhere = TempDir::new().unwrap();
        write_skill(
            elsewhere.path(),
            "outside",
            &manifest("outside", json!("global")),
            "# O",
        );
        write_skill(
            elsewhere.path(),
            "shared",
            &manifest("shared", json!("project")),
            "# S",
        );
        fs::create_dir_all(data.path().join("skills")).unwrap();
        junction(
            &data.path().join("skills").join("outside"),
            &elsewhere.path().join("outside"),
        );
        let root = TempDir::new().unwrap();
        junction(&root.path().join(".cortex"), elsewhere.path());

        let catalog =
            FileSkillSource::new(data.path().join("skills")).discover(&[project(root.path())]);

        assert!(catalog.skills.is_empty(), "{:?}", catalog.skills);
        let problems: Vec<(&str, &str)> = catalog
            .invalid
            .iter()
            .map(|invalid| (invalid.skill_id.as_str(), invalid.problem.as_str()))
            .collect();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert_eq!(
            problems[0],
            (
                "global/outside",
                "the skill folder is a link; links are not followed"
            )
        );
        assert_eq!(problems[1].0, "project/p1/*");
        assert!(
            problems[1]
                .1
                .ends_with(".cortex is a link; links are not followed")
        );
    }

    fn write_plain(dir: &Path, folder: &str, front: &str) {
        let folder = dir.join(folder);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("SKILL.md"), format!("---\n{front}---\n\n# Body\n")).unwrap();
    }

    #[test]
    fn the_front_matter_of_a_skill_is_read_as_plain_quoted_and_block_text() {
        let front = front_matter(
            "---\nname: graft\ndescription: This repo is indexed by graft/. For ANY task\n  here, get your context.\n---\n# T\n",
        );
        assert_eq!(front.name.as_deref(), Some("graft"));
        assert_eq!(
            front.description.as_deref(),
            Some("This repo is indexed by graft/. For ANY task here, get your context.")
        );
        let quoted = front_matter(
            "---\r\nname: \"think-fable\"\r\ndescription: \"Adaptive: say \\\"hi\\\" - ok\"\r\nmetadata:\r\n  version: \"1.2.3\"\r\n---\r\nbody",
        );
        assert_eq!(quoted.name.as_deref(), Some("think-fable"));
        assert_eq!(
            quoted.description.as_deref(),
            Some("Adaptive: say \"hi\" - ok")
        );
        assert_eq!(quoted.version.as_deref(), Some("1.2.3"));
        let block = front_matter("---\nname: x\ndescription: >-\n  first line\n  second line\n---\n");
        assert_eq!(block.description.as_deref(), Some("first line second line"));
        assert_eq!(front_matter("# no front matter\n"), FrontMatter::default());
        assert_eq!(first_line("---\nname: x\n---\n\n# Title\n\nDoes a thing.\n"), "Does a thing.");
    }

    #[test]
    fn skills_of_other_tools_are_found_with_the_id_of_their_folder_and_tool() {
        let home = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let data = TempDir::new().unwrap();
        // The same name under two tools of one Project: two skills, two ids.
        write_plain(&root.path().join(".claude").join("skills"), "graft", "name: graft\ndescription: Claude copy\n");
        write_plain(&root.path().join(".agents").join("skills"), "graft", "name: graft\ndescription: Agents copy\n");
        // A skill with folders inside, and a skills folder that nests them.
        let user = home.path().join(".claude").join("skills");
        write_plain(&user, "think", "name: think\ndescription: Deep\nmetadata:\n  version: 2.0.0\n");
        fs::create_dir_all(user.join("think").join("evals")).unwrap();
        fs::write(user.join("think").join("evals").join("case.md"), "x").unwrap();
        write_plain(&user.join("synced").join("uuid"), "docs", "name: docs\ndescription: Nested\n");
        // Cortex's own folder takes a SKILL.md with no skill.json too.
        write_plain(&project_skills(root.path()), "own", "name: own\ndescription: Own\n");

        let catalog = FileSkillSource::new(data.path().join("skills"))
            .with_user_home(Some(home.path().to_path_buf()))
            .discover(&[project(root.path())]);

        assert!(catalog.invalid.is_empty(), "{:?}", catalog.invalid);
        let mut found: Vec<(&str, &str, &str)> = catalog
            .skills
            .iter()
            .map(|skill| (skill.skill_id().as_str(), skill.name(), skill.version()))
            .collect();
        found.sort();
        assert_eq!(
            found,
            [
                ("global/claude/synced/uuid/docs", "docs", "0.0.0"),
                ("global/claude/think", "think", "2.0.0"),
                ("project/p1/agents/graft", "graft", "0.0.0"),
                ("project/p1/claude/graft", "graft", "0.0.0"),
                ("project/p1/own", "own", "0.0.0"),
            ]
        );
        let think = catalog.skills.iter().find(|skill| skill.name() == "think").unwrap();
        assert_eq!(think.scope(), &SkillScope::Global);
        assert_eq!(think.content_path(), user.join("think").join("SKILL.md"));
    }

    #[test]
    fn a_change_anywhere_in_a_found_skill_changes_its_fingerprint_and_a_link_refuses_it() {
        let root = TempDir::new().unwrap();
        let skills = root.path().join(".claude").join("skills");
        write_plain(&skills, "deep", "name: deep\ndescription: D\n");
        fs::create_dir_all(skills.join("deep").join("refs")).unwrap();
        let reference = skills.join("deep").join("refs").join("a.md");
        fs::write(&reference, "one").unwrap();
        let source = FileSkillSource::new(root.path().join("none"));
        let fingerprint = |source: &FileSkillSource| {
            let catalog = source.discover(&[project(root.path())]);
            assert!(catalog.invalid.is_empty(), "{:?}", catalog.invalid);
            catalog.skills[0].fingerprint().to_owned()
        };

        let before = fingerprint(&source);
        assert_eq!(before, fingerprint(&source), "stable while nothing changes");
        fs::write(&reference, "two").unwrap();
        assert_ne!(before, fingerprint(&source));

        // A skill folder that is a link is reported, not read.
        let elsewhere = TempDir::new().unwrap();
        write_plain(elsewhere.path(), "outside", "name: outside\ndescription: O\n");
        let made = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(skills.join("linked"))
            .arg(elsewhere.path().join("outside"))
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
        let catalog = source.discover(&[project(root.path())]);
        assert_eq!(catalog.skills.len(), 1);
        assert_eq!(catalog.invalid.len(), 1, "{:?}", catalog.invalid);
        assert_eq!(catalog.invalid[0].skill_id.as_str(), "project/p1/claude/linked");
    }
}
