//! Skill folders on disk (ADR 0014): the global skills directory and the
//! `.cortex/skills` folder of each Project. Each child folder is one skill:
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
    InvalidSkill, MANIFEST_FILE, SkillCatalog, SkillDefinition, SkillId, SkillManifest, SkillSource,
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

pub struct FileSkillSource {
    global_dir: PathBuf,
}

impl FileSkillSource {
    /// `global_dir` holds the global skills (`<data dir>/skills`).
    pub fn new(global_dir: PathBuf) -> Self {
        Self { global_dir }
    }
}

impl SkillSourcePort for FileSkillSource {
    fn discover(&self, projects: &[Project]) -> SkillCatalog {
        let mut catalog = SkillCatalog::default();
        read_source(
            std::slice::from_ref(&self.global_dir),
            &SkillSource::Global,
            &mut catalog,
        );
        for project in projects {
            // `.cortex` and `.cortex/skills`: neither may be a link.
            let mut dirs = Vec::new();
            let mut dir = project.root_path().to_path_buf();
            for part in PROJECT_SKILLS_DIR {
                dir = dir.join(part);
                dirs.push(dir.clone());
            }
            read_source(
                &dirs,
                &SkillSource::Project(project.project_id().clone()),
                &mut catalog,
            );
        }
        catalog
    }
}

/// Adds the skills of the last of `dirs`, by folder name. A missing folder
/// has none; one that is a link (any of `dirs`) is reported and not read.
fn read_source(dirs: &[PathBuf], source: &SkillSource, catalog: &mut SkillCatalog) {
    let dir = dirs.last().expect("a skills folder");
    let report = |problem: String, catalog: &mut SkillCatalog| {
        catalog.invalid.push(InvalidSkill {
            skill_id: SkillId::new(source, "*"),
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
            read_skill(&folder, source)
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
}
