//! Shared by the integration tests whose Tasks must complete (ADR 0020).

use std::fs;
use std::path::Path;

use serde_json::{Value, json};

pub const VERIFIED_PROJECT: &str = "verified-project";

/// Registers the project at `project_dir` before the Core boots, with a
/// verification that passes (`hostname` exits 0): a Task completes only on
/// evidence, and `config.json` is read at boot, so both must exist first.
/// Keeps what `config.json` already says. Idempotent.
#[allow(dead_code)]
pub fn seed_verified_project(data_dir: &Path, project_dir: &Path) {
    seed_project(data_dir, project_dir, json!({ "command": ["hostname"] }));
}

/// The same with the verification entry `verification` (its `command` and
/// the other fields of `verification.projects.<id>`).
#[allow(dead_code)]
pub fn seed_project(data_dir: &Path, project_dir: &Path, verification: Value) {
    let config_path = data_dir.join("config.json");
    let mut config: Value = fs::read_to_string(&config_path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "schema_version": 1 }));
    config["verification"] = json!({ "projects": { VERIFIED_PROJECT: verification } });
    fs::write(&config_path, config.to_string()).unwrap();
    let projects = data_dir.join("projects.json");
    if !projects.exists() {
        let record = json!({
            "schema_version": 1,
            "projects": [{
                "project_id": VERIFIED_PROJECT,
                "name": "Demo",
                "root_path": project_dir,
                "created_at": 1_000,
            }],
        });
        fs::write(projects, record.to_string()).unwrap();
    }
}
