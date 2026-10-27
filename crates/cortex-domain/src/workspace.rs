//! Write scopes and isolated workspaces (sprint session 11, ADR 0027): how
//! Tasks of one project run at once without stepping on each other. Both are
//! opt-in on the Task, and a Task that asks for neither runs as before, in
//! the project folder.
//!
//! - **Lease.** A Task that declares `paths` (its write scope: project-relative,
//!   `/` separated, a folder covering everything under it) holds a lease on
//!   them while an attempt of it runs. The `RUNNING` Execution is the lease,
//!   like the reservations of ADR 0024: nothing else stores it. The scheduler
//!   keeps a Task whose scope overlaps a running one waiting
//!   (`waiting.paths_leased`), and `Orchestrator::start_attempt` checks it
//!   again under its lock, so the lease is taken in the very write that
//!   starts the attempt. Every end of the attempt releases it, and so does the
//!   boot recovery, which ends every attempt it finds running.
//! - **Isolation.** A Task that requires [`WORKSPACE_ISOLATION`] runs every
//!   attempt in its own Git worktree under the Cortex data directory, through
//!   the [`WorkspacePort`]: the folder the user works in is never written by
//!   it. Its result stays there until a person integrates it, which stages
//!   the changes in the project folder and never commits to the user's
//!   branch, merges, pushes or deletes anything of the user's. Only the
//!   Runtime of an Agent that declares the capability gets such a Task.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::execution::Execution;
use crate::ids::{CorrelationId, ExecutionId, TaskId};
use crate::task::{Objective, Task, TaskState};
use crate::time::Timestamp;
use crate::verification::Approver;

/// The requirement of a Task that runs in its own worktree, and the
/// capability of a runtime that can run a turn in another folder.
pub const WORKSPACE_ISOLATION: &str = "workspace_isolation";
/// The prefix of every cause a workspace gives; an attempt that ends with one
/// blocks its Task for a person instead of failing it.
pub const WORKSPACE_CAUSE_PREFIX: &str = "workspace.";
/// Most paths a Task declares as its write scope.
pub const MAX_PATHS_PER_TASK: usize = 8;

/// The worktree the attempts of a Task run in, as the attempt that used it
/// recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workspace {
    /// Absolute and canonical, under the Cortex data directory.
    pub path: PathBuf,
    /// [`branch_of`] its Task.
    pub branch: String,
    /// The commit it was created from.
    pub base: String,
}

/// A person brought the result of a Task into the project folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Integration {
    /// The attempt whose workspace was integrated: the one that completed
    /// the Task.
    pub execution_id: ExecutionId,
    /// The commit of the workspace's branch whose changes were staged.
    pub commit: String,
    /// How many files the changes touch.
    pub files: u32,
    pub approver: Approver,
    pub integrated_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// What [`WorkspacePort::integrate`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Integrated {
    pub commit: String,
    pub files: u32,
}

/// The branch of a Task's worktree.
pub fn branch_of(task_id: &TaskId) -> String {
    format!("cortex/{task_id}")
}

impl Objective {
    /// What integrating `task_id` brings into the project folder: the
    /// workspace the attempt that completed it ran in, and that attempt.
    /// `task.state_conflict` when the Task is not `COMPLETED`, when that
    /// attempt ran in the project folder, or when it was integrated already.
    pub fn workspace_to_integrate(
        &self,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<(&Task, &ExecutionId, &Workspace), CortexError> {
        let task = self
            .task(task_id)
            .ok_or_else(|| Task::not_found_error(task_id, correlation_id))?;
        if let Some(integration) = task.integration() {
            return Err(not_integrable(
                task_id,
                &format!(
                    "it was integrated already, at {}",
                    integration.integrated_at.to_rfc3339()
                ),
                correlation_id,
            ));
        }
        let result = match (task.status(), task.result()) {
            (TaskState::Completed, Some(result)) => result,
            _ => {
                return Err(not_integrable(
                    task_id,
                    &format!(
                        "it is {}, and only the result of a COMPLETED task is integrated",
                        task.status().as_str()
                    ),
                    correlation_id,
                ));
            }
        };
        let workspace = self
            .execution(&result.execution_id)
            .and_then(Execution::workspace)
            .ok_or_else(|| {
                not_integrable(
                    task_id,
                    "the attempt that completed it ran in the project folder: nothing waits in a workspace",
                    correlation_id,
                )
            })?;
        Ok((task, &result.execution_id, workspace))
    }
}

/// Why `task_id` is not integrated now.
pub fn not_integrable(task_id: &TaskId, why: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "task.state_conflict",
        ErrorCategory::User,
        format!("Task {task_id} cannot be integrated: {why}"),
        correlation_id,
    )
    .with_remediation("Integrate a COMPLETED task that ran in its own workspace, once.")
}

/// Whether two declared paths can name the same file: equal, or one is a
/// folder holding the other. Compared part by part, ignoring case and the
/// trailing dots and spaces Windows ignores, so two spellings of one file
/// always overlap (a false overlap only makes a Task wait).
pub fn paths_overlap(a: &str, b: &str) -> bool {
    let parts = |path: &str| -> Vec<String> {
        path.split('/')
            .map(|part| part.trim_end_matches(['.', ' ']).to_lowercase())
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    let shorter = a.len().min(b.len());
    a[..shorter] == b[..shorter]
}

/// The first path of `scope` that overlaps one of `other`.
pub fn overlapping<'a>(scope: &'a [String], other: &[String]) -> Option<&'a str> {
    scope
        .iter()
        .find(|path| other.iter().any(|held| paths_overlap(path, held)))
        .map(String::as_str)
}

/// Creates, proves and integrates the worktrees of Tasks. The implementation
/// owns every Git detail; the Core only says which Task, in which project
/// folder (`root`, the top of a Git repository), and acts on the outcome. A
/// worktree is never touched unless its identity is proven: it is the one of
/// that Task, where Cortex puts it, registered by the project's repository
/// on [`branch_of`] the Task. Every call may run Git for a while: none may be
/// made under a Core lock.
pub trait WorkspacePort: Send + Sync {
    /// The worktree of `task_id`: created from the repository's `HEAD` the
    /// first time, the same one afterwards once proven, with what earlier
    /// attempts left in it. `earlier` is what an earlier attempt recorded;
    /// one that names another place is `workspace.unowned`. A worktree the
    /// repository still lists but whose folder is gone is `workspace.lost`
    /// (a person must decide: the work of those attempts is not there), not
    /// created again. A folder at its place that is not proven to be it is
    /// `workspace.unowned` and left as it is.
    fn prepare(
        &self,
        root: &Path,
        task_id: &TaskId,
        earlier: Option<&Workspace>,
        correlation_id: &CorrelationId,
    ) -> Result<Workspace, CortexError>;

    /// Brings the changes of `workspace` into the working tree at `root`,
    /// staged and not committed: they are committed on the worktree's own
    /// branch first (`message`), then squashed onto the project folder. Refused
    /// with nothing changed when the user's index holds staged changes, when
    /// the changes conflict with the project's `HEAD`, or when they would
    /// overwrite a local change.
    fn integrate(
        &self,
        root: &Path,
        task_id: &TaskId,
        workspace: &Workspace,
        message: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Integrated, CortexError>;

    /// Removes the worktree once its identity is proven and nothing in it is
    /// left uncommitted; its branch stays. `workspace.unowned` otherwise.
    fn remove(
        &self,
        root: &Path,
        task_id: &TaskId,
        workspace: &Workspace,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// A Core without workspaces: an isolated Task is refused.
pub struct NoWorkspaces;

impl WorkspacePort for NoWorkspaces {
    fn prepare(
        &self,
        _: &Path,
        _: &TaskId,
        _: Option<&Workspace>,
        correlation_id: &CorrelationId,
    ) -> Result<Workspace, CortexError> {
        Err(unsupported(correlation_id))
    }

    fn integrate(
        &self,
        _: &Path,
        _: &TaskId,
        _: &Workspace,
        _: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Integrated, CortexError> {
        Err(unsupported(correlation_id))
    }

    fn remove(
        &self,
        _: &Path,
        _: &TaskId,
        _: &Workspace,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Err(unsupported(correlation_id))
    }
}

fn unsupported(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "workspace.unsupported",
        ErrorCategory::User,
        "This Cortex has no workspaces",
        correlation_id,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_overlaps_itself_its_folders_and_what_they_hold_only() {
        for (a, b) in [
            ("src/a.rs", "src/a.rs"),
            ("src", "src/a.rs"),
            ("src/a.rs", "src"),
            ("src/deep", "src/deep/er/x.txt"),
        ] {
            assert!(paths_overlap(a, b), "{a} and {b}");
        }
        for (a, b) in [
            ("src/a.rs", "src/b.rs"),
            ("src", "srcs/a.rs"),
            ("src/a", "src/ab"),
            ("docs", "src"),
        ] {
            assert!(!paths_overlap(a, b), "{a} and {b}");
        }
    }

    #[test]
    fn two_spellings_of_one_windows_file_overlap() {
        for (a, b) in [
            ("Src/A.rs", "src/a.rs"),
            ("src./a.rs", "src/a.rs"),
            ("src /a.rs", "src/a.rs"),
            ("SRC", "src/x"),
        ] {
            assert!(paths_overlap(a, b), "{a} and {b}");
        }
    }

    #[test]
    fn the_first_overlapping_path_of_a_scope_is_named() {
        let scope = vec!["docs".to_owned(), "src/a.rs".to_owned()];

        assert_eq!(overlapping(&scope, &["src".to_owned()]), Some("src/a.rs"));
        assert_eq!(overlapping(&scope, &["tests".to_owned()]), None);
        assert_eq!(overlapping(&scope, &[]), None);
        assert_eq!(overlapping(&[], &["src".to_owned()]), None);
    }

    #[test]
    fn the_branch_names_the_task() {
        assert_eq!(branch_of(&TaskId::from_string("0192-ab")), "cortex/0192-ab");
    }
}
