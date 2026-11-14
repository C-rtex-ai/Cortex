//! What the project's own Git repository says (session 06, ADR 0041): changed files, recent commits and the diff of
//! one changed file. Git is the only source of the working tree; GitHub is never asked about it.
//!
//! Everything read is bounded and cleaned before it leaves the infrastructure: terminal sequences out, token shapes
//! and private-key blocks masked. The text is for the person's screen only; nothing here hands it to an agent.

use std::path::Path;

use crate::error::{CortexError, ErrorCategory};
use crate::ids::CorrelationId;
use crate::redaction::{REDACTED, Redactor};

/// Most changed files listed; more is `truncated`.
pub const MAX_CHANGED_FILES: usize = 500;
/// Most commits listed.
pub const MAX_HISTORY: usize = 50;
/// Most bytes and lines of one diff, and of one line, kept.
pub const MAX_DIFF_BYTES: usize = 256 * 1024;
pub const MAX_DIFF_LINES: usize = 5_000;
pub const MAX_DIFF_LINE_CHARS: usize = 2_000;

pub const GIT_MISSING: &str = "repository.git_missing";
pub const NOT_A_REPOSITORY: &str = "repository.not_a_repository";
pub const UNREADABLE: &str = "repository.unreadable";
pub const PATH_NOT_CHANGED: &str = "repository.path_not_changed";

/// A repository error with its fixed message.
pub fn error(code: &'static str, correlation_id: &CorrelationId) -> CortexError {
    let (category, message, remediation) = match code {
        GIT_MISSING => (
            ErrorCategory::User,
            "Git was not found, so the repository cannot be read",
            "Install Git, then retry.",
        ),
        NOT_A_REPOSITORY => (
            ErrorCategory::User,
            "The project folder is not in a Git repository",
            "Run `git init` there, or choose a project that is a repository.",
        ),
        PATH_NOT_CHANGED => (
            ErrorCategory::User,
            "That file has no change to show",
            "Refresh the list of changes and pick a file from it.",
        ),
        _ => (
            ErrorCategory::Integration,
            "Git could not read the repository",
            "Check the folder and retry.",
        ),
    };
    CortexError::new(code, category, message, correlation_id).with_remediation(remediation)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeKind {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Untracked,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Relative to the top of the repository, `/` separated.
    pub path: String,
    /// The old path of a rename or copy.
    pub original_path: Option<String>,
    pub kind: ChangeKind,
    pub staged: bool,
    pub unstaged: bool,
}

/// The working tree as Git reports it now; never an opinion of GitHub.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepositoryChanges {
    /// `None` when `HEAD` is detached.
    pub branch: Option<String>,
    pub detached: bool,
    /// The local upstream (`origin/main`), when the branch has one.
    pub upstream: Option<String>,
    /// Commits ahead of / behind the last known state of the upstream (no fetch is made).
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    /// Short id of `HEAD`; `None` before the first commit.
    pub head: Option<String>,
    pub files: Vec<ChangedFile>,
    /// More than [`MAX_CHANGED_FILES`] changed, or Git's answer was cut.
    pub truncated: bool,
}

impl RepositoryChanges {
    pub fn file(&self, path: &str) -> Option<&ChangedFile> {
        self.files.iter().find(|file| file.path == path)
    }

    pub fn is_clean(&self) -> bool {
        self.files.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitSummary {
    pub id: String,
    pub short_id: String,
    /// The author's name only, never the address.
    pub author: String,
    /// ISO 8601.
    pub date: String,
    pub subject: String,
}

/// The diff of one file, cleaned and bounded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDiff {
    pub path: String,
    pub lines: Vec<String>,
    pub truncated: bool,
    pub binary: bool,
    /// Something shaped like a secret was replaced by `[REDACTED]`.
    pub secrets_masked: bool,
}

/// A remote of the repository that points to github.com.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalGitHubRemote {
    pub name: String,
    /// `owner/name`; the URL itself, and any credential in it, is never kept.
    pub full_name: String,
}

/// The project's repository, read-only. Implementations run Git without hooks, without optional locks and without
/// file filters, and write nothing.
pub trait LocalRepositoryPort: Send + Sync {
    fn changes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<RepositoryChanges, CortexError>;
    fn history(
        &self,
        root: &Path,
        limit: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<CommitSummary>, CortexError>;
    /// The diff of `path` against `HEAD`; `repository.path_not_changed` unless `path` is in `changes` now.
    fn diff(
        &self,
        root: &Path,
        path: &str,
        correlation_id: &CorrelationId,
    ) -> Result<FileDiff, CortexError>;
    fn github_remotes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<LocalGitHubRemote>, CortexError>;
}

/// The text of a diff as it may be shown: terminal sequences out, token shapes masked, a private-key block
/// replaced by one line, each line and the whole bounded. Without a change to show (`Binary files … differ`) the
/// lines are empty and `binary` is set.
pub fn clean_diff(path: &str, raw: &str) -> FileDiff {
    let binary = raw
        .lines()
        .any(|line| line.starts_with("Binary files ") || line.starts_with("GIT binary patch"));
    let mut diff = FileDiff {
        path: path.to_owned(),
        lines: Vec::new(),
        truncated: false,
        binary,
        secrets_masked: false,
    };
    if binary {
        return diff;
    }
    let redactor = Redactor::default();
    let mut bytes = 0;
    let mut in_key = false;
    for line in raw.lines() {
        if diff.lines.len() >= MAX_DIFF_LINES || bytes >= MAX_DIFF_BYTES {
            diff.truncated = true;
            break;
        }
        if in_key {
            // Inside a private key: the lines are dropped until its end.
            in_key = !line.contains("-----END");
            continue;
        }
        // `PRIVATE KEY` without its dashes also covers `PGP PRIVATE KEY BLOCK`.
        let kept = if line.contains("-----BEGIN") && line.contains("PRIVATE KEY") {
            in_key = !line.contains("-----END");
            diff.secrets_masked = true;
            let marker = line.chars().next().filter(|c| matches!(c, '+' | '-' | ' '));
            format!("{}{REDACTED}", marker.map(String::from).unwrap_or_default())
        } else {
            let cleaned = redactor.clean_line(line);
            if cleaned.contains(REDACTED) && !line.contains(REDACTED) {
                diff.secrets_masked = true;
            }
            cleaned
        };
        let kept = if kept.chars().count() > MAX_DIFF_LINE_CHARS {
            diff.truncated = true;
            let mut clipped: String = kept.chars().take(MAX_DIFF_LINE_CHARS).collect();
            clipped.push('…');
            clipped
        } else {
            kept
        };
        bytes += kept.len() + 1;
        diff.lines.push(kept);
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_diff_is_kept_as_it_is() {
        let diff = clean_diff(
            "a.txt",
            "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1 @@\n-one\n+two\n",
        );
        assert_eq!(diff.lines.len(), 5);
        assert!(!diff.truncated && !diff.binary && !diff.secrets_masked);
    }

    #[test]
    fn a_token_is_masked_and_the_diff_says_so() {
        let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2");
        let diff = clean_diff("env", &format!("+TOKEN_FILE={token}\n+ok line\n"));
        assert!(diff.secrets_masked);
        assert!(diff.lines.iter().all(|line| !line.contains(&token)));
        assert!(diff.lines[0].contains(REDACTED));
        assert_eq!(diff.lines[1], "+ok line");
    }

    #[test]
    fn a_private_key_block_is_replaced_by_one_line_whole() {
        let raw = "+before\n+-----BEGIN RSA PRIVATE KEY-----\n+MIIEowIBAAKCAQEAsecretbody\n+more/body+=\n+-----END RSA PRIVATE KEY-----\n+after\n";
        let diff = clean_diff("key.pem", raw);
        assert!(diff.secrets_masked);
        assert_eq!(diff.lines, vec!["+before", "+[REDACTED]", "+after"]);
        assert!(diff.lines.iter().all(|line| !line.contains("secretbody")));
    }

    #[test]
    fn a_pgp_private_key_block_is_hidden_too() {
        let raw = "+-----BEGIN PGP PRIVATE KEY BLOCK-----\n+lQOYBGsecretbody\n+-----END PGP PRIVATE KEY BLOCK-----\n+after\n";
        let diff = clean_diff("key.asc", raw);
        assert_eq!(diff.lines, vec!["+[REDACTED]", "+after"]);
        assert!(diff.secrets_masked);
    }

    #[test]
    fn an_unterminated_private_key_hides_the_rest_of_the_diff() {
        let diff = clean_diff(
            "k",
            "+-----BEGIN PRIVATE KEY-----\n+AAAAsecret\n+BBBBsecret\n",
        );
        assert_eq!(diff.lines, vec!["+[REDACTED]"]);
    }

    #[test]
    fn a_big_diff_is_cut_by_lines_and_says_so() {
        let raw = "+x\n".repeat(MAX_DIFF_LINES + 10);
        let diff = clean_diff("big", &raw);
        assert_eq!(diff.lines.len(), MAX_DIFF_LINES);
        assert!(diff.truncated);
    }

    #[test]
    fn a_big_diff_is_cut_by_bytes_and_a_long_line_is_clipped() {
        let raw = format!("+{}\n", "y".repeat(1_000)).repeat(400);
        let diff = clean_diff("wide", &raw);
        assert!(diff.truncated);
        let total: usize = diff.lines.iter().map(|line| line.len() + 1).sum();
        assert!(total <= MAX_DIFF_BYTES + 1_100);

        let long = format!("+{}", "z".repeat(MAX_DIFF_LINE_CHARS + 50));
        let diff = clean_diff("long", &long);
        assert!(diff.truncated);
        assert_eq!(diff.lines[0].chars().count(), MAX_DIFF_LINE_CHARS + 1);
    }

    #[test]
    fn a_binary_file_has_no_lines() {
        let diff = clean_diff(
            "logo.png",
            "Binary files a/logo.png and b/logo.png differ\n",
        );
        assert!(diff.binary && diff.lines.is_empty());
    }

    #[test]
    fn terminal_sequences_in_a_file_are_removed() {
        let diff = clean_diff("t", "+\u{1b}[31mred\u{1b}[0m text\n");
        assert_eq!(diff.lines, vec!["+red text"]);
    }
}
