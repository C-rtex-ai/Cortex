//! Git worktrees of the isolated Tasks (sprint session 11, ADR 0027): the
//! only module that runs Git. (`project_scan` reads a project's repository,
//! read-only, through the same runner, `Git`, with the same options.) A Task
//! that requires isolation gets one
//! worktree of its project's repository, `<data dir>/worktrees/<task_id>`,
//! on the branch `cortex/<task_id>`, created from the repository's `HEAD`
//! and locked with the reason `cortex task <task_id> from <commit>`: the lock
//! keeps `git worktree prune` away from it and says whose it is.
//!
//! Nothing here touches a worktree whose identity is not proven: a real
//! folder (not a link) named by the Task right under the worktrees folder,
//! registered by the project's repository at that path, on that Task's
//! branch, locked with that Task's reason, whose own Git folder is the
//! project's. A folder that fails any of these is `workspace.unowned` and is
//! left as it is, whatever asked.
//!
//! Every Git command runs through the `CommandPort` (launched directly, in a
//! Job Object, with a timeout), with the repository's hooks off (Cortex runs
//! none of its scripts), long paths on, never a prompt, and in the C locale,
//! so what is parsed never depends on a translation. Operations run one at a
//! time, so two worktrees are never added or removed at once.
//!
//! Integration never commits to the user's branch: the Task's changes are
//! committed on its own branch, checked against the project's `HEAD` with
//! `git merge-tree`, then squashed onto the project folder (`git merge
//! --squash`), staged for the user to review and commit. It is refused with
//! nothing changed when the user's index holds staged changes, when the
//! changes conflict, or when they would overwrite a local change.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, TaskId};
use cortex_domain::setup::{
    CommandOutcome, CommandPort, CommandSpec, ExecutableLocator, find_in_dirs,
};
use cortex_domain::workspace::{Integrated, Workspace, WorkspacePort, branch_of};

/// A query: a revision, a status, the list of worktrees.
const QUICK: Duration = Duration::from_secs(30);
/// A checkout, staging every change, a merge: the repository's size decides.
const SLOW: Duration = Duration::from_secs(600);
/// What `core.hooksPath` names: a folder never created, so no hook runs.
pub(crate) const NO_HOOKS: &str = ".no-hooks";
/// How many conflicting paths a refusal names.
const MAX_NAMED_CONFLICTS: usize = 5;
#[cfg(windows)]
pub(crate) const GIT: &str = "git.exe";
#[cfg(not(windows))]
pub(crate) const GIT: &str = "git";

pub struct GitWorkspaces {
    /// `<data dir>/worktrees`, absolute.
    dir: PathBuf,
    commands: Arc<dyn CommandPort>,
    locator: Arc<dyn ExecutableLocator>,
    serial: Mutex<()>,
}

impl GitWorkspaces {
    /// Worktrees under `dir`, with the `git` that `locator` finds, run by
    /// `commands`.
    pub fn new(
        dir: PathBuf,
        commands: Arc<dyn CommandPort>,
        locator: Arc<dyn ExecutableLocator>,
    ) -> Self {
        Self {
            dir,
            commands,
            locator,
            serial: Mutex::new(()),
        }
    }

    fn git(&self, correlation_id: &CorrelationId) -> Result<Git<'_>, CortexError> {
        let executable = find_in_dirs(self.locator.search_path().iter(), GIT).ok_or_else(|| {
            refused(
                "workspace.git_missing",
                "Git was not found, so a task cannot get a worktree of its own".to_owned(),
                "Install Git for Windows (git-scm.com), then restart Cortex.",
                correlation_id,
            )
        })?;
        Ok(Git {
            executable,
            commands: self.commands.as_ref(),
            hooks: format!("core.hooksPath={}", self.dir.join(NO_HOOKS).display()),
        })
    }

    /// Where the worktree of `task_id` is. An id that could name anything
    /// but one folder right under the worktrees folder is refused before Git
    /// runs.
    fn place(
        &self,
        task_id: &TaskId,
        correlation_id: &CorrelationId,
    ) -> Result<PathBuf, CortexError> {
        let id = task_id.as_str();
        let safe = !id.is_empty()
            && id.len() <= 64
            && !id.starts_with('-')
            && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !safe {
            return Err(CortexError::new(
                "workspace.invalid_task",
                ErrorCategory::Internal,
                format!("Task id \"{id}\" cannot name a worktree"),
                correlation_id,
            ));
        }
        Ok(self.dir.join(id))
    }

    /// The base commit of the worktree at `place`, once proven to be the one
    /// of `task_id` (see the module's documentation); `workspace.unowned`
    /// with the first check it fails.
    fn prove(
        &self,
        git: &Git<'_>,
        root: &Path,
        common: &Path,
        task_id: &TaskId,
        place: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        let not_it = |why: &str| unowned(place, task_id, why, correlation_id);
        let link = fs::symlink_metadata(place)
            .map(|meta| meta.file_type().is_symlink() || !meta.is_dir())
            .unwrap_or(true);
        if link {
            return Err(not_it("it is a link, a file, or not there"));
        }
        let inside = match (fs::canonicalize(place), fs::canonicalize(&self.dir)) {
            (Ok(real), Ok(dir)) => {
                real.parent() == Some(dir.as_path())
                    && real.file_name() == Some(OsStr::new(task_id.as_str()))
            }
            _ => false,
        };
        if !inside {
            return Err(not_it("it resolves outside the worktrees folder"));
        }
        let listed = worktrees(git, root, correlation_id)?;
        let Some(entry) = listed.iter().find(|entry| same_path(&entry.path, place)) else {
            return Err(not_it(
                "the project's repository does not list it as a worktree",
            ));
        };
        let branch = branch_of(task_id);
        if entry.branch.as_deref() != Some(branch.as_str()) {
            return Err(not_it(&format!("it is not on the branch {branch}")));
        }
        let base = entry
            .locked
            .as_deref()
            .and_then(|reason| base_in(reason, task_id))
            .ok_or_else(|| not_it("it is not locked as this task's worktree"))?;
        let own = git.ok(
            place,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            QUICK,
            correlation_id,
        )?;
        if !same_path(Path::new(first_line(&own.stdout)), common) {
            return Err(not_it("its Git folder is not the project's repository"));
        }
        Ok(base)
    }
}

impl WorkspacePort for GitWorkspaces {
    fn prepare(
        &self,
        root: &Path,
        task_id: &TaskId,
        earlier: Option<&Workspace>,
        correlation_id: &CorrelationId,
    ) -> Result<Workspace, CortexError> {
        let place = self.place(task_id, correlation_id)?;
        if let Some(earlier) = earlier
            && !same_path(&earlier.path, &place)
        {
            return Err(unowned(
                &earlier.path,
                task_id,
                "an earlier attempt recorded it where Cortex does not keep this task's worktree",
                correlation_id,
            ));
        }
        let git = self.git(correlation_id)?;
        let _serial = self.serial.lock().unwrap_or_else(PoisonError::into_inner);
        let common = repository(&git, root, correlation_id)?;
        let branch = branch_of(task_id);
        if fs::symlink_metadata(&place).is_ok() {
            let base = self.prove(&git, root, &common, task_id, &place, correlation_id)?;
            return Ok(Workspace {
                path: canonical(&place),
                branch,
                base,
            });
        }
        if worktrees(&git, root, correlation_id)?
            .iter()
            .any(|entry| same_path(&entry.path, &place))
        {
            return Err(refused(
                "workspace.lost",
                format!(
                    "The repository still lists the worktree of task {task_id} at {}, but its folder is gone, with what its earlier attempts left in it",
                    place.display()
                ),
                &format!(
                    "Run `git worktree prune` in the project folder to start again from its HEAD (the branch {branch} keeps what was committed), then retry the task."
                ),
                correlation_id,
            ));
        }
        let head = git.run(
            root,
            &["rev-parse", "--verify", "HEAD"],
            QUICK,
            correlation_id,
        )?;
        if !head.succeeded() {
            return Err(refused(
                "workspace.no_commit",
                format!("The repository of {} has no commit yet", root.display()),
                "Commit once in the project folder, then retry the task.",
                correlation_id,
            ));
        }
        let reference = format!("refs/heads/{branch}");
        let kept = git
            .run(
                root,
                &["rev-parse", "--verify", "--quiet", &reference],
                QUICK,
                correlation_id,
            )?
            .succeeded();
        // A branch that outlived an earlier worktree goes on from its commits.
        let base = if kept {
            first_line(
                &git.ok(
                    root,
                    &["merge-base", "HEAD", &reference],
                    QUICK,
                    correlation_id,
                )?
                .stdout,
            )
            .to_owned()
        } else {
            first_line(&head.stdout).to_owned()
        };
        fs::create_dir_all(&self.dir).map_err(|error| {
            failed(
                format!(
                    "The worktrees folder {} cannot be created",
                    self.dir.display()
                ),
                correlation_id,
            )
            .with_cause(error)
        })?;
        let reason = lock_reason(task_id, &base);
        let target = text(&place, correlation_id)?;
        let mut args = vec!["worktree", "add", "--lock", "--reason", &reason];
        if kept {
            args.extend([target, branch.as_str()]);
        } else {
            args.extend(["-b", branch.as_str(), target, "HEAD"]);
        }
        // An add that fails or is cut leaves at most a folder nobody proved:
        // it stays for a person to look at.
        git.ok(root, &args, SLOW, correlation_id)?;
        let proven = self.prove(&git, root, &common, task_id, &place, correlation_id)?;
        Ok(Workspace {
            path: canonical(&place),
            branch,
            base: proven,
        })
    }

    fn integrate(
        &self,
        root: &Path,
        task_id: &TaskId,
        workspace: &Workspace,
        message: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Integrated, CortexError> {
        let place = self.recorded(task_id, workspace, correlation_id)?;
        let git = self.git(correlation_id)?;
        let _serial = self.serial.lock().unwrap_or_else(PoisonError::into_inner);
        let common = repository(&git, root, correlation_id)?;
        self.prove(&git, root, &common, task_id, &place, correlation_id)?;
        // The user's staged changes are never mixed with the task's.
        if staged(&git, root, correlation_id)? {
            return Err(refused(
                "workspace.index_not_clean",
                format!("The project folder {} has staged changes", root.display()),
                "Commit or unstage them, then integrate the task again.",
                correlation_id,
            ));
        }
        git.ok(&place, &["add", "--all"], SLOW, correlation_id)?;
        if staged(&git, &place, correlation_id)? {
            git.ok(
                &place,
                &[
                    "-c",
                    "user.name=Cortex",
                    "-c",
                    "user.email=cortex@localhost",
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "--no-verify",
                    "--quiet",
                    "-m",
                    message,
                ],
                SLOW,
                correlation_id,
            )?;
        }
        let commit = first_line(
            &git.ok(&place, &["rev-parse", "HEAD"], QUICK, correlation_id)?
                .stdout,
        )
        .to_owned();
        let check = git.run(
            root,
            &["merge-tree", "--write-tree", "--name-only", "HEAD", &commit],
            SLOW,
            correlation_id,
        )?;
        match check.exit_code {
            Some(0) => {}
            Some(1) => {
                let paths: Vec<&str> = check
                    .stdout
                    .lines()
                    .skip(1)
                    .take_while(|line| !line.trim().is_empty())
                    .take(MAX_NAMED_CONFLICTS)
                    .collect();
                return Err(refused(
                    "workspace.conflict",
                    format!(
                        "The changes of task {task_id} conflict with the project's HEAD in {}",
                        paths.join(", ")
                    ),
                    &format!(
                        "Nothing changed. Merge the branch {} yourself and resolve the conflicts.",
                        workspace.branch
                    ),
                    correlation_id,
                ));
            }
            _ => return Err(git_failed("merge-tree", &check, correlation_id)),
        }
        let merged = git.run(root, &["merge", "--squash", &commit], SLOW, correlation_id)?;
        if !merged.succeeded() {
            if merged.stderr.contains("would be overwritten") {
                return Err(refused(
                    "workspace.local_changes",
                    format!(
                        "The changes of task {task_id} would overwrite local changes in the project folder: {}",
                        merged.last_line().unwrap_or("git refused")
                    ),
                    "Nothing changed. Commit or stash your changes to those files, then integrate the task again.",
                    correlation_id,
                ));
            }
            return Err(git_failed("merge --squash", &merged, correlation_id));
        }
        let files = git
            .ok(
                root,
                &["diff", "--cached", "--shortstat"],
                QUICK,
                correlation_id,
            )
            .map(|stat| changed_files(&stat.stdout))
            .unwrap_or(0);
        Ok(Integrated { commit, files })
    }

    fn remove(
        &self,
        root: &Path,
        task_id: &TaskId,
        workspace: &Workspace,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let place = self.recorded(task_id, workspace, correlation_id)?;
        let git = self.git(correlation_id)?;
        let _serial = self.serial.lock().unwrap_or_else(PoisonError::into_inner);
        let common = repository(&git, root, correlation_id)?;
        let base = self.prove(&git, root, &common, task_id, &place, correlation_id)?;
        let status = git.ok(
            &place,
            &["status", "--porcelain", "--untracked-files=all"],
            QUICK,
            correlation_id,
        )?;
        if !status.stdout.trim().is_empty() {
            return Err(refused(
                "workspace.dirty",
                format!(
                    "The worktree {} has changes that were not integrated",
                    place.display()
                ),
                "Integrate the task first: Cortex never removes uncommitted work.",
                correlation_id,
            ));
        }
        let target = text(&place, correlation_id)?;
        git.ok(root, &["worktree", "unlock", target], QUICK, correlation_id)?;
        let removed = git.run(root, &["worktree", "remove", target], SLOW, correlation_id)?;
        if !removed.succeeded() {
            // Locked again, so no prune drops it while it is still there.
            let _ = git.run(
                root,
                &[
                    "worktree",
                    "lock",
                    "--reason",
                    &lock_reason(task_id, &base),
                    target,
                ],
                QUICK,
                correlation_id,
            );
            return Err(git_failed("worktree remove", &removed, correlation_id));
        }
        Ok(())
    }
}

impl GitWorkspaces {
    /// The place of `task_id`'s worktree, when `workspace`, what its owner
    /// recorded, names it.
    fn recorded(
        &self,
        task_id: &TaskId,
        workspace: &Workspace,
        correlation_id: &CorrelationId,
    ) -> Result<PathBuf, CortexError> {
        let place = self.place(task_id, correlation_id)?;
        if !same_path(&workspace.path, &place) || workspace.branch != branch_of(task_id) {
            return Err(unowned(
                &workspace.path,
                task_id,
                "it is not where, or not on the branch where, Cortex keeps this task's worktree",
                correlation_id,
            ));
        }
        Ok(place)
    }
}

/// Git, with the options every Cortex call of it gets.
pub(crate) struct Git<'a> {
    executable: PathBuf,
    commands: &'a dyn CommandPort,
    /// `core.hooksPath=<a folder that does not exist>`.
    hooks: String,
}

impl<'a> Git<'a> {
    /// Git at `executable`, run by `commands`, with the hooks of every
    /// repository off: `no_hooks` is a folder that is never created.
    pub(crate) fn new(executable: PathBuf, commands: &'a dyn CommandPort, no_hooks: &Path) -> Self {
        Self {
            executable,
            commands,
            hooks: format!("core.hooksPath={}", no_hooks.display()),
        }
    }
}

impl Git<'_> {
    /// `git -C <dir> <args>`; a launch failure or a timeout is an error, any
    /// exit code is an outcome.
    pub(crate) fn run(
        &self,
        dir: &Path,
        args: &[&str],
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError> {
        self.run_lines(dir, &[], args, timeout, &mut |_| {}, correlation_id)
    }

    /// [`run`](Self::run), with each non-empty output line, of either stream,
    /// handed to `on_line` as it arrives (a caller that counts lines sees all
    /// of them, not only the bounded end `CommandOutcome` keeps), and `config`
    /// (`key=value` entries) added to the options of every call, after them,
    /// so they win.
    pub(crate) fn run_lines(
        &self,
        dir: &Path,
        config: &[String],
        args: &[&str],
        timeout: Duration,
        on_line: &mut dyn FnMut(&str),
        correlation_id: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError> {
        let mut all: Vec<String> = vec!["-C".to_owned(), text(dir, correlation_id)?.to_owned()];
        for option in [
            "core.longpaths=true",
            self.hooks.as_str(),
            "core.safecrlf=false",
            "core.fsmonitor=false",
            "gc.auto=0",
            "maintenance.auto=false",
        ] {
            all.extend(["-c".to_owned(), option.to_owned()]);
        }
        for option in config {
            all.extend(["-c".to_owned(), option.clone()]);
        }
        all.extend(args.iter().map(|arg| (*arg).to_owned()));
        let spec = CommandSpec {
            executable: self.executable.clone(),
            args: all,
            environment: [
                ("GIT_TERMINAL_PROMPT", "0"),
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("LC_ALL", "C"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned()))
            .to_vec(),
            timeout,
            stdin: Vec::new(),
        };
        let outcome = self
            .commands
            .run(&spec, on_line, &AtomicBool::new(false), correlation_id)
            .map_err(|error| {
                failed("Git could not be launched".to_owned(), correlation_id).with_cause(error)
            })?;
        if outcome.timed_out {
            return Err(failed(
                format!(
                    "`git {}` did not finish within {} s",
                    args.first().copied().unwrap_or_default(),
                    timeout.as_secs()
                ),
                correlation_id,
            ));
        }
        Ok(outcome)
    }

    /// `run`, with any exit code but 0 an error.
    fn ok(
        &self,
        dir: &Path,
        args: &[&str],
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError> {
        let outcome = self.run(dir, args, timeout, correlation_id)?;
        if outcome.succeeded() {
            Ok(outcome)
        } else {
            Err(git_failed(
                args.iter()
                    .find(|arg| !arg.starts_with('-') && !arg.contains('='))
                    .copied()
                    .unwrap_or("git"),
                &outcome,
                correlation_id,
            ))
        }
    }
}

/// One entry of `git worktree list --porcelain`.
struct Listed {
    path: PathBuf,
    branch: Option<String>,
    /// The lock's reason; empty for a lock without one.
    locked: Option<String>,
}

fn worktrees(
    git: &Git<'_>,
    root: &Path,
    correlation_id: &CorrelationId,
) -> Result<Vec<Listed>, CortexError> {
    let listed = git.ok(
        root,
        &["worktree", "list", "--porcelain"],
        QUICK,
        correlation_id,
    )?;
    let mut all = Vec::new();
    let mut current: Option<Listed> = None;
    for line in listed.stdout.lines() {
        if let Some(path) = line.strip_prefix("worktree ") {
            all.extend(current.take());
            current = Some(Listed {
                path: PathBuf::from(path),
                branch: None,
                locked: None,
            });
        } else if let Some(entry) = current.as_mut() {
            if let Some(branch) = line.strip_prefix("branch refs/heads/") {
                entry.branch = Some(branch.to_owned());
            } else if line == "locked" {
                entry.locked = Some(String::new());
            } else if let Some(reason) = line.strip_prefix("locked ") {
                entry.locked = Some(reason.to_owned());
            }
        }
    }
    all.extend(current);
    Ok(all)
}

/// The common Git folder of the repository whose top is `root`.
fn repository(
    git: &Git<'_>,
    root: &Path,
    correlation_id: &CorrelationId,
) -> Result<PathBuf, CortexError> {
    let top = git.run(
        root,
        &["rev-parse", "--show-toplevel"],
        QUICK,
        correlation_id,
    )?;
    if !top.succeeded() {
        return Err(refused(
            "workspace.not_a_repository",
            format!(
                "The project folder {} is not a Git repository ({})",
                root.display(),
                top.last_line().unwrap_or("git found none")
            ),
            "Make the project folder a Git repository with a commit, or remove `workspace_isolation` from the task's requirements.",
            correlation_id,
        ));
    }
    let top = first_line(&top.stdout);
    if !same_path(Path::new(top), root) {
        return Err(refused(
            "workspace.not_repository_root",
            format!(
                "The project folder {} is inside the Git repository {top}, not its top",
                root.display()
            ),
            "Use the top of the repository as the project folder, or remove `workspace_isolation` from the task's requirements.",
            correlation_id,
        ));
    }
    let common = git.ok(
        root,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        QUICK,
        correlation_id,
    )?;
    Ok(PathBuf::from(first_line(&common.stdout)))
}

/// Whether the index at `dir` differs from its `HEAD`.
fn staged(git: &Git<'_>, dir: &Path, correlation_id: &CorrelationId) -> Result<bool, CortexError> {
    let diff = git.run(dir, &["diff", "--cached", "--quiet"], QUICK, correlation_id)?;
    match diff.exit_code {
        Some(0) => Ok(false),
        Some(1) => Ok(true),
        _ => Err(git_failed("diff", &diff, correlation_id)),
    }
}

fn lock_reason(task_id: &TaskId, base: &str) -> String {
    format!("cortex task {task_id} from {base}")
}

/// The base commit a lock reason of `task_id` names; `None` for any other
/// reason.
fn base_in(reason: &str, task_id: &TaskId) -> Option<String> {
    let base = reason.strip_prefix(&format!("cortex task {task_id} from "))?;
    let commit = matches!(base.len(), 40 | 64) && base.chars().all(|c| c.is_ascii_hexdigit());
    commit.then(|| base.to_owned())
}

/// How many files `git diff --shortstat` (C locale) says changed.
fn changed_files(shortstat: &str) -> u32 {
    shortstat
        .split_whitespace()
        .next()
        .and_then(|count| count.parse().ok())
        .unwrap_or(0)
}

fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim()
}

/// Whether `a` and `b` name the same folder: resolved when both exist, else
/// compared as text, without case on Windows, `\` and `/` alike.
fn same_path(a: &Path, b: &Path) -> bool {
    if let (Some(a), Some(b)) = (resolve(a), resolve(b)) {
        return a == b;
    }
    let text = |path: &Path| {
        let text = path.to_string_lossy().replace('\\', "/");
        let text = text
            .strip_prefix("//?/")
            .unwrap_or(&text)
            .trim_end_matches('/');
        if cfg!(windows) {
            text.to_lowercase()
        } else {
            text.to_owned()
        }
    };
    text(a) == text(b)
}

/// `path` resolved, without the `\\?\` prefix Windows adds, which Git does
/// not read; `path` itself when it cannot be resolved.
/// The real spelling of `path` even when its last folders are gone: the
/// nearest existing ancestor is canonicalized and the rest is joined back on.
/// Windows short names (`RUNNER~1`) would otherwise compare unequal.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    let mut current = path;
    loop {
        if let Ok(real) = fs::canonicalize(current) {
            return Some(rest.iter().rev().fold(real, |acc, part| acc.join(part)));
        }
        rest.push(current.file_name()?);
        current = current.parent()?;
    }
}

fn canonical(path: &Path) -> PathBuf {
    let Ok(real) = fs::canonicalize(path) else {
        return path.to_path_buf();
    };
    let text = real.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC") => PathBuf::from(rest),
        _ => real,
    }
}

fn text<'a>(path: &'a Path, correlation_id: &CorrelationId) -> Result<&'a str, CortexError> {
    path.to_str().ok_or_else(|| {
        CortexError::new(
            "workspace.invalid_path",
            ErrorCategory::Internal,
            format!("{} is not a path Git can be given", path.display()),
            correlation_id,
        )
    })
}

/// A refusal a person must act on.
fn refused(
    code: &'static str,
    message: String,
    remediation: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, ErrorCategory::User, message, correlation_id)
        .with_remediation(remediation)
}

fn unowned(
    place: &Path,
    task_id: &TaskId,
    why: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    refused(
        "workspace.unowned",
        format!(
            "{} is not proven to be the worktree of task {task_id}: {why}",
            place.display()
        ),
        "Cortex never touches a folder it cannot prove is a task's worktree: move it away or remove it yourself, then retry the task.",
        correlation_id,
    )
}

/// Git failed for a reason that may pass.
fn failed(message: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "workspace.git_failed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation("Check the project's repository, then try again.")
}

fn git_failed(what: &str, outcome: &CommandOutcome, correlation_id: &CorrelationId) -> CortexError {
    failed(
        format!(
            "`git {what}` failed with exit code {}: {}",
            outcome
                .exit_code
                .map_or_else(|| "none".to_owned(), |code| code.to_string()),
            outcome.last_line().unwrap_or("no message")
        ),
        correlation_id,
    )
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use cortex_domain::ids::CorrelationId;
    use cortex_domain::testing::SequentialIds;
    use tempfile::TempDir;

    use super::*;
    use crate::commands::SystemCommands;
    use crate::locator::SystemLocator;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn task(id: &str) -> TaskId {
        TaskId::from_string(id)
    }

    /// A project repository with one commit, the worktrees folder beside it,
    /// and the adapter; `None` when this system has no Git to test with.
    struct Repo {
        _base: TempDir,
        root: PathBuf,
        dir: PathBuf,
        workspaces: GitWorkspaces,
    }

    fn repo() -> Option<Repo> {
        find_in_dirs(SystemLocator.search_path().iter(), GIT)?;
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("f.txt"), "a\nb\nc\n").unwrap();
        fs::write(root.join(".gitignore"), "build/\n").unwrap();
        git(&root, &["init", "-q"]);
        git(&root, &["add", "."]);
        git(&root, &["commit", "-qm", "base"]);
        let dir = base.path().join("data").join("worktrees");
        let workspaces = GitWorkspaces::new(
            dir.clone(),
            Arc::new(SystemCommands::new(Arc::new(SystemLocator))),
            Arc::new(SystemLocator),
        );
        Some(Repo {
            _base: base,
            root,
            dir,
            workspaces,
        })
    }

    /// The test's own Git, with an identity for its commits and the line
    /// ending settings of this machine, like the adapter's.
    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new(GIT)
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(["-c", "core.safecrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn head(dir: &Path) -> String {
        git(dir, &["rev-parse", "HEAD"]).trim().to_owned()
    }

    fn code(result: Result<impl std::fmt::Debug, CortexError>) -> String {
        result.unwrap_err().code().to_owned()
    }

    #[test]
    fn each_task_gets_its_own_worktree_and_nothing_it_writes_reaches_another_folder() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let workspaces = &repo.workspaces;

        let first = workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        let second = workspaces
            .prepare(&repo.root, &task("t2"), None, &cid())
            .unwrap();
        fs::write(first.path.join("new.txt"), "from t1").unwrap();
        fs::write(first.path.join("f.txt"), "changed by t1").unwrap();

        assert!(same_path(&first.path, &repo.dir.join("t1")));
        assert_eq!(first.branch, "cortex/t1");
        assert_eq!(first.base, head(&repo.root));
        assert!(
            !repo.root.join("new.txt").exists(),
            "the project folder never sees it"
        );
        assert_eq!(
            fs::read_to_string(repo.root.join("f.txt")).unwrap(),
            "a\nb\nc\n"
        );
        assert!(
            !second.path.join("new.txt").exists(),
            "nor does another task's worktree"
        );
        let again = workspaces
            .prepare(&repo.root, &task("t1"), Some(&first), &cid())
            .unwrap();
        assert_eq!(again, first, "a retry runs in the same worktree");
        assert_eq!(
            fs::read_to_string(again.path.join("new.txt")).unwrap(),
            "from t1",
            "with what the earlier attempt left there"
        );
    }

    #[test]
    fn a_task_id_that_could_name_another_folder_is_refused_before_git_runs() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        for id in [
            "",
            "..",
            "../escape",
            "a/b",
            r"a\b",
            "C:x",
            ".hidden",
            "-flag",
            "a b",
        ] {
            assert_eq!(
                code(repo.workspaces.prepare(&repo.root, &task(id), None, &cid())),
                "workspace.invalid_task",
                "{id:?}"
            );
        }
        assert!(!repo.dir.exists(), "nothing was created");
    }

    #[test]
    fn a_folder_cortex_cannot_prove_is_the_tasks_worktree_is_left_as_it_is() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let workspaces = &repo.workspaces;
        // A plain folder where the worktree would be, like an add cut short.
        let plain = repo.dir.join("t1");
        fs::create_dir_all(&plain).unwrap();
        fs::write(plain.join("notes.txt"), "mine").unwrap();
        // A worktree of the repository, on another branch.
        let other_branch = repo.dir.join("t2");
        git(
            &repo.root,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "someone/else",
                other_branch.to_str().unwrap(),
            ],
        );
        // One on the task's branch, locked as another task's.
        let other_owner = repo.dir.join("t3");
        let reason = lock_reason(&task("t9"), &head(&repo.root));
        git(
            &repo.root,
            &[
                "worktree",
                "add",
                "-q",
                "--lock",
                "--reason",
                &reason,
                "-b",
                "cortex/t3",
                other_owner.to_str().unwrap(),
            ],
        );

        for (id, folder) in [("t1", &plain), ("t2", &other_branch), ("t3", &other_owner)] {
            assert_eq!(
                code(workspaces.prepare(&repo.root, &task(id), None, &cid())),
                "workspace.unowned",
                "{id}"
            );
            let recorded = Workspace {
                path: folder.clone(),
                branch: format!("cortex/{id}"),
                base: head(&repo.root),
            };
            assert_eq!(
                code(workspaces.remove(&repo.root, &task(id), &recorded, &cid())),
                "workspace.unowned",
                "{id}"
            );
            assert!(folder.exists(), "{id} is still there");
        }
        assert_eq!(fs::read_to_string(plain.join("notes.txt")).unwrap(), "mine");
    }

    #[test]
    fn a_link_in_place_of_the_worktree_is_never_followed() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let real = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        let link = repo.dir.join("t2");
        if !link_dir(&link, &real.path) {
            eprintln!("this system lets the test make no link: nothing to check");
            return;
        }

        assert_eq!(
            code(
                repo.workspaces
                    .prepare(&repo.root, &task("t2"), None, &cid())
            ),
            "workspace.unowned"
        );
        let through_link = Workspace {
            path: link.clone(),
            branch: "cortex/t2".to_owned(),
            base: real.base.clone(),
        };
        assert_eq!(
            code(
                repo.workspaces
                    .remove(&repo.root, &task("t2"), &through_link, &cid())
            ),
            "workspace.unowned",
            "nothing is removed through a link"
        );
        assert!(link.exists() && real.path.join("f.txt").exists());
    }

    #[cfg(windows)]
    fn link_dir(link: &Path, target: &Path) -> bool {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
            || Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|output| output.status.success())
    }

    #[cfg(not(windows))]
    fn link_dir(link: &Path, target: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[test]
    fn a_registered_worktree_whose_folder_is_gone_is_lost_until_a_person_prunes_it() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let first = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        fs::remove_dir_all(&first.path).unwrap();

        assert_eq!(
            code(
                repo.workspaces
                    .prepare(&repo.root, &task("t1"), Some(&first), &cid())
            ),
            "workspace.lost"
        );

        git(
            &repo.root,
            &["worktree", "unlock", first.path.to_str().unwrap()],
        );
        git(&repo.root, &["worktree", "prune"]);
        let again = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), Some(&first), &cid())
            .unwrap();
        assert!(
            again.path.join("f.txt").exists(),
            "a fresh checkout of the kept branch"
        );
    }

    #[test]
    fn only_the_top_of_a_repository_with_a_commit_gets_worktrees() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let sub = repo.root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        let plain = repo._base.path().join("plain");
        fs::create_dir_all(&plain).unwrap();
        let empty = repo._base.path().join("empty");
        fs::create_dir_all(&empty).unwrap();
        git(&empty, &["init", "-q"]);

        let prepare = |root: &Path| repo.workspaces.prepare(root, &task("t1"), None, &cid());
        assert_eq!(code(prepare(&sub)), "workspace.not_repository_root");
        assert_eq!(code(prepare(&empty)), "workspace.no_commit");
        // `plain` may sit inside a repository of the machine's temp folder;
        // either way it is refused.
        assert!(matches!(
            code(prepare(&plain)).as_str(),
            "workspace.not_a_repository" | "workspace.not_repository_root"
        ));
    }

    #[test]
    fn integration_stages_the_tasks_changes_in_the_project_folder_without_committing() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let workspace = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        fs::write(workspace.path.join("f.txt"), "a\nB\nc\n").unwrap();
        fs::write(workspace.path.join("new.txt"), "new\n").unwrap();
        fs::create_dir_all(workspace.path.join("build")).unwrap();
        fs::write(workspace.path.join("build").join("out.o"), "ignored").unwrap();
        // The user's own unrelated work in progress.
        fs::write(repo.root.join("mine.txt"), "mine\n").unwrap();
        let before = head(&repo.root);

        let integrated = repo
            .workspaces
            .integrate(
                &repo.root,
                &task("t1"),
                &workspace,
                "cortex: task t1",
                &cid(),
            )
            .unwrap();

        assert_eq!(integrated.files, 2);
        assert_eq!(
            integrated.commit,
            head(&workspace.path),
            "committed on the task's branch"
        );
        assert_eq!(head(&repo.root), before, "the user's branch did not move");
        let status = git(&repo.root, &["status", "--porcelain"]);
        assert!(status.contains("M  f.txt"), "{status}");
        assert!(status.contains("A  new.txt"), "{status}");
        assert!(
            status.contains("?? mine.txt"),
            "the user's file is untouched: {status}"
        );
        assert!(
            !status.contains("build"),
            "ignored files stay behind: {status}"
        );
        repo.workspaces
            .remove(&repo.root, &task("t1"), &workspace, &cid())
            .unwrap();
        assert!(!workspace.path.exists());
        assert!(
            git(&repo.root, &["branch", "--list", "cortex/t1"]).contains("cortex/t1"),
            "the branch keeps the task's commit"
        );
    }

    #[test]
    fn integration_is_refused_with_nothing_changed_when_it_would_mix_conflict_or_overwrite() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let workspace = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        fs::write(workspace.path.join("f.txt"), "a\nB\nc\n").unwrap();
        let integrate = || {
            repo.workspaces.integrate(
                &repo.root,
                &task("t1"),
                &workspace,
                "cortex: task t1",
                &cid(),
            )
        };

        fs::write(repo.root.join("staged.txt"), "staged\n").unwrap();
        git(&repo.root, &["add", "staged.txt"]);
        assert_eq!(code(integrate()), "workspace.index_not_clean");
        git(&repo.root, &["reset", "-q"]);
        fs::remove_file(repo.root.join("staged.txt")).unwrap();

        fs::write(repo.root.join("f.txt"), "a\nmine, not committed\nc\n").unwrap();
        assert_eq!(code(integrate()), "workspace.local_changes");
        assert_eq!(
            fs::read_to_string(repo.root.join("f.txt")).unwrap(),
            "a\nmine, not committed\nc\n",
            "the user's change is intact"
        );

        git(&repo.root, &["commit", "-qam", "the user's own change"]);
        let refused = integrate().unwrap_err();
        assert_eq!(refused.code(), "workspace.conflict");
        assert!(refused.message().contains("f.txt"), "{}", refused.message());
        assert_eq!(
            git(&repo.root, &["status", "--porcelain"]),
            "",
            "nothing changed"
        );
    }

    #[test]
    fn a_worktree_with_work_not_integrated_is_never_removed() {
        let Some(repo) = repo() else {
            eprintln!("no Git on this system: nothing to check");
            return;
        };
        let workspace = repo
            .workspaces
            .prepare(&repo.root, &task("t1"), None, &cid())
            .unwrap();
        fs::write(workspace.path.join("draft.txt"), "half done").unwrap();

        assert_eq!(
            code(
                repo.workspaces
                    .remove(&repo.root, &task("t1"), &workspace, &cid())
            ),
            "workspace.dirty"
        );
        assert_eq!(
            fs::read_to_string(workspace.path.join("draft.txt")).unwrap(),
            "half done"
        );
        let elsewhere = Workspace {
            branch: "cortex/t2".to_owned(),
            ..workspace.clone()
        };
        assert_eq!(
            code(
                repo.workspaces
                    .remove(&repo.root, &task("t1"), &elsewhere, &cid())
            ),
            "workspace.unowned"
        );
    }

    #[test]
    fn a_lock_reason_names_one_task_and_one_commit() {
        let commit = "0c8a1b650ba44786d51c623424705c8998e1a4d4";
        let reason = lock_reason(&task("t1"), commit);

        assert_eq!(base_in(&reason, &task("t1")).as_deref(), Some(commit));
        assert_eq!(base_in(&reason, &task("t2")), None);
        assert_eq!(base_in("cortex task t1 from nothex", &task("t1")), None);
        assert_eq!(base_in("", &task("t1")), None);
        assert_eq!(changed_files(" 2 files changed, 3 insertions(+)\n"), 2);
        assert_eq!(changed_files(""), 0);
    }
}
