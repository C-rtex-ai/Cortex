//! Snapshots (ADR 0043): a compressed copy of a Project's folder, taken before
//! the first session of the Project starts, so a person can put the files
//! back as they were. The domain states what a snapshot is and what it leaves
//! out; the Infrastructure compresses and extracts.
//!
//! - `.git` and the folders other tools rebuild ([`EXCLUDED_DIRS`]) are in
//!   no snapshot, and a restore never touches them: history and build output
//!   are not the Agents' edits.
//! - A file larger than [`MAX_FILE_BYTES`] is left out, and a restore leaves
//!   alone a file of that size that the snapshot does not have.
//! - Links are never followed, and a restore never writes outside the folder.

use crate::error::CortexError;
use crate::ids::{CorrelationId, ProjectId};
use crate::project::Project;
use crate::time::Timestamp;

/// Snapshots kept per Project; the oldest go first.
pub const KEPT_PER_PROJECT: usize = 5;
/// A Project with more files, or more bytes in all, is not snapshotted.
pub const MAX_SNAPSHOT_FILES: usize = 100_000;
pub const MAX_SNAPSHOT_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// A file larger than this is left out of the snapshot.
pub const MAX_FILE_BYTES: u64 = 100 * 1024 * 1024;
/// Folders that are in no snapshot, at any depth, whatever their case.
pub const EXCLUDED_DIRS: [&str; 9] = [
    ".git",
    "node_modules",
    "target",
    "dist",
    ".venv",
    "venv",
    "__pycache__",
    ".next",
    ".turbo",
];

/// Whether a folder named `name` stays out of snapshots and restores.
pub fn is_excluded_dir(name: &str) -> bool {
    EXCLUDED_DIRS
        .iter()
        .any(|excluded| excluded.eq_ignore_ascii_case(name))
}

/// Why a snapshot was taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotReason {
    /// Before the first session of the Project started.
    Session,
    /// Before a restore replaced the files: it makes the restore undoable.
    Restore,
}

impl SnapshotReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Restore => "restore",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "session" => Some(Self::Session),
            "restore" => Some(Self::Restore),
            _ => None,
        }
    }
}

/// One snapshot of one Project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub snapshot_id: String,
    pub project_id: ProjectId,
    pub taken_at: Timestamp,
    pub reason: SnapshotReason,
    pub files: u32,
    /// What the files weigh, before compression.
    pub bytes: u64,
}

/// What a restore did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreReport {
    /// Files written back from the snapshot.
    pub restored: u32,
    /// Files that were not in the snapshot and were deleted.
    pub removed: u32,
    /// Files it could not write or delete (open in another program, for
    /// example): the rest of the restore went on.
    pub failed: Vec<String>,
}

/// Takes, lists and restores the snapshots of Projects. Each call is
/// independent and blocks while it works.
pub trait SnapshotPort: Send + Sync {
    /// Compresses the folder of `project`. Refused with `snapshot.too_large`
    /// (a folder past the limits above) or `snapshot.failed`. Keeps the
    /// newest [`KEPT_PER_PROJECT`] of the Project.
    fn take(
        &self,
        project: &Project,
        reason: SnapshotReason,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<SnapshotInfo, CortexError>;

    /// The snapshots of `project_id`, newest first.
    fn list(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<SnapshotInfo>, CortexError>;

    /// Puts the folder of `project` back as `snapshot` had it.
    fn restore(
        &self,
        snapshot: &SnapshotInfo,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<RestoreReport, CortexError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_output_and_history_stay_out_whatever_their_case() {
        for name in [".git", "node_modules", "Target", "DIST", ".venv"] {
            assert!(is_excluded_dir(name), "{name}");
        }
        for name in ["src", "build", "gitlab", "targets"] {
            assert!(!is_excluded_dir(name), "{name}");
        }
    }

    #[test]
    fn a_reason_round_trips_through_its_name() {
        for reason in [SnapshotReason::Session, SnapshotReason::Restore] {
            assert_eq!(SnapshotReason::parse(reason.as_str()), Some(reason));
        }
        assert_eq!(SnapshotReason::parse("other"), None);
    }
}
