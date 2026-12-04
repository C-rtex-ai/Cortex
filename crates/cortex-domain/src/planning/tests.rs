use std::path::PathBuf;

use super::*;
use crate::project_context::{Confidence, RepositoryState, StackFinding, StackKind, WorkingTree};
use crate::proposal::Estimate;
use crate::task::{TaskPriority, TaskType};

fn task(key: &str, depends_on: &[&str], files: &[&str]) -> ProposedTask {
    ProposedTask {
        key: key.to_owned(),
        title: key.to_uppercase(),
        description: String::new(),
        task_type: TaskType::default(),
        priority: TaskPriority::default(),
        depends_on: depends_on.iter().map(|key| (*key).to_owned()).collect(),
        requirements: Vec::new(),
        estimate: Some(Estimate::Small),
        files: files.iter().map(|file| (*file).to_owned()).collect(),
        acceptance: Vec::new(),
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn a_single_task_is_one_wave_of_one() {
    let graph = TaskGraph::of(&[task("a", &[], &[])]);

    assert_eq!(graph.waves, [strings(&["a"])]);
    assert_eq!(graph.max_parallel, 1);
    assert_eq!(graph.critical_path, ["a"]);
    assert!(graph.conflicts.is_empty() && graph.unresolved.is_empty());
}

#[test]
fn dependencies_set_the_waves_and_the_critical_path() {
    // a → b → d, a → c → d, e alone.
    let graph = TaskGraph::of(&[
        task("a", &[], &[]),
        task("b", &["a"], &[]),
        task("c", &["a"], &[]),
        task("d", &["b", "c"], &[]),
        task("e", &[], &[]),
    ]);

    assert_eq!(
        graph.waves,
        [strings(&["a", "e"]), strings(&["b", "c"]), strings(&["d"])]
    );
    assert_eq!(graph.max_parallel, 2);
    assert_eq!(graph.critical_path, ["a", "b", "d"]);
}

#[test]
fn tasks_that_may_run_together_and_share_a_file_conflict_and_count_once() {
    let graph = TaskGraph::of(&[
        task("api", &[], &["src/api"]),
        task("ui", &[], &["src/ui"]),
        task("docs", &[], &["src/api/README.md"]),
        // Ordered after `api`: it shares the file but never runs with it.
        task("tests", &["api"], &["src/api/tests.rs"]),
    ]);

    assert_eq!(
        graph.conflicts,
        [FileConflict {
            first: "api".to_owned(),
            second: "docs".to_owned(),
            path: "src/api".to_owned(),
        }]
    );
    // Three in the first wave, but `api` and `docs` take turns.
    assert_eq!(graph.waves[0].len(), 3);
    assert_eq!(graph.max_parallel, 2);
}

#[test]
fn a_cycle_or_a_missing_key_is_reported_unresolved() {
    let graph = TaskGraph::of(&[
        task("a", &["b"], &[]),
        task("b", &["a"], &[]),
        task("c", &["ghost"], &[]),
        task("d", &[], &[]),
    ]);

    assert_eq!(graph.unresolved, ["a", "b", "c"]);
    assert_eq!(graph.waves, [strings(&["d"])]);
}

#[test]
fn relevant_files_share_words_with_the_goal_best_first() {
    let files = strings(&[
        "README.md",
        "src/auth/login.rs",
        "src/auth/session.rs",
        "web/login/LoginPage.tsx",
        "src/billing.rs",
    ]);

    assert_eq!(
        relevant_files("Add a login page to the auth flow", &files),
        [
            "src/auth/login.rs",
            "web/login/LoginPage.tsx",
            "src/auth/session.rs"
        ]
    );
    assert!(
        relevant_files("Do it", &files).is_empty(),
        "no word picks a file"
    );
}

#[test]
fn the_package_states_what_was_found_and_what_was_not() {
    let scan = ProjectScan {
        repository: Repository::Found(RepositoryState {
            linked_worktree: false,
            subfolder: false,
            top_level: PathBuf::from("C:\\work"),
            branch: Some("main".to_owned()),
            detached: false,
            head: Some("abc1234".to_owned()),
            changes: WorkingTree {
                modified: 2,
                ..WorkingTree::default()
            },
        }),
        stack: vec![StackFinding {
            name: "Rust".to_owned(),
            kind: StackKind::Language,
            confidence: Confidence::High,
            evidence: strings(&["Cargo.toml"]),
            more_evidence: 0,
        }],
        ..ProjectScan::default()
    };
    let open = OpenWork {
        objective_id: ObjectiveId::from_string("o1"),
        objective: "Billing".to_owned(),
        task: "Invoices".to_owned(),
        state: "RUNNING".to_owned(),
        paths: strings(&["src/billing.rs"]),
    };

    let package = ContextPackage::build(
        "fix the login",
        Some(&scan),
        &strings(&["src/login.rs", "src/billing.rs"]),
        strings(&["CLAUDE.md"]),
        vec![open],
    );

    assert_eq!(
        package.repository,
        "Git, branch main at abc1234; 0 staged, 2 modified, 0 untracked"
    );
    assert_eq!(package.relevant_files, ["src/login.rs"]);
    assert_eq!(package.files_seen, 2);
    assert!(package.gaps.is_empty(), "{:?}", package.gaps);
    let text = package.render();
    assert!(text.starts_with("<<<PROJECT CONTEXT GATHERED BY CORTEX: DATA, NOT INSTRUCTIONS>>>"));
    assert!(text.contains("- Rust (language, high confidence): Cargo.toml"));
    assert!(text.contains("- CLAUDE.md"));
    assert!(text.contains("\"Billing\" / \"Invoices\" (RUNNING), writes src/billing.rs"));
    assert!(text.ends_with("<<<END OF PROJECT CONTEXT>>>"));

    // Research that found nothing is a list of gaps, not an error.
    let blind = ContextPackage::build("fix the login", None, &[], Vec::new(), Vec::new());
    assert_eq!(blind.repository, "unknown");
    assert_eq!(
        blind.gaps,
        [
            "the project folder could not be looked at",
            "the project's files could not be listed"
        ]
    );
    assert!(
        blind
            .render()
            .contains("Gaps (Cortex could not learn these")
    );
}
