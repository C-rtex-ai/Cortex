//! Architecture tests: fail when a crate depends on a layer it must not know
//! (Plan §6.5; crate dependencies are what the compiler lets a crate import,
//! so checking them checks every import), and when a CLI's executable, flag or
//! protocol message appears outside its runtime adapter (TODO 7.7).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// Cortex crates each layer may depend on. Every workspace member must appear
/// here, so a new crate has to declare its layer.
const ALLOWED: &[(&str, &[&str])] = &[
    ("cortex-domain", &[]),
    ("cortex-application", &["cortex-domain"]),
    ("cortex-infrastructure", &["cortex-domain"]),
    // A runtime adapter only translates (Plan §6.5, §10.4): it reaches the
    // Core and the Process Manager through Domain ports, never another adapter.
    ("cortex-runtime-claude-code", &["cortex-domain"]),
    ("cortex-runtime-codex", &["cortex-domain"]),
    ("cortex-runtime-opencode", &["cortex-domain"]),
    ("cortex-runtime-kilo", &["cortex-domain"]),
    ("cortex-runtime-cursor", &["cortex-domain"]),
    ("cortex-runtime-antigravity", &["cortex-domain"]),
    (
        "cortex-bootstrap",
        &[
            "cortex-domain",
            "cortex-application",
            "cortex-infrastructure",
            "cortex-runtime-claude-code",
            "cortex-runtime-codex",
            "cortex-runtime-opencode",
            "cortex-runtime-kilo",
            "cortex-runtime-cursor",
            "cortex-runtime-antigravity",
            "cortex-mcp",
        ],
    ),
    // Presentation reaches the Core only through the Cortex API and starts it
    // through the composition root: never Domain or Infrastructure directly.
    (
        "cortex-desktop",
        &["cortex-application", "cortex-bootstrap"],
    ),
    // The MCP server is a Presentation surface too, but the composition root
    // starts it: it only knows the Cortex API.
    ("cortex-mcp", &["cortex-application"]),
    // The `cortex` command an Agent runs (WIT-22) is a client of the MCP
    // endpoint, not of the Core: it knows no other Cortex crate.
    ("cortex-cli", &[]),
];

/// The desktop framework is a Presentation concern.
const PRESENTATION_ONLY: &[&str] = &["tauri", "tauri-build"];
const PRESENTATION_CRATE: &str = "cortex-desktop";

fn workspace_dependencies() -> BTreeMap<String, Vec<String>> {
    let output = Command::new(env!("CARGO"))
        .args([
            "metadata",
            "--format-version",
            "1",
            "--no-deps",
            "--offline",
        ])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .expect("cargo metadata runs");
    assert!(
        output.status.success(),
        "cargo metadata failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Value = serde_json::from_slice(&output.stdout).unwrap();
    metadata["packages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            let dependencies = package["dependencies"]
                .as_array()
                .unwrap()
                .iter()
                .map(|dependency| dependency["name"].as_str().unwrap().to_owned())
                .collect();
            (package["name"].as_str().unwrap().to_owned(), dependencies)
        })
        .collect()
}

#[test]
fn layers_depend_only_on_what_the_dependency_rule_allows() {
    let workspace = workspace_dependencies();

    let mut members: Vec<&str> = workspace.keys().map(String::as_str).collect();
    let mut declared: Vec<&str> = ALLOWED.iter().map(|(name, _)| *name).collect();
    members.sort_unstable();
    declared.sort_unstable();
    assert_eq!(
        members, declared,
        "every workspace crate must declare its layer"
    );

    for (crate_name, allowed) in ALLOWED {
        for dependency in &workspace[*crate_name] {
            if workspace.contains_key(dependency) {
                assert!(
                    allowed.contains(&dependency.as_str()),
                    "{crate_name} must not depend on {dependency}"
                );
            }
            if PRESENTATION_ONLY.contains(&dependency.as_str()) {
                assert_eq!(
                    *crate_name, PRESENTATION_CRATE,
                    "{crate_name} must not depend on {dependency}"
                );
            }
        }
    }
}

// ------------------------------------------- CLI strings stay in adapters --

/// What only a runtime adapter may spell out (TODO 7.7, ADR 0009): the
/// executables, flags, protocol message names and configuration variables of
/// the CLIs. A runtime id (`claude-code`) is Core data and is not here, and
/// neither are product names in prose: the check is about CLI mechanics.
const CLI_STRINGS: &[&str] = &[
    // Executables.
    "claude.exe",
    "codex.exe",
    "opencode.exe",
    "opencode.cmd",
    "kilo.exe",
    "kilo.cmd",
    "agy.exe",
    // Subcommands and flags.
    "--input-format",
    "--output-format",
    "stream-json",
    "--permission-prompts",
    "--permission-prompt-tool",
    "--verbose",
    "--skip-git-repo-check",
    "--sandbox",
    "--model",
    "--json",
    "--cd",
    "--cwd",
    "--trust",
    "\"exec\"",
    "\"acp\"",
    "login status",
    // Protocol messages and fields.
    "control_request",
    "control_response",
    "error_during_execution",
    "aborted_streaming",
    "thread.started",
    "turn.completed",
    "turn.failed",
    "item.completed",
    "agent_message",
    "session/new",
    "session/prompt",
    "session/cancel",
    "session/request_permission",
    "session/set_config_option",
    "stopReason",
    // CLI configuration.
    "OPENCODE_PERMISSION",
    "KILO_CONFIG_CONTENT",
];

/// The production sources outside the adapters, relative to the repository
/// root: every crate but `cortex-runtime-*`, the desktop host and its UI.
/// Tests are out of scope (they may use real CLI command lines as data, and
/// the integration tests drive the real CLIs): `tests` and `test` directories,
/// `tests.rs` files and the trailing `#[cfg(test)] mod tests` of a file.
fn production_sources(root: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in fs::read_dir(root.join("crates")).unwrap() {
        let crate_dir = entry.unwrap().path();
        let name = crate_dir
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        if !name.starts_with("cortex-runtime-") {
            collect(&crate_dir.join("src"), &["rs"], &mut files);
        }
    }
    collect(
        &root.join("apps/desktop/src-tauri/src"),
        &["rs"],
        &mut files,
    );
    collect(
        &root.join("apps/desktop/ui/src"),
        &["ts", "tsx"],
        &mut files,
    );
    files
}

fn collect(dir: &Path, extensions: &[&str], files: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            if name != "tests" && name != "test" {
                collect(&path, extensions, files);
            }
        } else if name != "tests.rs"
            && path
                .extension()
                .is_some_and(|extension| extensions.iter().any(|wanted| extension == *wanted))
        {
            files.push(path);
        }
    }
}

/// The CLI strings in `source`, one `line: string` per hit, skipping every
/// `#[cfg(test)] mod tests` module (up to the brace that closes it at its own
/// indentation).
fn cli_strings_in(source: &str) -> Vec<String> {
    let lines: Vec<&str> = source.lines().collect();
    let mut hits = Vec::new();
    let mut closing: Option<String> = None;
    for (index, line) in lines.iter().enumerate() {
        if let Some(end) = &closing {
            if line.trim_end() == end {
                closing = None;
            }
            continue;
        }
        let next = lines.get(index + 1).copied().unwrap_or_default();
        if line.trim() == "#[cfg(test)]" && next.trim_start().starts_with("mod tests") {
            let indent = &next[..next.len() - next.trim_start().len()];
            closing = Some(format!("{indent}}}"));
            continue;
        }
        for cli in CLI_STRINGS.iter().filter(|cli| line.contains(**cli)) {
            hits.push(format!("{}: {cli}", index + 1));
        }
    }
    hits
}

#[test]
fn no_cli_string_lives_outside_the_runtime_adapters() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let sources = production_sources(&root);
    assert!(
        sources.len() > 50,
        "the scan found the sources: {}",
        sources.len()
    );

    let hits: Vec<String> = sources
        .iter()
        .flat_map(|path| {
            let source = fs::read_to_string(path).unwrap();
            cli_strings_in(&source)
                .into_iter()
                .map(move |hit| format!("{}:{hit}", path.display()))
        })
        .collect();

    assert!(
        hits.is_empty(),
        "CLI details belong in a runtime adapter crate (ADR 0009):\n{}",
        hits.join("\n")
    );
}

/// The check is not vacuous: a flag in Core code is found, while the same
/// text in a trailing test module is not.
#[test]
fn the_cli_string_check_finds_a_flag_in_production_code_only() {
    let core = "fn start() {\n    let args = [\"-p\", \"--permission-prompts\", \"none\"];\n}\n";
    let tested = "mod os {\n    #[cfg(test)]\n    mod tests {\n        const LINE: &str = \"claude.exe -p\";\n    }\n    const FLAG: &str = \"--sandbox\";\n}\n";

    assert_eq!(cli_strings_in(core), ["2: --permission-prompts"]);
    assert_eq!(
        cli_strings_in(tested),
        ["6: --sandbox"],
        "only the code outside the test module counts"
    );
}

/// The use cases that approve, list and revoke remote OAuth clients belong to
/// the Cortex window (ADR 0010): the MCP surface, which anyone who reaches the
/// public URL talks to, must never call them, or a bearer could approve its
/// own request.
#[test]
fn the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases() {
    const DESKTOP_ONLY: [&str; 4] = [
        "pending_oauth_authorizations",
        "decide_oauth_authorization",
        "oauth_clients",
        "revoke_oauth_client",
    ];
    let sources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../cortex-mcp/src");
    let mut hits = Vec::new();
    for entry in fs::read_dir(&sources).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|extension| extension == "rs") {
            let text = fs::read_to_string(&path).unwrap();
            for name in DESKTOP_ONLY {
                if text.contains(name) {
                    hits.push(format!("{}: {name}", path.display()));
                }
            }
        }
    }
    assert!(
        hits.is_empty(),
        "desktop-only use cases in cortex-mcp:\n{}",
        hits.join("\n")
    );
}
