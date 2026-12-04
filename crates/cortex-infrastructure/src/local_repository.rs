//! The project's Git repository, read-only (session 06, ADR 0041): changed files, recent commits, the diff of one
//! changed file and the GitHub remotes of the folder.
//!
//! Git runs through the runner of `worktrees` (fixed arguments, no shell, hooks and `core.fsmonitor` off, no
//! optional lock), and every file filter the repository's configuration names is switched off for the call, so a
//! repository that arrives with a `clean` filter cannot make `status` or `diff` run a command. Nothing is written,
//! fetched or checked out. The diff text is cleaned and bounded by `cortex_domain::local_repository::clean_diff`.
//!
//! shortcut: the runner trims each output line, so a diff is read with `--output-indicator-context=:` (a context
//! line then starts with `:`, which is put back as a space) and the trailing spaces of a line are lost; a diff
//! larger than the limit is still produced by Git to its end, only what fits is kept. Upgrade with a runner that
//! hands raw lines and can stop the process once the limit is reached.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cortex_domain::error::CortexError;
use cortex_domain::github::parse_github_remote;
use cortex_domain::ids::CorrelationId;
use cortex_domain::local_repository::{
    ChangeKind, ChangedFile, CommitSummary, FileDiff, GIT_MISSING, LocalGitHubRemote,
    LocalRepositoryPort, MAX_CHANGED_FILES, MAX_DIFF_BYTES, MAX_HISTORY, NOT_A_REPOSITORY,
    PATH_NOT_CHANGED, RepositoryChanges, UNREADABLE, clean_diff, error,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::setup::find_in_dirs;

use crate::project_scan::{FsProjectScanner, neutralized_filters};
use crate::worktrees::{GIT, Git};

const LOCATE_TIMEOUT: Duration = Duration::from_secs(10);
const STATUS_TIMEOUT: Duration = Duration::from_secs(20);
const DIFF_TIMEOUT: Duration = Duration::from_secs(30);

/// Git, the top of the repository and the `-c` entries every call here gets.
struct Opened<'a> {
    git: Git<'a>,
    top: PathBuf,
    config: Vec<String>,
}

fn unreadable(reason: &str, correlation_id: &CorrelationId) -> CortexError {
    // Git's last line can hold a path or a URL: it goes to the log and to the window only after the token shapes are masked.
    let reason = Redactor::default().redact(reason);
    error(UNREADABLE, correlation_id).with_cause(std::io::Error::other(reason))
}

impl FsProjectScanner {
    fn open(&self, root: &Path, correlation_id: &CorrelationId) -> Result<Opened<'_>, CortexError> {
        let executable = find_in_dirs(self.locator.search_path().iter(), GIT)
            .ok_or_else(|| error(GIT_MISSING, correlation_id))?;
        let git = Git::new(executable, self.commands.as_ref(), &self.no_hooks);
        let located = git
            .run(
                root,
                &["rev-parse", "--show-toplevel"],
                LOCATE_TIMEOUT,
                correlation_id,
            )
            .map_err(|failure| error(UNREADABLE, correlation_id).with_cause(failure))?;
        if !located.succeeded() {
            let line = located.last_line().unwrap_or("Git gave no reason");
            return Err(if line.to_lowercase().contains("not a git repository") {
                error(NOT_A_REPOSITORY, correlation_id)
            } else {
                unreadable(line, correlation_id)
            });
        }
        let Some(top) = located
            .stdout
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
        else {
            return Err(unreadable("Git gave no top level", correlation_id));
        };
        // `status` and `diff` compare files with the index, so the file filters of the configuration are off.
        let mut config = neutralized_filters(&git, root, correlation_id).map_err(|reason| {
            unreadable(
                &format!("`git status` was not run: {reason}"),
                correlation_id,
            )
        })?;
        config.push("core.quotePath=false".to_owned());
        // `diff` refreshes a stale index by default, which writes `.git/index`: nothing here writes.
        config.push("diff.autoRefreshIndex=false".to_owned());
        Ok(Opened {
            git,
            top: PathBuf::from(top),
            config,
        })
    }

    fn status(
        opened: &Opened<'_>,
        correlation_id: &CorrelationId,
    ) -> Result<RepositoryChanges, CortexError> {
        let mut parser = StatusParser::default();
        let outcome = opened.git.run_lines(
            &opened.top,
            &opened.config,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--ignore-submodules=all",
            ],
            STATUS_TIMEOUT,
            &mut |line| parser.line(line),
            correlation_id,
        );
        match outcome {
            Ok(outcome) if !outcome.succeeded() => {
                return Err(unreadable(
                    outcome.last_line().unwrap_or("Git gave no reason"),
                    correlation_id,
                ));
            }
            // Too slow to finish: what came first is true, and the answer says it is cut.
            Err(_) if parser.header_seen() => parser.overflow = true,
            Err(failure) => {
                return Err(error(UNREADABLE, correlation_id).with_cause(failure));
            }
            Ok(_) => {}
        }
        parser.finish().ok_or_else(|| {
            unreadable(
                "Git answered in a way Cortex does not understand",
                correlation_id,
            )
        })
    }
}

impl LocalRepositoryPort for FsProjectScanner {
    fn changes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<RepositoryChanges, CortexError> {
        Self::status(&self.open(root, correlation_id)?, correlation_id)
    }

    fn history(
        &self,
        root: &Path,
        limit: usize,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<CommitSummary>, CortexError> {
        let opened = self.open(root, correlation_id)?;
        let count = format!("-n{}", limit.clamp(1, MAX_HISTORY));
        let mut commits = Vec::new();
        let redactor = Redactor::default();
        let outcome = opened
            .git
            .run_lines(
                &opened.top,
                &["log.showSignature=false".to_owned()],
                &[
                    "log",
                    &count,
                    "--no-color",
                    "--no-decorate",
                    "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%s",
                ],
                STATUS_TIMEOUT,
                &mut |line| {
                    let mut parts = line.splitn(5, '\u{1f}');
                    if let (Some(id), Some(short_id), Some(author), Some(date), Some(subject)) = (
                        parts.next(),
                        parts.next(),
                        parts.next(),
                        parts.next(),
                        parts.next(),
                    ) {
                        commits.push(CommitSummary {
                            id: id.to_owned(),
                            short_id: short_id.to_owned(),
                            author: redactor.clean_line(author),
                            date: date.to_owned(),
                            subject: redactor.clean_line(subject),
                        });
                    }
                },
                correlation_id,
            )
            .map_err(|failure| error(UNREADABLE, correlation_id).with_cause(failure))?;
        if !outcome.succeeded() {
            let line = outcome.last_line().unwrap_or("Git gave no reason");
            // A repository without a commit has no history, which is not a failure.
            return if line.contains("does not have any commits yet") {
                Ok(Vec::new())
            } else {
                Err(unreadable(line, correlation_id))
            };
        }
        Ok(commits)
    }

    fn diff(
        &self,
        root: &Path,
        path: &str,
        correlation_id: &CorrelationId,
    ) -> Result<FileDiff, CortexError> {
        let opened = self.open(root, correlation_id)?;
        let status = Self::status(&opened, correlation_id)?;
        let file = status
            .file(path)
            .ok_or_else(|| error(PATH_NOT_CHANGED, correlation_id))?;
        let literal = |path: &str| format!(":(literal){path}");
        let mut args: Vec<String> = ["diff", "--no-color", "--no-ext-diff", "--no-textconv"]
            .map(String::from)
            .to_vec();
        args.extend(
            [
                "--output-indicator-new=+",
                "--output-indicator-old=-",
                "--output-indicator-context=:",
            ]
            .map(String::from),
        );
        if file.kind == ChangeKind::Untracked || status.head.is_none() {
            // Nothing to compare with: the whole file is new.
            args.extend([
                "--no-index".to_owned(),
                "--".to_owned(),
                "/dev/null".to_owned(),
                file.path.clone(),
            ]);
        } else {
            args.extend([
                "-M".to_owned(),
                "HEAD".to_owned(),
                "--".to_owned(),
                literal(&file.path),
            ]);
            if let Some(original) = &file.original_path {
                args.push(literal(original));
            }
        }
        let args: Vec<&str> = args.iter().map(String::as_str).collect();

        let mut raw = String::new();
        let mut cut = false;
        let outcome = opened.git.run_lines(
            &opened.top,
            &opened.config,
            &args,
            DIFF_TIMEOUT,
            &mut |line| {
                if raw.len() >= MAX_DIFF_BYTES * 2 {
                    cut = true;
                    return;
                }
                // The runner clips a line it hands over to 400 characters and ends it with `…`.
                cut |= line.ends_with('…');
                match line.strip_prefix(':') {
                    Some(rest) => {
                        raw.push(' ');
                        raw.push_str(rest);
                    }
                    None => raw.push_str(line),
                }
                raw.push('\n');
            },
            correlation_id,
        );
        match outcome {
            // `--no-index` ends with 1 when the files differ.
            Ok(outcome) if matches!(outcome.exit_code, Some(0 | 1)) => {}
            Ok(outcome) => {
                return Err(unreadable(
                    outcome.last_line().unwrap_or("Git gave no reason"),
                    correlation_id,
                ));
            }
            Err(_) if !raw.is_empty() => cut = true,
            Err(failure) => return Err(error(UNREADABLE, correlation_id).with_cause(failure)),
        }
        let mut diff = clean_diff(&file.path, &raw);
        diff.truncated |= cut;
        Ok(diff)
    }

    fn github_remotes(
        &self,
        root: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<LocalGitHubRemote>, CortexError> {
        let opened = self.open(root, correlation_id)?;
        let mut remotes: Vec<LocalGitHubRemote> = Vec::new();
        let outcome = opened
            .git
            .run_lines(
                &opened.top,
                &[],
                &["config", "--get-regexp", r"^remote\..*\.url$"],
                LOCATE_TIMEOUT,
                // The URL may carry credentials: it only goes to the parser, never kept.
                &mut |line| {
                    let Some((key, url)) = line.split_once(' ') else {
                        return;
                    };
                    let name = key
                        .strip_prefix("remote.")
                        .and_then(|rest| rest.strip_suffix(".url"));
                    if let (Some(name), Some(full_name)) = (name, parse_github_remote(url)) {
                        remotes.push(LocalGitHubRemote {
                            name: name.to_owned(),
                            full_name,
                        });
                    }
                },
                correlation_id,
            )
            .map_err(|failure| error(UNREADABLE, correlation_id).with_cause(failure))?;
        match outcome.exit_code {
            // 1: no remote configured.
            Some(0 | 1) => Ok(remotes),
            // Not the last line of the output: it may be a remote URL with credentials.
            _ => Err(unreadable("Git could not list the remotes", correlation_id)),
        }
    }
}

/// Reads `git status --porcelain=v2 --branch` line by line.
#[derive(Default)]
struct StatusParser {
    oid: Option<String>,
    branch: Option<String>,
    upstream: Option<String>,
    ahead: Option<u32>,
    behind: Option<u32>,
    files: Vec<ChangedFile>,
    /// More files than the limit, or the answer was cut.
    overflow: bool,
}

impl StatusParser {
    fn header_seen(&self) -> bool {
        self.oid.is_some() && self.branch.is_some()
    }

    fn line(&mut self, line: &str) {
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            self.oid = Some(oid.trim().to_owned());
        } else if let Some(branch) = line.strip_prefix("# branch.head ") {
            self.branch = Some(branch.trim().to_owned());
        } else if let Some(upstream) = line.strip_prefix("# branch.upstream ") {
            self.upstream = Some(upstream.trim().to_owned());
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            let number = |sign: char, part: Option<&str>| {
                part.and_then(|p| p.strip_prefix(sign))
                    .and_then(|n| n.parse().ok())
            };
            let mut parts = ab.split(' ');
            self.ahead = number('+', parts.next());
            self.behind = number('-', parts.next());
        } else if line.starts_with("1 ") {
            let parts: Vec<&str> = line.splitn(9, ' ').collect();
            if let (Some(xy), Some(path)) = (parts.get(1), parts.get(8)) {
                self.file(xy, path, None);
            }
        } else if line.starts_with("2 ") {
            let parts: Vec<&str> = line.splitn(10, ' ').collect();
            if let (Some(xy), Some(paths)) = (parts.get(1), parts.get(9)) {
                let (path, original) = paths.split_once('\t').unwrap_or((paths, ""));
                self.file(xy, path, (!original.is_empty()).then_some(original));
            }
        } else if line.starts_with("u ") {
            if let Some(path) = line.splitn(11, ' ').nth(10) {
                self.push(path, None, ChangeKind::Conflicted, false, true);
            }
        } else if let Some(path) = line.strip_prefix("? ") {
            self.push(path, None, ChangeKind::Untracked, false, true);
        }
    }

    /// A changed-entry line: `xy` is the index's side then the working tree's, `.` for unchanged.
    fn file(&mut self, xy: &str, path: &str, original: Option<&str>) {
        let mut codes = xy.chars();
        let (x, y) = (codes.next().unwrap_or('.'), codes.next().unwrap_or('.'));
        let kind = match (kind_of(x), kind_of(y)) {
            (Some(ChangeKind::Added), _) => ChangeKind::Added,
            (Some(kind @ (ChangeKind::Renamed | ChangeKind::Copied)), _) => kind,
            (_, Some(kind)) => kind,
            (Some(kind), None) => kind,
            (None, None) => ChangeKind::Modified,
        };
        self.push(path, original, kind, x != '.', y != '.');
    }

    fn push(
        &mut self,
        path: &str,
        original: Option<&str>,
        kind: ChangeKind,
        staged: bool,
        unstaged: bool,
    ) {
        if self.files.len() >= MAX_CHANGED_FILES {
            self.overflow = true;
            return;
        }
        self.files.push(ChangedFile {
            path: unquote(path),
            original_path: original.map(unquote),
            kind,
            staged,
            unstaged,
        });
    }

    fn finish(mut self) -> Option<RepositoryChanges> {
        let (oid, branch) = (self.oid.as_deref()?, self.branch.as_deref()?);
        let detached = branch == "(detached)";
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        Some(RepositoryChanges {
            branch: (!detached).then(|| branch.to_owned()),
            detached,
            upstream: self.upstream.clone(),
            ahead: self.ahead,
            behind: self.behind,
            head: (oid != "(initial)").then(|| oid.chars().take(12).collect()),
            files: self.files,
            truncated: self.overflow,
        })
    }
}

fn kind_of(code: char) -> Option<ChangeKind> {
    match code {
        'A' => Some(ChangeKind::Added),
        'M' => Some(ChangeKind::Modified),
        'D' => Some(ChangeKind::Deleted),
        'R' => Some(ChangeKind::Renamed),
        'C' => Some(ChangeKind::Copied),
        'T' => Some(ChangeKind::TypeChanged),
        _ => None,
    }
}

/// A path as Git prints it: plain, or C-quoted (`"a\tb"`, `"\303\251"`) when it holds a quote, a backslash or a
/// control character.
fn unquote(path: &str) -> String {
    let Some(inner) = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')) else {
        return path.to_owned();
    };
    let mut bytes = Vec::with_capacity(inner.len());
    let mut rest = inner.bytes();
    while let Some(byte) = rest.next() {
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        match rest.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'r') => bytes.push(b'\r'),
            Some(b'a') => bytes.push(7),
            Some(b'b') => bytes.push(8),
            Some(b'f') => bytes.push(12),
            Some(b'v') => bytes.push(11),
            Some(first @ b'0'..=b'3') => {
                let mut value = u32::from(first - b'0');
                let mut digits = rest.clone();
                for _ in 0..2 {
                    match digits.next() {
                        Some(d @ b'0'..=b'7') => {
                            value = value * 8 + u32::from(d - b'0');
                            rest.next();
                        }
                        _ => break,
                    }
                }
                bytes.push(u8::try_from(value).unwrap_or(b'?'));
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;
    use std::sync::Arc;

    use cortex_domain::local_repository::MAX_DIFF_LINES;
    use cortex_domain::redaction::REDACTED;
    use cortex_domain::setup::ExecutableLocator;
    use cortex_domain::testing::SequentialIds;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::SystemCommands;
    use crate::locator::SystemLocator;

    fn parsed(lines: &[&str]) -> RepositoryChanges {
        let mut parser = StatusParser::default();
        for line in lines {
            parser.line(line);
        }
        parser.finish().expect("a header")
    }

    #[test]
    fn status_lines_become_files_with_their_kind_and_side() {
        let changes = parsed(&[
            "# branch.oid 0123456789abcdef0123456789abcdef01234567",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aaa bbb src/lib.rs",
            "1 A. N... 000000 100644 100644 000 bbb new file.txt",
            "1 AM N... 000000 100644 100644 000 bbb both.txt",
            "1 .D N... 100644 100644 000000 aaa bbb gone.txt",
            "2 R. N... 100644 100644 100644 aaa bbb R100 new name.txt\told name.txt",
            "u UU N... 100644 100644 100644 100644 a b c clash.txt",
            "? loose.txt",
        ]);
        assert_eq!(changes.branch.as_deref(), Some("main"));
        assert_eq!(changes.upstream.as_deref(), Some("origin/main"));
        assert_eq!((changes.ahead, changes.behind), (Some(2), Some(1)));
        assert_eq!(changes.head.as_deref(), Some("0123456789ab"));
        let kind = |path: &str| changes.file(path).map(|f| (f.kind, f.staged, f.unstaged));
        assert_eq!(
            kind("src/lib.rs"),
            Some((ChangeKind::Modified, false, true))
        );
        assert_eq!(kind("new file.txt"), Some((ChangeKind::Added, true, false)));
        assert_eq!(kind("both.txt"), Some((ChangeKind::Added, true, true)));
        assert_eq!(kind("gone.txt"), Some((ChangeKind::Deleted, false, true)));
        assert_eq!(
            kind("new name.txt"),
            Some((ChangeKind::Renamed, true, false))
        );
        assert_eq!(
            changes
                .file("new name.txt")
                .and_then(|f| f.original_path.as_deref()),
            Some("old name.txt")
        );
        assert_eq!(
            kind("clash.txt"),
            Some((ChangeKind::Conflicted, false, true))
        );
        assert_eq!(
            kind("loose.txt"),
            Some((ChangeKind::Untracked, false, true))
        );
        assert!(!changes.truncated);
    }

    #[test]
    fn an_unborn_or_detached_head_is_told_apart() {
        let unborn = parsed(&["# branch.oid (initial)", "# branch.head main"]);
        assert_eq!(
            (unborn.head, unborn.branch.as_deref()),
            (None, Some("main"))
        );
        let detached = parsed(&["# branch.oid abcdef0123456789", "# branch.head (detached)"]);
        assert!(detached.detached && detached.branch.is_none());
    }

    #[test]
    fn more_files_than_the_limit_are_cut_and_say_so() {
        let mut parser = StatusParser::default();
        parser.line("# branch.oid abc");
        parser.line("# branch.head main");
        for number in 0..MAX_CHANGED_FILES + 5 {
            parser.line(&format!("? f{number}.txt"));
        }
        let changes = parser.finish().unwrap();
        assert_eq!(changes.files.len(), MAX_CHANGED_FILES);
        assert!(changes.truncated);
    }

    #[test]
    fn quoted_paths_are_decoded() {
        assert_eq!(unquote("plain/path.txt"), "plain/path.txt");
        assert_eq!(unquote(r#""a\tb""#), "a\tb");
        assert_eq!(unquote(r#""say \"hi\"""#), "say \"hi\"");
        assert_eq!(unquote(r#""caf\303\251.txt""#), "café.txt");
        assert_eq!(unquote(r#""back\\slash""#), "back\\slash");
    }

    // ------------------------------------------------------------ real git --

    fn scanner() -> FsProjectScanner {
        FsProjectScanner::new(
            Arc::new(SystemCommands::new(Arc::new(SystemLocator))),
            Arc::new(SystemLocator),
            &std::env::temp_dir(),
        )
    }

    fn git_available() -> bool {
        find_in_dirs(SystemLocator.search_path().iter(), GIT).is_some()
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new(GIT)
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(["-c", "core.safecrlf=false", "-c", "commit.gpgsign=false"])
            .args(["-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    }

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    /// A repository on `main` with `a.txt` (one line) and `b.txt` committed.
    fn repository() -> TempDir {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]);
        write(&dir.path().join("a.txt"), "one\ntwo\nthree\n");
        write(&dir.path().join("b.txt"), "bee\n");
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn a_clean_repository_has_no_changes() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let changes = scanner().changes(dir.path(), &cid()).unwrap();
        assert!(changes.is_clean() && !changes.truncated);
        assert_eq!(changes.branch.as_deref(), Some("main"));
        assert!(changes.head.is_some() && changes.upstream.is_none());
    }

    #[test]
    fn a_dirty_repository_lists_every_kind_of_change() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let root = dir.path();
        write(&root.join("a.txt"), "one\nTWO\nthree\n");
        fs::remove_file(root.join("b.txt")).unwrap();
        write(&root.join("sub dir/new.txt"), "fresh\n");
        write(&root.join("staged.txt"), "staged\n");
        git(root, &["add", "staged.txt"]);

        let changes = scanner().changes(root, &cid()).unwrap();
        let kind = |path: &str| changes.file(path).map(|f| (f.kind, f.staged, f.unstaged));
        assert_eq!(kind("a.txt"), Some((ChangeKind::Modified, false, true)));
        assert_eq!(kind("b.txt"), Some((ChangeKind::Deleted, false, true)));
        assert_eq!(
            kind("sub dir/new.txt"),
            Some((ChangeKind::Untracked, false, true))
        );
        assert_eq!(kind("staged.txt"), Some((ChangeKind::Added, true, false)));
        assert!(!changes.is_clean());
    }

    #[test]
    fn a_rename_names_both_paths_and_its_diff_is_a_rename() {
        if !git_available() {
            return;
        }
        let dir = repository();
        git(dir.path(), &["mv", "a.txt", "renamed.txt"]);
        let changes = scanner().changes(dir.path(), &cid()).unwrap();
        let file = changes.file("renamed.txt").expect("renamed file");
        assert_eq!(file.kind, ChangeKind::Renamed);
        assert_eq!(file.original_path.as_deref(), Some("a.txt"));
        let diff = scanner().diff(dir.path(), "renamed.txt", &cid()).unwrap();
        assert!(
            diff.lines
                .iter()
                .any(|l| l.starts_with("rename from a.txt")),
            "{:?}",
            diff.lines
        );
    }

    #[test]
    fn a_diff_keeps_the_prefix_of_every_line_and_a_deletion_shows_what_went() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(&dir.path().join("a.txt"), "one\nTWO\nthree\n");
        let diff = scanner().diff(dir.path(), "a.txt", &cid()).unwrap();
        for expected in [" one", "-two", "+TWO", " three"] {
            assert!(
                diff.lines.iter().any(|l| l == expected),
                "{expected:?} in {:?}",
                diff.lines
            );
        }
        assert!(!diff.truncated && !diff.binary && !diff.secrets_masked);

        fs::remove_file(dir.path().join("b.txt")).unwrap();
        let gone = scanner().diff(dir.path(), "b.txt", &cid()).unwrap();
        assert!(gone.lines.iter().any(|l| l == "-bee"), "{:?}", gone.lines);
    }

    #[test]
    fn an_untracked_file_and_a_file_in_a_repository_without_commits_are_all_added() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(&dir.path().join("loose.txt"), "hello\n");
        let diff = scanner().diff(dir.path(), "loose.txt", &cid()).unwrap();
        assert!(diff.lines.iter().any(|l| l == "+hello"), "{:?}", diff.lines);

        let fresh = TempDir::new().unwrap();
        git(fresh.path(), &["init", "-q"]);
        write(&fresh.path().join("x.txt"), "x\n");
        git(fresh.path(), &["add", "x.txt"]);
        let changes = scanner().changes(fresh.path(), &cid()).unwrap();
        assert!(changes.head.is_none());
        let diff = scanner().diff(fresh.path(), "x.txt", &cid()).unwrap();
        assert!(diff.lines.iter().any(|l| l == "+x"), "{:?}", diff.lines);
    }

    #[test]
    fn a_secret_in_a_diff_is_masked_and_the_key_block_is_one_line() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2");
        write(
            &dir.path().join("a.txt"),
            &format!(
                "one\nAPI_TOKEN={token}\n-----BEGIN PRIVATE KEY-----\nMIIEvQsecretbody\n-----END PRIVATE KEY-----\n"
            ),
        );
        let diff = scanner().diff(dir.path(), "a.txt", &cid()).unwrap();
        let text = diff.lines.join("\n");
        assert!(diff.secrets_masked);
        assert!(
            !text.contains(&token) && !text.contains("secretbody"),
            "{text}"
        );
        assert!(text.contains(REDACTED));
    }

    #[test]
    fn a_big_diff_is_cut_and_says_so() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(
            &dir.path().join("big.txt"),
            &"line of text\n".repeat(MAX_DIFF_LINES + 500),
        );
        let diff = scanner().diff(dir.path(), "big.txt", &cid()).unwrap();
        assert!(diff.truncated);
        assert!(diff.lines.len() <= MAX_DIFF_LINES);
    }

    #[test]
    fn a_path_that_is_not_changed_gets_no_diff() {
        if !git_available() {
            return;
        }
        let dir = repository();
        for path in ["a.txt", "../outside.txt", "--output=x", "missing.txt"] {
            let failure = scanner().diff(dir.path(), path, &cid()).unwrap_err();
            assert_eq!(failure.code(), PATH_NOT_CHANGED, "{path}");
        }
    }

    #[test]
    fn history_is_bounded_cleaned_and_empty_before_the_first_commit() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2");
        write(&dir.path().join("a.txt"), "changed\n");
        git(
            dir.path(),
            &["commit", "-q", "-a", "-m", &format!("use {token} here")],
        );
        write(&dir.path().join("a.txt"), "again\n");
        git(dir.path(), &["commit", "-q", "-a", "-m", "third"]);

        let all = scanner()
            .history(dir.path(), MAX_HISTORY + 100, &cid())
            .unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].subject, "third");
        assert_eq!(all[0].author, "Test");
        let two = scanner().history(dir.path(), 2, &cid()).unwrap();
        assert_eq!(two.len(), 2);
        assert!(!format!("{all:?}").contains(&token));
        assert!(all[1].subject.contains(REDACTED));

        let fresh = TempDir::new().unwrap();
        git(fresh.path(), &["init", "-q"]);
        assert!(
            scanner()
                .history(fresh.path(), 10, &cid())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn github_remotes_are_found_without_their_credentials() {
        if !git_available() {
            return;
        }
        let dir = repository();
        assert!(
            scanner()
                .github_remotes(dir.path(), &cid())
                .unwrap()
                .is_empty()
        );
        git(
            dir.path(),
            &[
                "remote",
                "add",
                "origin",
                "https://user:ghp_secretsecretsecret@github.com/acme/widgets.git",
            ],
        );
        git(
            dir.path(),
            &[
                "remote",
                "add",
                "mirror",
                "https://gitlab.com/acme/widgets.git",
            ],
        );
        let remotes = scanner().github_remotes(dir.path(), &cid()).unwrap();
        assert_eq!(
            remotes,
            vec![LocalGitHubRemote {
                name: "origin".to_owned(),
                full_name: "acme/widgets".to_owned()
            }]
        );
        assert!(!format!("{remotes:?}").contains("secretsecret"));
    }

    #[test]
    fn a_folder_without_a_repository_says_so() {
        if !git_available() {
            return;
        }
        let dir = TempDir::new().unwrap();
        let failure = scanner().changes(dir.path(), &cid()).unwrap_err();
        assert_eq!(failure.code(), NOT_A_REPOSITORY);
    }

    #[test]
    fn a_subfolder_lists_paths_from_the_top_of_the_repository() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(&dir.path().join("pkg/inner.txt"), "x\n");
        let changes = scanner().changes(&dir.path().join("pkg"), &cid()).unwrap();
        assert!(
            changes.file("pkg/inner.txt").is_some(),
            "{:?}",
            changes.files
        );
    }

    #[test]
    fn a_configured_clean_filter_does_not_run() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let root = dir.path();
        write(&root.join(".gitattributes"), "*.txt filter=spy\n");
        git(root, &["add", ".gitattributes"]);
        git(root, &["commit", "-q", "-m", "attributes"]);
        git(
            root,
            &["config", "filter.spy.clean", "echo ran > ran.marker && cat"],
        );
        // Same size as the committed text: Git has to read the content to know it differs, which is when a clean
        // filter would run (a different size is told from the index alone).
        write(&root.join("a.txt"), "one\nTWO\nthree\n");

        let changes = scanner().changes(root, &cid()).unwrap();
        assert!(changes.file("a.txt").is_some());
        scanner().diff(root, "a.txt", &cid()).unwrap();
        assert!(!root.join("ran.marker").exists());
        // Control: plain Git does run the filter here, so the check above is not vacuous.
        git(root, &["status", "--porcelain"]);
        assert!(root.join("ran.marker").exists());
    }

    #[test]
    fn reading_a_repository_never_writes_its_index() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let root = dir.path();
        let index = root.join(".git").join("index");
        // `a.txt` is rewritten with the same bytes (stat-dirty, which makes Git want to refresh the index) and
        // `b.txt` really changes.
        write(&root.join("a.txt"), "one\ntwo\nthree\n");
        write(&root.join("b.txt"), "bee!\n");
        let (bytes, modified) = (
            fs::read(&index).unwrap(),
            fs::metadata(&index).unwrap().modified().unwrap(),
        );

        scanner().changes(root, &cid()).unwrap();
        scanner().diff(root, "b.txt", &cid()).unwrap();
        scanner().history(root, 10, &cid()).unwrap();

        assert_eq!(fs::read(&index).unwrap(), bytes);
        assert_eq!(fs::metadata(&index).unwrap().modified().unwrap(), modified);
        assert!(!root.join(".git").join("index.lock").exists());
    }

    #[test]
    fn a_line_the_runner_clips_makes_the_diff_truncated() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(
            &dir.path().join("wide.txt"),
            &format!("{}\n", "w".repeat(1_000)),
        );
        let diff = scanner().diff(dir.path(), "wide.txt", &cid()).unwrap();
        assert!(diff.truncated);
    }

    #[test]
    fn a_failure_reason_has_its_token_shapes_masked() {
        let token = format!("ghp_{}", "a1B2c3D4e5F6g7H8i9J0k1L2");
        let failure = unreadable(&format!("fatal: https://{token}@github.com/x"), &cid());
        let shown = format!("{failure:?} {:?}", std::error::Error::source(&failure));
        assert!(!shown.contains(&token), "{shown}");
    }
}
