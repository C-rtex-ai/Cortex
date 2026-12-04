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

/// The `cortex` command of collaboration (WIT-22), built once for the run, in
/// the folder the Core looks for it in: the one above this test binary's
/// `deps`.
#[allow(dead_code)]
pub fn cortex_command() -> &'static Path {
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::OnceLock;

    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
        let mut build = Command::new(cargo);
        build.args(["build", "--quiet", "-p", "cortex-cli"]);
        if !cfg!(debug_assertions) {
            build.arg("--release");
        }
        let status = build.status().expect("cargo runs");
        assert!(status.success(), "the cortex command builds");
        let profile = if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        };
        let deps = std::env::current_exe().unwrap();
        // The test binary is not always in `<profile>/deps` (CI puts it under `build/`),
        // so find the profile folder by name.
        let folder = deps
            .ancestors()
            .find(|p| p.file_name() == Some(std::ffi::OsStr::new(profile)))
            .unwrap()
            .to_path_buf();
        let name = if cfg!(windows) {
            "cortex.exe"
        } else {
            "cortex"
        };
        let path = folder.join(name);
        assert!(path.is_file(), "{} was built", path.display());
        // The app looks for `cortex` beside the running binary, or beside `deps`
        // when it runs from there. CI runs the test from `build/<crate>/out`, so
        // put a copy where the app looks.
        let exe_dir = deps.parent().unwrap();
        let beside = if exe_dir.file_name() == Some(std::ffi::OsStr::new("deps")) {
            exe_dir.parent().unwrap()
        } else {
            exe_dir
        };
        let placed = beside.join(name);
        if beside != folder {
            std::fs::copy(&path, &placed).expect("cortex is copied beside the test");
        }
        placed
    })
}
