//! Architecture test (Plan §6.5): fails when a crate depends on a layer it must
//! not know. Crate dependencies are what the compiler lets a crate import, so
//! checking them checks every import.

use std::collections::BTreeMap;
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
    (
        "cortex-bootstrap",
        &[
            "cortex-domain",
            "cortex-application",
            "cortex-infrastructure",
            "cortex-runtime-claude-code",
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
