//! The read-only look at a project's folder (session 04, ADR 0039): the
//! repository Git reports, the stack its manifests name and the instruction
//! files it holds.
//!
//! The walk is bounded in every direction (`project_context`'s limits): a few
//! levels of folders, a few hundred folders, a few thousand entries per
//! folder, a few dozen files read and a few hundred KiB of text. It enters no
//! folder of dependencies, build output, tool state or credentials, nor one
//! that holds a repository of its own, and it follows no link or junction: a
//! link is reported, never read, and every file it reads resolves, once
//! canonical, under the canonical root. It reads only files whose names are
//! known (instruction files, manifests and markers), never because of their
//! content, runs nothing the project holds and touches no network.
//!
//! Git runs through the runner of `worktrees` (fixed arguments, no shell, the
//! repository's hooks and `core.fsmonitor` off, no optional lock, so nothing is
//! written): `rev-parse` for where the repository is and `status` for the
//! branch, `HEAD` and what differs. Git still reads the repository's own
//! configuration, as it does for a person who runs it there.
//!
//! shortcut: a file can still be swapped between the check and the read; the
//! digest taken from what was read is what a later review is compared with, so
//! a swap shows as a change. Upgrade with handle-based opens when the project
//! folder is not the user's own.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::ProjectScannerPort;
use cortex_domain::project::Project;
use cortex_domain::project_context::{
    INSTRUCTION_FILES, InstructionFile, InstructionFormat, InstructionProblem, MAX_FOLDER_ENTRIES,
    MAX_INSTRUCTION_BYTES, MAX_INSTRUCTION_FILES, MAX_INSTRUCTION_TOTAL_BYTES, MAX_MANIFEST_BYTES,
    MAX_MANIFESTS, MAX_SCAN_DEPTH, MAX_SCAN_FOLDERS, MAX_SKIPPED, ProjectScan, Repository,
    RepositoryState, RootAccess, SkipReason, Skipped, StackBuilder, StackFile, WorkingTree,
    display_path, is_excluded_folder, is_plain_relative_path, stack_file,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::setup::{CommandPort, ExecutableLocator, find_in_dirs};
use sha2::{Digest, Sha256};

use crate::worktrees::{GIT, Git, NO_HOOKS};

/// `rev-parse`: where the repository is.
const LOCATE_TIMEOUT: Duration = Duration::from_secs(10);
/// `status`: the repository's size decides.
const STATUS_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_REASON_CHARS: usize = 200;

pub struct FsProjectScanner {
    pub(crate) commands: Arc<dyn CommandPort>,
    pub(crate) locator: Arc<dyn ExecutableLocator>,
    /// A folder that is never created: `core.hooksPath` names it, so no hook
    /// of a repository runs.
    pub(crate) no_hooks: PathBuf,
}

impl FsProjectScanner {
    /// Scans with the `git` that `locator` finds, run by `commands`;
    /// `worktrees_dir` is where the worktrees of Tasks live (it holds the
    /// folder the hooks path names).
    pub fn new(
        commands: Arc<dyn CommandPort>,
        locator: Arc<dyn ExecutableLocator>,
        worktrees_dir: &Path,
    ) -> Self {
        Self {
            commands,
            locator,
            no_hooks: worktrees_dir.join(NO_HOOKS),
        }
    }

    fn repository(&self, root: &Path, correlation_id: &CorrelationId) -> Repository {
        let Some(executable) = find_in_dirs(self.locator.search_path().iter(), GIT) else {
            return Repository::GitMissing;
        };
        let git = Git::new(executable, self.commands.as_ref(), &self.no_hooks);
        inspect(&git, root, correlation_id)
    }
}

impl ProjectScannerPort for FsProjectScanner {
    fn access(&self, root: &Path, _correlation_id: &CorrelationId) -> RootAccess {
        access(root)
    }

    fn scan(&self, project: &Project, correlation_id: &CorrelationId) -> ProjectScan {
        let root = project.root_path();
        let mut scan = scan_files(root);
        scan.repository = self.repository(root, correlation_id);
        scan
    }

    fn instructions(
        &self,
        project: &Project,
        _correlation_id: &CorrelationId,
    ) -> Vec<InstructionFile> {
        walk_files(project.root_path(), false).instructions
    }

    fn files(&self, project: &Project, _correlation_id: &CorrelationId) -> Vec<String> {
        list_files(project.root_path())
    }

    fn file(
        &self,
        project: &Project,
        relative: &str,
        _correlation_id: &CorrelationId,
    ) -> Option<PathBuf> {
        if !is_plain_relative_path(relative) {
            return None;
        }
        let root = fs::canonicalize(project.root_path()).ok()?;
        let real = fs::canonicalize(root.join(relative)).ok()?;
        (real.starts_with(&root) && real.is_file()).then_some(real)
    }
}

// ------------------------------------------------------------------- files --

/// Deepest folder `list_files` enters, below the root.
const MAX_FILES_DEPTH: usize = 12;
/// Most folders `list_files` reads.
const MAX_FILES_FOLDERS: usize = 4_000;
/// Most files `list_files` returns.
const MAX_FILES_LISTED: usize = 20_000;

/// The files under `root` a message may point at, breadth first and bounded
/// by the limits above: no excluded folder, no link, no name a plain relative
/// path cannot hold.
fn list_files(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut folders = VecDeque::from([(root.to_path_buf(), String::new(), 0usize)]);
    let mut read = 0;
    while let Some((dir, prefix, depth)) = folders.pop_front() {
        if read == MAX_FILES_FOLDERS {
            break;
        }
        read += 1;
        let Ok((entries, _)) = read_entries(&dir) else {
            continue;
        };
        for (name, kind) in entries {
            let relative = format!("{prefix}{name}");
            if !is_plain_relative_path(&relative) {
                continue;
            }
            match kind {
                Kind::File => {
                    if files.len() == MAX_FILES_LISTED {
                        break;
                    }
                    files.push(relative);
                }
                Kind::Dir if depth < MAX_FILES_DEPTH && !is_excluded_folder(&name) => {
                    folders.push_back((dir.join(&name), format!("{relative}/"), depth + 1));
                }
                _ => {}
            }
        }
    }
    files.sort();
    files
}

// ------------------------------------------------------------------ access --

fn access(root: &Path) -> RootAccess {
    match fs::metadata(root) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => RootAccess::Missing,
        Err(error) => RootAccess::Denied(reason_of(&error)),
        Ok(metadata) if !metadata.is_dir() => RootAccess::NotAFolder,
        Ok(_) => match fs::read_dir(root) {
            Ok(_) => RootAccess::Readable,
            Err(error) => RootAccess::Denied(reason_of(&error)),
        },
    }
}

/// An I/O error as one line for the person: the OS's own words, which name no
/// path.
fn reason_of(error: &io::Error) -> String {
    one_line(&error.to_string())
}

/// `text` as one line that holds nothing secret-shaped, at most
/// [`MAX_REASON_CHARS`] characters.
fn one_line(text: &str) -> String {
    let cleaned = Redactor::default().clean_line(text);
    let cleaned = cleaned.trim();
    match cleaned.char_indices().nth(MAX_REASON_CHARS) {
        Some((end, _)) => format!("{}…", &cleaned[..end]),
        None => cleaned.to_owned(),
    }
}

// -------------------------------------------------------------------- walk --

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    File,
    Dir,
    Link,
}

/// Why a file could not be read inside the root.
enum Unreadable {
    /// Once canonical, it is not under the canonical root.
    Outside,
    TooLarge,
    Io,
}

struct Walk {
    canonical_root: PathBuf,
    /// Whether manifests and markers are looked at.
    with_stack: bool,
    stack: StackBuilder,
    instructions: Vec<InstructionFile>,
    skipped: Vec<Skipped>,
    instruction_bytes: u64,
    manifests_read: usize,
    instruction_limit_noted: bool,
    manifest_limit_noted: bool,
    folder_limit_noted: bool,
    /// Folders listed so far, the one being listed included.
    listed: usize,
}

/// The files of `root`: stack and instruction files. `repository` is left for
/// the caller.
fn scan_files(root: &Path) -> ProjectScan {
    walk_files(root, true)
}

/// `scan_files`, reading the manifests only when `with_stack`.
fn walk_files(root: &Path, with_stack: bool) -> ProjectScan {
    let mut walk = Walk {
        canonical_root: PathBuf::new(),
        with_stack,
        stack: StackBuilder::default(),
        instructions: Vec::new(),
        skipped: Vec::new(),
        instruction_bytes: 0,
        manifests_read: 0,
        instruction_limit_noted: false,
        manifest_limit_noted: false,
        folder_limit_noted: false,
        listed: 0,
    };
    match fs::canonicalize(root) {
        Ok(canonical) => walk.canonical_root = canonical,
        Err(_) => {
            walk.skip("", SkipReason::UnreadableFolder);
            return walk.finish();
        }
    }
    let mut queue: VecDeque<(PathBuf, String, usize)> =
        VecDeque::from([(root.to_path_buf(), String::new(), 0)]);
    while let Some((dir, relative, depth)) = queue.pop_front() {
        walk.listed += 1;
        walk.folder(&dir, &relative, depth, &mut queue);
    }
    walk.finish()
}

fn join(relative: &str, name: &str) -> String {
    if relative.is_empty() {
        name.to_owned()
    } else {
        format!("{relative}/{name}")
    }
}

impl Walk {
    fn finish(mut self) -> ProjectScan {
        // The whole project first, then folder by folder, as an Agent reads
        // them (`project_context::instruction_refs`).
        self.instructions.sort_by_cached_key(|file| {
            let folder = file.folder();
            let depth = if folder.is_empty() {
                0
            } else {
                folder.split('/').count()
            };
            (depth, folder.to_owned(), file.format, file.path.clone())
        });
        ProjectScan {
            repository: Repository::None,
            stack: self.stack.finish(),
            instructions: self.instructions,
            skipped: self.skipped,
        }
    }

    fn skip(&mut self, relative: &str, reason: SkipReason) {
        let path = display_path(relative);
        let known = self
            .skipped
            .iter()
            .any(|skipped| skipped.path == path && skipped.reason == reason);
        if !known && self.skipped.len() < MAX_SKIPPED {
            self.skipped.push(Skipped { path, reason });
        }
    }

    fn folder(
        &mut self,
        dir: &Path,
        relative: &str,
        depth: usize,
        queue: &mut VecDeque<(PathBuf, String, usize)>,
    ) {
        let (entries, cut) = match read_entries(dir) {
            Ok(read) => read,
            Err(_) => return self.skip(relative, SkipReason::UnreadableFolder),
        };
        if cut {
            self.skip(relative, SkipReason::EntryLimit);
        }
        self.instruction_files(dir, relative, &entries);
        for (name, kind) in &entries {
            let path = join(relative, name);
            match kind {
                Kind::File => {
                    if self.with_stack {
                        self.stack_file(&dir.join(name), &path, name);
                    }
                }
                // Said by name, never looked at: not even to find out what it
                // points to (a link to a network share would make the system
                // connect to it). The report is capped, so a tree full of
                // links is not a full report.
                Kind::Link => self.skip(&path, SkipReason::Link),
                Kind::Dir => {
                    if depth == MAX_SCAN_DEPTH || is_excluded_folder(name) {
                        continue;
                    }
                    // Past the folder limit nothing more is queued, so a
                    // folder of thousands of subfolders costs no more than
                    // the limit.
                    if self.listed + queue.len() >= MAX_SCAN_FOLDERS {
                        if !self.folder_limit_noted {
                            self.folder_limit_noted = true;
                            self.skip(&path, SkipReason::FolderLimit);
                        }
                        continue;
                    }
                    // A folder with a repository of its own is its own
                    // project's.
                    if fs::symlink_metadata(dir.join(name).join(".git")).is_ok() {
                        self.skip(&path, SkipReason::NestedRepository);
                        continue;
                    }
                    queue.push_back((dir.join(name), path, depth + 1));
                }
            }
        }
    }

    fn stack_file(&mut self, file: &Path, relative: &str, name: &str) {
        let Some(kind) = stack_file(name) else {
            return;
        };
        let shown = display_path(relative);
        if kind == StackFile::Marker {
            return self.stack.add_file(&shown, None);
        }
        if self.manifests_read == MAX_MANIFESTS {
            if !self.manifest_limit_noted {
                self.manifest_limit_noted = true;
                self.skip(relative, SkipReason::ManifestLimit);
            }
            return;
        }
        self.manifests_read += 1;
        match read_inside(&self.canonical_root, file, MAX_MANIFEST_BYTES) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => self.stack.add_file(&shown, Some(&text)),
                Err(_) => self.stack.add_file(&shown, None),
            },
            Err(Unreadable::TooLarge | Unreadable::Io) => self.stack.add_file(&shown, None),
            // Not under the root once canonical: it says nothing about it.
            Err(Unreadable::Outside) => {}
        }
    }

    /// The instruction files of the folder at `relative`.
    fn instruction_files(&mut self, dir: &Path, relative: &str, entries: &[(String, Kind)]) {
        for (name, format) in INSTRUCTION_FILES {
            let found = match name.split_once('/') {
                // `.claude/CLAUDE.md`: the folder is looked up in the listing
                // and the file inside it, by its name, once the folder is
                // known to be a real folder.
                Some((folder, file)) => {
                    let Some((folder, kind)) = find(entries, folder) else {
                        continue;
                    };
                    match kind {
                        Kind::Dir => {
                            let path = dir.join(folder).join(file);
                            match fs::symlink_metadata(&path) {
                                Ok(metadata) => Some((
                                    join(&join(relative, folder), file),
                                    path,
                                    kind_of(&metadata),
                                    metadata.len(),
                                )),
                                Err(_) => None,
                            }
                        }
                        Kind::Link => {
                            self.skip(&join(relative, folder), SkipReason::Link);
                            None
                        }
                        Kind::File => None,
                    }
                }
                None => find(entries, name).map(|(real, kind)| {
                    let path = dir.join(real);
                    let size = fs::symlink_metadata(&path).map_or(0, |metadata| metadata.len());
                    (join(relative, real), path, kind, size)
                }),
            };
            let Some((path, file, kind, size)) = found else {
                continue;
            };
            self.instruction(path, &file, format, kind, size);
        }
    }

    fn instruction(
        &mut self,
        path: String,
        file: &Path,
        format: InstructionFormat,
        kind: Kind,
        size: u64,
    ) {
        if kind == Kind::Dir {
            return;
        }
        if self.instructions.len() == MAX_INSTRUCTION_FILES {
            if !self.instruction_limit_noted {
                self.instruction_limit_noted = true;
                self.skip(&path, SkipReason::InstructionLimit);
            }
            return;
        }
        let refused = |path: String, problem: InstructionProblem, size: u64| {
            InstructionFile::refused(display_path(&path), format, size, problem)
        };
        let file = if kind == Kind::Link {
            refused(path, InstructionProblem::Link, 0)
        } else if !is_plain_relative_path(&path) {
            refused(path, InstructionProblem::UnsafePath, 0)
        } else if size > MAX_INSTRUCTION_BYTES {
            refused(path, InstructionProblem::TooLarge, size)
        } else if self.instruction_bytes + size > MAX_INSTRUCTION_TOTAL_BYTES {
            refused(path, InstructionProblem::OverBudget, size)
        } else {
            match read_inside(&self.canonical_root, file, MAX_INSTRUCTION_BYTES) {
                Ok(bytes) => {
                    self.instruction_bytes += bytes.len() as u64;
                    let fingerprint = sha256_hex(&bytes);
                    InstructionFile::read(path, format, &bytes, fingerprint)
                }
                Err(Unreadable::Outside) => refused(path, InstructionProblem::Link, 0),
                Err(Unreadable::TooLarge) => refused(path, InstructionProblem::TooLarge, size),
                Err(Unreadable::Io) => refused(path, InstructionProblem::Unreadable, size),
            }
        };
        self.instructions.push(file);
    }
}

/// The entry called `name`, ignoring case (the file systems Cortex runs on
/// do), with its name as the folder has it.
fn find<'a>(entries: &'a [(String, Kind)], name: &str) -> Option<(&'a str, Kind)> {
    entries
        .iter()
        .find(|(entry, _)| entry.eq_ignore_ascii_case(name))
        .map(|(entry, kind)| (entry.as_str(), *kind))
}

fn kind_of(metadata: &fs::Metadata) -> Kind {
    let file_type = metadata.file_type();
    if file_type.is_symlink() {
        Kind::Link
    } else if file_type.is_dir() {
        Kind::Dir
    } else {
        Kind::File
    }
}

/// The entries of `dir` by name, files, folders and links only, at most
/// [`MAX_FOLDER_ENTRIES`] of them; `true` when the folder had more.
fn read_entries(dir: &Path) -> io::Result<(Vec<(String, Kind)>, bool)> {
    let mut entries = Vec::new();
    let mut cut = false;
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else { continue };
        if entries.len() == MAX_FOLDER_ENTRIES {
            cut = true;
            break;
        }
        // A name that is not Unicode cannot be one Cortex looks for.
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let kind = if file_type.is_symlink() {
            Kind::Link
        } else if file_type.is_dir() {
            Kind::Dir
        } else if file_type.is_file() {
            Kind::File
        } else {
            continue;
        };
        entries.push((name, kind));
    }
    entries.sort();
    Ok((entries, cut))
}

/// The bytes of `file`, at most `limit`, once it is known to be under the
/// canonical root.
fn read_inside(canonical_root: &Path, file: &Path, limit: u64) -> Result<Vec<u8>, Unreadable> {
    let real = fs::canonicalize(file).map_err(|_| Unreadable::Io)?;
    if !real.starts_with(canonical_root) {
        return Err(Unreadable::Outside);
    }
    let mut bytes = Vec::new();
    // One byte past the limit, so a file that grew since it was listed is
    // refused rather than cut.
    File::open(&real)
        .and_then(|file| file.take(limit + 1).read_to_end(&mut bytes))
        .map_err(|_| Unreadable::Io)?;
    if bytes.len() as u64 > limit {
        return Err(Unreadable::TooLarge);
    }
    Ok(bytes)
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

// --------------------------------------------------------------------- git --

fn inspect(git: &Git<'_>, root: &Path, correlation_id: &CorrelationId) -> Repository {
    let unreadable = |reason: &str| Repository::Unreadable {
        reason: one_line(reason),
    };
    let located = match git.run(
        root,
        &[
            "rev-parse",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
        LOCATE_TIMEOUT,
        correlation_id,
    ) {
        Ok(located) => located,
        Err(error) => return unreadable(error.message()),
    };
    if !located.succeeded() {
        let line = located.last_line().unwrap_or("Git gave no reason");
        // A `.git` that Git does not take for a repository is a broken one,
        // not a folder outside any repository.
        let broken = fs::symlink_metadata(root.join(".git")).is_ok();
        return if line.to_lowercase().contains("not a git repository") && !broken {
            Repository::None
        } else if broken {
            unreadable("the .git entry of this folder is not a valid repository")
        } else {
            unreadable(line)
        };
    }
    let answered: Vec<&str> = located
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    let [top, git_dir, common_dir] = answered[..] else {
        return unreadable("Git answered in a way Cortex does not understand");
    };
    let linked_worktree = !same_folder(&root.join(git_dir), &root.join(common_dir));
    let subfolder = !same_folder(Path::new(top), root);

    // `status` compares files with the index, and a file filter the
    // repository's configuration names (`filter.<name>.clean`, picked by a
    // `.gitattributes`) is a command Git then runs. A repository can arrive
    // with such a configuration, so each filter is switched off for this one
    // call, and a configuration that cannot be switched off is not run.
    let filters = match neutralized_filters(git, root, correlation_id) {
        Ok(filters) => filters,
        Err(reason) => {
            return unreadable(&format!("`git status` was not run here: {reason}"));
        }
    };
    let mut status = Status::default();
    let outcome = git.run_lines(
        root,
        &filters,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=normal",
            "--ignore-submodules=all",
        ],
        STATUS_TIMEOUT,
        &mut |line| status.line(line),
        correlation_id,
    );
    match outcome {
        Ok(outcome) if !outcome.succeeded() => {
            return unreadable(outcome.last_line().unwrap_or("Git gave no reason"));
        }
        // Too slow to finish: what came first is still true, and the counts
        // say they are cut.
        Err(_) if status.header_seen() => status.changes.partial = true,
        Err(error) => return unreadable(error.message()),
        Ok(_) => {}
    }
    let Some((branch, detached, head)) = status.head() else {
        return unreadable("Git answered in a way Cortex does not understand");
    };
    Repository::Found(RepositoryState {
        linked_worktree,
        subfolder,
        top_level: PathBuf::from(top),
        branch,
        detached,
        head,
        changes: status.changes,
    })
}

/// The most file filters a repository may configure for Cortex to run
/// `status` on it.
const MAX_FILTER_DRIVERS: usize = 64;

/// The `-c` entries that switch off every file filter (`filter.<name>.*`) the
/// configuration Git reads here defines: no command to run, and none required.
/// Empty when it defines none. `Err` (one line) when that cannot be done: the
/// names could not be listed, there are more than [`MAX_FILTER_DRIVERS`] of
/// them, or one has a name `-c` cannot carry.
pub(crate) fn neutralized_filters(
    git: &Git<'_>,
    root: &Path,
    correlation_id: &CorrelationId,
) -> Result<Vec<String>, String> {
    // Names only: the values are the commands, and are never read here.
    let listed = git
        .run(
            root,
            &["config", "--name-only", "--get-regexp", r"^filter\."],
            LOCATE_TIMEOUT,
            correlation_id,
        )
        .map_err(|error| error.message().to_owned())?;
    match listed.exit_code {
        // None configured.
        Some(1) => return Ok(Vec::new()),
        Some(0) => {}
        _ => {
            return Err(listed
                .last_line()
                .unwrap_or("Git gave no reason")
                .to_owned());
        }
    }
    let mut drivers: Vec<&str> = Vec::new();
    for key in listed
        .stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        // `filter.<driver>.<variable>`; a driver's name may have dots.
        let Some((driver, _variable)) = key
            .strip_prefix("filter.")
            .and_then(|rest| rest.rsplit_once('.'))
        else {
            continue;
        };
        if !driver.is_empty() && !drivers.contains(&driver) {
            drivers.push(driver);
        }
    }
    if drivers.len() > MAX_FILTER_DRIVERS {
        return Err(format!(
            "its configuration defines more than {MAX_FILTER_DRIVERS} file filters"
        ));
    }
    let mut config = Vec::with_capacity(drivers.len() * 4);
    for driver in drivers {
        // `-c name=value` splits at the first `=`: such a name cannot be
        // switched off, so nothing is run.
        if driver.contains('=') {
            return Err(
                "a file filter of its configuration has a name that cannot be switched off"
                    .to_owned(),
            );
        }
        for (variable, value) in [
            ("clean", ""),
            ("smudge", ""),
            ("process", ""),
            ("required", "false"),
        ] {
            config.push(format!("filter.{driver}.{variable}={value}"));
        }
    }
    Ok(config)
}

/// Whether two paths are the same folder: canonical when they can be made so,
/// else compared as text.
fn same_folder(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => normal(a) == normal(b),
    }
}

fn normal(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

/// `git status --porcelain=v2 --branch`, read line by line.
#[derive(Default)]
struct Status {
    oid: Option<String>,
    branch: Option<String>,
    changes: WorkingTree,
}

impl Status {
    fn line(&mut self, line: &str) {
        if let Some(oid) = line.strip_prefix("# branch.oid ") {
            self.oid = Some(oid.trim().to_owned());
        } else if let Some(branch) = line.strip_prefix("# branch.head ") {
            self.branch = Some(branch.trim().to_owned());
        } else if line.starts_with("1 ") || line.starts_with("2 ") {
            // `1 XY ...`: X is the index's side, Y the working tree's; `.`
            // is unchanged.
            let mut parts = line.split(' ');
            let xy = parts.nth(1).unwrap_or("..").as_bytes();
            if xy.first().is_some_and(|x| *x != b'.') {
                self.changes.staged = self.changes.staged.saturating_add(1);
            }
            if xy.get(1).is_some_and(|y| *y != b'.') {
                self.changes.modified = self.changes.modified.saturating_add(1);
            }
        } else if line.starts_with("u ") {
            self.changes.conflicted = self.changes.conflicted.saturating_add(1);
        } else if line.starts_with("? ") {
            self.changes.untracked = self.changes.untracked.saturating_add(1);
        }
    }

    fn header_seen(&self) -> bool {
        self.oid.is_some() && self.branch.is_some()
    }

    /// The branch, whether `HEAD` is detached and its short id.
    fn head(&self) -> Option<(Option<String>, bool, Option<String>)> {
        let (oid, branch) = (self.oid.as_deref()?, self.branch.as_deref()?);
        let detached = branch == "(detached)";
        let head = (oid != "(initial)").then(|| oid.chars().take(12).collect());
        Some(((!detached).then(|| branch.to_owned()), detached, head))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::Command;

    use cortex_domain::error::{CortexError, ErrorCategory};
    use cortex_domain::ids::ProjectId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::project_context::{Confidence, StackKind};
    use cortex_domain::setup::{CommandOutcome, CommandSpec};
    use cortex_domain::testing::{FakeCommands, SequentialIds};
    use cortex_domain::time::Timestamp;
    use tempfile::TempDir;

    use crate::commands::SystemCommands;
    use crate::locator::SystemLocator;

    use super::*;

    fn write(path: &Path, content: impl AsRef<[u8]>) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn correlation() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn project(root: &Path) -> Project {
        Project::new(
            ProjectId::from_string("p1"),
            DisplayName::try_from("Project".to_owned()).unwrap(),
            root.to_path_buf(),
            Timestamp::from_unix_millis(1),
        )
    }

    fn paths(scan: &ProjectScan) -> Vec<&str> {
        scan.instructions.iter().map(|f| f.path.as_str()).collect()
    }

    /// A directory link `link` to `target`; `false` when this system lets the
    /// test user make none (a Windows account without the privilege and
    /// without junctions).
    fn link_dir(link: &Path, target: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_dir(target, link).is_ok()
                || Command::new("cmd")
                    .args(["/C", "mklink", "/J"])
                    .arg(link)
                    .arg(target)
                    .output()
                    .is_ok_and(|output| output.status.success())
        }
    }

    fn link_file(link: &Path, target: &Path) -> bool {
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(target, link).is_ok()
        }
        #[cfg(windows)]
        {
            std::os::windows::fs::symlink_file(target, link).is_ok()
        }
    }

    // ------------------------------------------------------------- files --

    #[test]
    fn finds_instruction_files_with_their_fingerprint_and_scope() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("CLAUDE.md"), "# Rules\n- be kind\n");
        write(&dir.path().join("AGENTS.md"), "agents");
        write(&dir.path().join(".claude/CLAUDE.md"), "folder form");
        write(&dir.path().join("services/api/AGENTS.md"), "api rules");
        write(&dir.path().join("README.md"), "not an instruction file");
        write(&dir.path().join("notes/instructions.md"), "nor this");

        let scan = scan_files(dir.path());

        // The whole project first, a folder's files in the order of
        // `INSTRUCTION_FILES`.
        assert_eq!(
            paths(&scan),
            [
                "AGENTS.md",
                "CLAUDE.md",
                ".claude/CLAUDE.md",
                "services/api/AGENTS.md"
            ]
        );
        let claude = scan
            .instructions
            .iter()
            .find(|f| f.path == "CLAUDE.md")
            .unwrap();
        assert_eq!(claude.format, InstructionFormat::ClaudeMd);
        assert_eq!(claude.bytes, 18);
        assert_eq!(claude.fingerprint, sha256_hex(b"# Rules\n- be kind\n"));
        assert_eq!(claude.fingerprint.len(), 64);
        assert_eq!(claude.preview.as_deref(), Some("# Rules\n- be kind\n"));
        assert!(claude.problem.is_none());
        let nested = scan
            .instructions
            .iter()
            .find(|f| f.path == "services/api/AGENTS.md")
            .unwrap();
        assert_eq!(nested.folder(), "services/api");
        assert!(scan.skipped.is_empty(), "{:?}", scan.skipped);
    }

    #[test]
    fn folders_past_the_depth_limit_are_not_entered() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("a/b/c/AGENTS.md"), "depth 3");
        write(&dir.path().join("a/b/c/d/AGENTS.md"), "depth 4");

        let scan = scan_files(dir.path());

        assert_eq!(paths(&scan), ["a/b/c/AGENTS.md"]);
    }

    #[test]
    fn dependency_build_and_credential_folders_are_never_entered() {
        let dir = TempDir::new().unwrap();
        for folder in [
            "node_modules/pkg",
            "target",
            ".ssh",
            ".aws",
            "dist",
            ".git/hooks",
            "Vendor",
        ] {
            write(
                &dir.path().join(folder).join("CLAUDE.md"),
                "must not be read",
            );
            write(
                &dir.path().join(folder).join("package.json"),
                r#"{"dependencies":{"react":"1"}}"#,
            );
        }
        write(&dir.path().join("src/AGENTS.md"), "fine");

        let scan = scan_files(dir.path());

        assert_eq!(paths(&scan), ["src/AGENTS.md"]);
        assert!(scan.stack.is_empty(), "{:?}", scan.stack);
    }

    #[test]
    fn a_nested_repository_is_reported_and_not_entered() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("inner/.git/HEAD"), "ref: refs/heads/main");
        write(&dir.path().join("inner/CLAUDE.md"), "inner project");
        write(&dir.path().join("worktree/.git"), "gitdir: ../elsewhere");
        write(&dir.path().join("worktree/AGENTS.md"), "linked worktree");
        write(&dir.path().join("CLAUDE.md"), "outer");

        let scan = scan_files(dir.path());

        assert_eq!(paths(&scan), ["CLAUDE.md"]);
        assert_eq!(
            scan.skipped,
            [
                Skipped {
                    path: "inner".to_owned(),
                    reason: SkipReason::NestedRepository
                },
                Skipped {
                    path: "worktree".to_owned(),
                    reason: SkipReason::NestedRepository
                },
            ]
        );
    }

    #[test]
    fn a_link_is_reported_and_never_read_even_when_it_stays_inside() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        let outside = base.path().join("outside");
        write(&root.join("real/AGENTS.md"), "inside");
        write(&outside.join("AGENTS.md"), "TOP SECRET outside the project");
        write(&outside.join("secret.md"), "TOP SECRET");
        let escape = link_dir(&root.join("escape"), &outside);
        let alias = link_dir(&root.join("alias"), &root.join("real"));
        let file = link_file(&root.join("CLAUDE.md"), &outside.join("secret.md"));
        if !(escape || alias || file) {
            eprintln!("this system lets the test make no link: nothing to check");
            return;
        }

        let scan = scan_files(&root);

        let all = format!("{scan:?}");
        assert!(!all.contains("TOP SECRET"), "{all}");
        assert!(
            !scan
                .instructions
                .iter()
                .any(|f| f.path.starts_with("escape/") || f.path.starts_with("alias/"))
        );
        let reported = |path: &str| {
            scan.skipped
                .iter()
                .any(|s| s.reason == SkipReason::Link && s.path == path)
        };
        if escape {
            assert!(reported("escape"), "{:?}", scan.skipped);
        }
        if alias {
            assert!(reported("alias"), "{:?}", scan.skipped);
        }
        if file {
            let claude = scan
                .instructions
                .iter()
                .find(|f| f.path == "CLAUDE.md")
                .unwrap();
            assert_eq!(claude.problem, Some(InstructionProblem::Link));
            assert!(claude.preview.is_none() && claude.fingerprint.is_empty());
        }
    }

    #[test]
    fn a_dot_claude_folder_that_is_a_link_is_not_followed() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        let outside = base.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        write(&outside.join("CLAUDE.md"), "TOP SECRET");
        if !link_dir(&root.join(".claude"), &outside) {
            eprintln!("this system lets the test make no link: nothing to check");
            return;
        }

        let scan = scan_files(&root);

        assert!(scan.instructions.is_empty(), "{scan:?}");
        assert!(
            scan.skipped
                .iter()
                .any(|s| s.path == ".claude" && s.reason == SkipReason::Link)
        );
    }

    #[test]
    fn a_file_past_the_size_limit_is_listed_and_never_read() {
        let dir = TempDir::new().unwrap();
        let mut big = File::create(dir.path().join("CLAUDE.md")).unwrap();
        big.write_all(&vec![b'x'; MAX_INSTRUCTION_BYTES as usize + 1])
            .unwrap();
        write(
            &dir.path().join("AGENTS.md"),
            vec![b'y'; MAX_INSTRUCTION_BYTES as usize],
        );

        let scan = scan_files(dir.path());

        let claude = scan
            .instructions
            .iter()
            .find(|f| f.path == "CLAUDE.md")
            .unwrap();
        assert_eq!(claude.problem, Some(InstructionProblem::TooLarge));
        assert_eq!(claude.bytes, MAX_INSTRUCTION_BYTES + 1);
        assert!(claude.preview.is_none() && claude.fingerprint.is_empty());
        // Exactly at the limit is fine.
        let agents = scan
            .instructions
            .iter()
            .find(|f| f.path == "AGENTS.md")
            .unwrap();
        assert!(agents.problem.is_none());
        assert_eq!(agents.bytes, MAX_INSTRUCTION_BYTES);
    }

    #[test]
    fn the_instruction_files_of_a_scan_share_a_byte_budget() {
        let dir = TempDir::new().unwrap();
        // 9 folders of 31 KiB: the 9th goes past 256 KiB.
        for index in 0..9 {
            write(
                &dir.path().join(format!("d{index}/AGENTS.md")),
                vec![b'a'; 31 * 1024],
            );
        }

        let scan = scan_files(dir.path());

        let problems: Vec<_> = scan.instructions.iter().map(|f| f.problem).collect();
        assert_eq!(problems.len(), 9);
        assert_eq!(problems.iter().filter(|p| p.is_none()).count(), 8);
        assert_eq!(problems[8], Some(InstructionProblem::OverBudget));
    }

    #[test]
    fn bytes_that_are_not_text_are_refused_and_secrets_are_masked() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("CLAUDE.md"), [0xff, 0xfe, 0x00, 0x01]);
        write(
            &dir.path().join("AGENTS.md"),
            "key = ghp_abcdefghijklmnopqrstuvwxyz0123456789\n",
        );

        let scan = scan_files(dir.path());

        let claude = scan
            .instructions
            .iter()
            .find(|f| f.path == "CLAUDE.md")
            .unwrap();
        assert_eq!(claude.problem, Some(InstructionProblem::NotText));
        let agents = scan
            .instructions
            .iter()
            .find(|f| f.path == "AGENTS.md")
            .unwrap();
        assert!(agents.secret_like);
        assert_eq!(agents.problem, Some(InstructionProblem::LooksSecret));
        assert!(agents.content.is_none());
        assert!(!agents.preview.as_deref().unwrap().contains("ghp_abc"));
        // The fingerprint is of the file, secret and all.
        assert_eq!(
            agents.fingerprint,
            sha256_hex(b"key = ghp_abcdefghijklmnopqrstuvwxyz0123456789\n")
        );
    }

    #[test]
    fn env_files_and_other_names_are_never_opened() {
        let dir = TempDir::new().unwrap();
        write(
            &dir.path().join(".env"),
            "API_KEY=ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        );
        write(&dir.path().join(".env.local"), "SECRET=1");
        write(&dir.path().join("id_rsa"), "-----BEGIN PRIVATE KEY-----");
        write(&dir.path().join("credentials.json"), "{}");

        let scan = scan_files(dir.path());

        assert!(scan.instructions.is_empty());
        assert!(scan.stack.is_empty());
        assert!(scan.skipped.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_path_with_a_control_character_is_refused() {
        let dir = TempDir::new().unwrap();
        write(
            &dir.path().join("bad\nname/AGENTS.md"),
            "x\n- injected line",
        );

        let scan = scan_files(dir.path());

        let file = &scan.instructions[0];
        assert_eq!(file.problem, Some(InstructionProblem::UnsafePath));
        assert_eq!(file.path, "bad?name/AGENTS.md");
        assert!(file.preview.is_none());
    }

    #[test]
    fn instruction_files_beyond_the_limit_are_reported_once() {
        let dir = TempDir::new().unwrap();
        for index in 0..(MAX_INSTRUCTION_FILES + 4) {
            write(&dir.path().join(format!("p{index:02}/AGENTS.md")), "x");
        }

        let scan = scan_files(dir.path());

        assert_eq!(scan.instructions.len(), MAX_INSTRUCTION_FILES);
        assert_eq!(
            scan.skipped
                .iter()
                .filter(|s| s.reason == SkipReason::InstructionLimit)
                .count(),
            1
        );
    }

    #[test]
    fn folders_past_the_folder_limit_are_not_listed() {
        let dir = TempDir::new().unwrap();
        for index in 0..(MAX_SCAN_FOLDERS + 5) {
            fs::create_dir_all(dir.path().join(format!("f{index:03}"))).unwrap();
        }
        // Sorted by name: the last folders are the ones left out.
        write(&dir.path().join("f404/AGENTS.md"), "never listed");
        write(&dir.path().join("f000/AGENTS.md"), "listed");

        let scan = scan_files(dir.path());

        assert_eq!(paths(&scan), ["f000/AGENTS.md"]);
        assert!(
            scan.skipped
                .iter()
                .any(|s| s.reason == SkipReason::FolderLimit)
        );
    }

    #[test]
    fn a_folder_with_too_many_entries_is_cut_and_says_so() {
        let dir = TempDir::new().unwrap();
        for index in 0..(MAX_FOLDER_ENTRIES + 1) {
            File::create(dir.path().join(format!("file{index:04}.txt"))).unwrap();
        }

        let scan = scan_files(dir.path());

        assert!(
            scan.skipped
                .iter()
                .any(|s| s.path.is_empty() && s.reason == SkipReason::EntryLimit)
        );
    }

    #[test]
    fn manifests_name_the_stack_with_the_path_that_says_so() {
        let dir = TempDir::new().unwrap();
        write(
            &dir.path().join("Cargo.toml"),
            "[workspace]\n[workspace.dependencies]\ntauri = \"2\"\n",
        );
        write(
            &dir.path().join("apps/ui/package.json"),
            r#"{"dependencies":{"react":"18"},"devDependencies":{"typescript":"5"}}"#,
        );
        write(&dir.path().join("apps/ui/tsconfig.json"), "{}");
        write(&dir.path().join("broken/package.json"), "{ not json");
        write(&dir.path().join("src/main.rs"), "fn main() {}");

        let scan = scan_files(dir.path());

        let named = |name: &str| {
            scan.stack
                .iter()
                .find(|f| f.name == name)
                .unwrap_or_else(|| panic!("{name} in {:?}", scan.stack))
        };
        assert_eq!(named("Rust").evidence, ["Cargo.toml"]);
        assert_eq!(named("Tauri").confidence, Confidence::High);
        assert_eq!(
            named("React").evidence,
            ["apps/ui/package.json (dependency react)"]
        );
        assert_eq!(named("TypeScript").kind, StackKind::Language);
        let javascript = named("JavaScript");
        assert!(
            javascript
                .evidence
                .contains(&"broken/package.json (not valid JSON)".to_owned())
        );
        assert!(
            javascript
                .evidence
                .contains(&"apps/ui/package.json".to_owned())
        );
        // Nothing is guessed from source files.
        assert!(!scan.stack.iter().any(|f| f.name == "Python"));
    }

    #[test]
    fn a_manifest_too_large_to_read_is_named_without_its_content() {
        let dir = TempDir::new().unwrap();
        let mut text = String::from(r#"{"dependencies":{"react":"1"},"x":""#);
        text.push_str(&"a".repeat(MAX_MANIFEST_BYTES as usize));
        text.push_str("\"}");
        write(&dir.path().join("package.json"), text);

        let scan = scan_files(dir.path());

        let javascript = scan.stack.iter().find(|f| f.name == "JavaScript").unwrap();
        assert_eq!(javascript.evidence, ["package.json (not read)"]);
        assert!(!scan.stack.iter().any(|f| f.name == "React"));
    }

    #[test]
    fn a_project_without_manifests_claims_nothing() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("main.py"), "print('hi')");
        write(&dir.path().join("index.js"), "1");
        write(&dir.path().join("notes.txt"), "rust go java");

        let scan = scan_files(dir.path());

        assert!(scan.stack.is_empty());
        assert!(scan.instructions.is_empty());
    }

    #[test]
    fn a_missing_root_is_reported_as_unreadable() {
        let dir = TempDir::new().unwrap();

        let scan = scan_files(&dir.path().join("gone"));

        assert_eq!(
            scan.skipped,
            [Skipped {
                path: String::new(),
                reason: SkipReason::UnreadableFolder
            }]
        );
    }

    #[test]
    fn access_tells_a_missing_folder_a_file_and_a_readable_folder_apart() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("file.txt"), "x");

        assert_eq!(access(dir.path()), RootAccess::Readable);
        assert_eq!(access(&dir.path().join("gone")), RootAccess::Missing);
        assert_eq!(access(&dir.path().join("file.txt")), RootAccess::NotAFolder);
    }

    #[test]
    fn the_os_reason_is_one_short_line_without_secrets() {
        let denied = io::Error::from(io::ErrorKind::PermissionDenied);
        assert!(!reason_of(&denied).is_empty());
        assert!(!reason_of(&denied).contains('\n'));
        let long = io::Error::other(format!(
            "token: ghp_abcdefghijklmnopqrstuvwxyz0123456789 {}",
            "x".repeat(500)
        ));
        let reason = reason_of(&long);
        assert!(!reason.contains("ghp_abc"), "{reason}");
        assert!(reason.chars().count() <= MAX_REASON_CHARS + 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_that_cannot_be_listed_is_denied() {
        use std::os::unix::fs::PermissionsExt;

        let dir = TempDir::new().unwrap();
        let locked = dir.path().join("locked");
        fs::create_dir_all(locked.join("sub")).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // The superuser reads anything: nothing to check then.
        let denied = fs::read_dir(&locked).is_err();

        let result = access(&locked);
        let scan = scan_files(&locked);
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();

        if denied {
            assert!(matches!(result, RootAccess::Denied(_)), "{result:?}");
            assert_eq!(scan.skipped[0].reason, SkipReason::UnreadableFolder);
        }
    }

    // --------------------------------------------------------------- git --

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

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new(GIT)
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(["-c", "core.safecrlf=false", "-c", "commit.gpgsign=false"])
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

    /// A repository on `main` with one commit.
    fn repository() -> TempDir {
        let dir = TempDir::new().unwrap();
        git(dir.path(), &["init", "-q"]);
        git(dir.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]);
        write(&dir.path().join("a.txt"), "one\n");
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "first"]);
        dir
    }

    fn found(repository: Repository) -> RepositoryState {
        match repository {
            Repository::Found(state) => state,
            other => panic!("expected a repository, got {other:?}"),
        }
    }

    fn look(root: &Path) -> Repository {
        scanner().scan(&project(root), &correlation()).repository
    }

    #[test]
    fn a_folder_outside_any_repository_is_not_a_repository() {
        if !git_available() {
            return;
        }
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("a.txt"), "x");

        assert_eq!(look(dir.path()), Repository::None);
    }

    #[test]
    fn a_clean_repository_reports_its_branch_and_head() {
        if !git_available() {
            return;
        }
        let dir = repository();

        let state = found(look(dir.path()));

        assert_eq!(state.branch.as_deref(), Some("main"));
        assert!(!state.detached && !state.subfolder && !state.linked_worktree);
        assert_eq!(
            state.head,
            Some(git(dir.path(), &["rev-parse", "HEAD"])[..12].to_owned())
        );
        assert!(state.changes.is_clean(), "{:?}", state.changes);
    }

    #[test]
    fn a_dirty_repository_counts_what_differs_without_changing_it() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(&dir.path().join("a.txt"), "changed\n");
        write(&dir.path().join("staged.txt"), "new\n");
        git(dir.path(), &["add", "staged.txt"]);
        write(&dir.path().join("untracked.txt"), "u\n");
        write(&dir.path().join("untracked2.txt"), "u\n");
        let index_before = fs::read(dir.path().join(".git/index")).unwrap();

        let state = found(look(dir.path()));

        assert_eq!(state.changes.modified, 1);
        assert_eq!(state.changes.staged, 1);
        assert_eq!(state.changes.untracked, 2);
        assert_eq!(state.changes.conflicted, 0);
        assert!(!state.changes.is_clean() && !state.changes.partial);
        // Read-only: not even the index was refreshed.
        assert_eq!(
            fs::read(dir.path().join(".git/index")).unwrap(),
            index_before
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "changed\n"
        );
    }

    #[test]
    fn a_merge_conflict_is_counted() {
        if !git_available() {
            return;
        }
        let dir = repository();
        git(dir.path(), &["checkout", "-q", "-b", "other"]);
        write(&dir.path().join("a.txt"), "other\n");
        git(dir.path(), &["commit", "-q", "-am", "other"]);
        git(dir.path(), &["checkout", "-q", "main"]);
        write(&dir.path().join("a.txt"), "main\n");
        git(dir.path(), &["commit", "-q", "-am", "main"]);
        let merge = Command::new(GIT)
            .arg("-C")
            .arg(dir.path())
            .args(["-c", "user.name=Test", "-c", "user.email=test@localhost"])
            .args(["merge", "other"])
            .output()
            .unwrap();
        assert!(!merge.status.success());

        let state = found(look(dir.path()));

        assert_eq!(
            state.changes.conflicted,
            1,
            "staged {} modified {} untracked {} partial {} merge stderr {:?}",
            state.changes.staged,
            state.changes.modified,
            state.changes.untracked,
            state.changes.partial,
            String::from_utf8_lossy(&merge.stderr)
        );
    }

    #[test]
    fn a_subfolder_of_a_repository_says_where_the_repository_is() {
        if !git_available() {
            return;
        }
        let dir = repository();
        write(&dir.path().join("services/api/main.rs"), "fn main() {}");

        let state = found(look(&dir.path().join("services/api")));

        assert!(state.subfolder);
        assert!(
            same_folder(&state.top_level, dir.path()),
            "{:?}",
            state.top_level
        );
        assert_eq!(state.branch.as_deref(), Some("main"));
    }

    #[test]
    fn a_linked_worktree_is_told_from_its_main_checkout() {
        if !git_available() {
            return;
        }
        let dir = repository();
        let parent = TempDir::new().unwrap();
        let linked = parent.path().join("linked");
        git(
            dir.path(),
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feature",
                linked.to_str().unwrap(),
            ],
        );

        let state = found(look(&linked));

        assert!(state.linked_worktree);
        assert_eq!(state.branch.as_deref(), Some("feature"));
        assert!(!state.subfolder);
        assert!(!found(look(dir.path())).linked_worktree);
    }

    #[test]
    fn a_repository_without_a_commit_has_no_head_and_a_detached_head_has_no_branch() {
        if !git_available() {
            return;
        }
        let empty = TempDir::new().unwrap();
        git(empty.path(), &["init", "-q"]);
        git(empty.path(), &["symbolic-ref", "HEAD", "refs/heads/trunk"]);

        let unborn = found(look(empty.path()));

        assert_eq!(unborn.head, None);
        assert_eq!(unborn.branch.as_deref(), Some("trunk"));
        assert_eq!(
            look(empty.path()).isolation_blocker(),
            Some("the repository has no commit yet")
        );

        let dir = repository();
        git(dir.path(), &["checkout", "-q", "--detach"]);

        let detached = found(look(dir.path()));

        assert!(detached.detached);
        assert_eq!(detached.branch, None);
        assert!(detached.head.is_some());
    }

    #[test]
    fn a_broken_git_entry_is_unreadable_not_absent() {
        if !git_available() {
            return;
        }
        let dir = TempDir::new().unwrap();
        write(&dir.path().join(".git"), "gitdir: ../does-not-exist\n");

        let repository = look(dir.path());

        assert!(
            matches!(repository, Repository::Unreadable { .. }),
            "{repository:?}"
        );
        let other = TempDir::new().unwrap();
        fs::create_dir_all(other.path().join(".git")).unwrap();
        fs::write(other.path().join(".git/HEAD"), "garbage").unwrap();
        assert!(matches!(look(other.path()), Repository::Unreadable { .. }));
    }

    #[test]
    fn without_git_on_the_path_the_repository_is_unknown() {
        struct NoPath;
        impl ExecutableLocator for NoPath {
            fn search_path(&self) -> Vec<PathBuf> {
                Vec::new()
            }
            fn known_folder(&self, _: cortex_domain::setup::KnownFolder) -> Option<PathBuf> {
                None
            }
        }
        let commands = Arc::new(FakeCommands::default());
        let scanner = FsProjectScanner::new(commands.clone(), Arc::new(NoPath), Path::new("x"));
        let dir = TempDir::new().unwrap();

        let scan = scanner.scan(&project(dir.path()), &correlation());

        assert_eq!(scan.repository, Repository::GitMissing);
        assert!(commands.runs().is_empty());
    }

    // ----------------------------------------------- git, answers faked --

    struct WithGit {
        /// Keeps the folder with the fake `git` alive.
        _dir: TempDir,
    }

    impl WithGit {
        /// A search path with a `git` file in it, so that nothing runs.
        fn new() -> (Self, Arc<dyn ExecutableLocator>) {
            struct Fixed(PathBuf);
            impl ExecutableLocator for Fixed {
                fn search_path(&self) -> Vec<PathBuf> {
                    vec![self.0.clone()]
                }
                fn known_folder(&self, _: cortex_domain::setup::KnownFolder) -> Option<PathBuf> {
                    None
                }
            }
            let dir = TempDir::new().unwrap();
            fs::write(dir.path().join(GIT), "").unwrap();
            let locator = Arc::new(Fixed(dir.path().to_path_buf()));
            (Self { _dir: dir }, locator)
        }
    }

    fn outcome(code: i32, stdout: &str, stderr: &str) -> CommandOutcome {
        CommandOutcome {
            exit_code: Some(code),
            stdout: stdout.to_owned(),
            stderr: stderr.to_owned(),
            ..CommandOutcome::default()
        }
    }

    type Answer = (Vec<String>, Result<CommandOutcome, CortexError>);

    /// A scanner whose Git answers `answer` for every call but the query of
    /// the repository's file filters, with the lines the answer streams. The
    /// query says none is configured, or lists `filters` (one name per line).
    fn faked_with(
        filters: Option<String>,
        mut answer: impl FnMut(&CommandSpec) -> Answer + Send + 'static,
    ) -> (FsProjectScanner, Arc<FakeCommands>, WithGit) {
        let (guard, locator) = WithGit::new();
        let commands = Arc::new(FakeCommands::default());
        commands.respond(move |spec| {
            if spec.args.iter().any(|arg| arg == "config") {
                let outcome = match &filters {
                    None => outcome(1, "", ""),
                    Some(names) => outcome(0, names, ""),
                };
                return (vec![], Ok(outcome));
            }
            answer(spec)
        });
        let scanner = FsProjectScanner::new(commands.clone(), locator, Path::new("worktrees"));
        (scanner, commands, guard)
    }

    /// `faked_with`, for a repository that configures no file filter.
    fn faked(
        answer: impl FnMut(&CommandSpec) -> Answer + Send + 'static,
    ) -> (FsProjectScanner, Arc<FakeCommands>, WithGit) {
        faked_with(None, answer)
    }

    fn scan_with(scanner: &FsProjectScanner) -> Repository {
        let dir = TempDir::new().unwrap();
        scanner
            .scan(&project(dir.path()), &correlation())
            .repository
    }

    fn subcommand(spec: &CommandSpec) -> &str {
        spec.args
            .iter()
            .skip(2)
            .find(|arg| !arg.starts_with('-') && !arg.contains('='))
            .map(String::as_str)
            .unwrap()
    }

    #[test]
    fn git_runs_only_three_read_only_commands_with_fixed_arguments() {
        let (scanner, commands, _guard) = faked(|spec| {
            if spec.args.iter().any(|arg| arg == "rev-parse") {
                (vec![], Ok(outcome(0, "/p\n.git\n.git\n", "")))
            } else {
                (
                    vec![
                        "# branch.oid 0123456789abcdef".into(),
                        "# branch.head main".into(),
                    ],
                    Ok(outcome(0, "", "")),
                )
            }
        });

        let repository = scan_with(&scanner);

        assert_eq!(found(repository).branch.as_deref(), Some("main"));
        let runs = commands.runs();
        assert_eq!(
            runs.iter().map(subcommand).collect::<Vec<_>>(),
            ["rev-parse", "config", "status"]
        );
        // The one `config` call only lists the names of file filters.
        let tail: Vec<&str> = runs[1]
            .args
            .iter()
            .map(String::as_str)
            .skip_while(|arg| *arg != "config")
            .collect();
        assert_eq!(
            tail,
            ["config", "--name-only", "--get-regexp", r"^filter\."]
        );
        for run in &runs {
            let joined = run.args.join(" ");
            assert!(joined.contains("core.fsmonitor=false"), "{joined}");
            assert!(joined.contains("core.hooksPath="), "{joined}");
            assert!(
                run.environment
                    .contains(&("GIT_OPTIONAL_LOCKS".to_owned(), "0".to_owned()))
            );
            assert!(
                run.environment
                    .contains(&("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()))
            );
            assert!(run.args.iter().all(|arg| {
                ![
                    "add",
                    "commit",
                    "checkout",
                    "fetch",
                    "push",
                    "clean",
                    "reset",
                    "--unset",
                    "--add",
                    "--replace-all",
                ]
                .contains(&arg.as_str())
            }));
        }
    }

    const STATUS_ANSWER: [&str; 2] = ["# branch.oid 0123456789abcdef", "# branch.head main"];

    /// A Git that finds a repository and answers a status with no change.
    fn healthy(spec: &CommandSpec) -> Answer {
        if spec.args.iter().any(|arg| arg == "rev-parse") {
            (vec![], Ok(outcome(0, "/p\n.git\n.git\n", "")))
        } else {
            (
                STATUS_ANSWER
                    .iter()
                    .map(|line| (*line).to_owned())
                    .collect(),
                Ok(outcome(0, "", "")),
            )
        }
    }

    #[test]
    fn every_file_filter_of_the_configuration_is_switched_off_for_the_status() {
        let (scanner, commands, _guard) = faked_with(
            Some(
                "filter.lfs.clean\nfilter.lfs.smudge\nfilter.lfs.process\nfilter.lfs.required\n\
                 filter.evil.clean\nfilter.my.driver.clean\nfilter.NoDots\n"
                    .to_owned(),
            ),
            healthy,
        );

        let repository = scan_with(&scanner);

        assert_eq!(found(repository).branch.as_deref(), Some("main"));
        let status = commands.runs().pop().unwrap();
        assert_eq!(subcommand(&status), "status");
        let pairs: Vec<&str> = status
            .args
            .windows(2)
            .filter(|pair| pair[0] == "-c" && pair[1].starts_with("filter."))
            .map(|pair| pair[1].as_str())
            .collect();
        assert_eq!(
            pairs,
            [
                "filter.lfs.clean=",
                "filter.lfs.smudge=",
                "filter.lfs.process=",
                "filter.lfs.required=false",
                "filter.evil.clean=",
                "filter.evil.smudge=",
                "filter.evil.process=",
                "filter.evil.required=false",
                "filter.my.driver.clean=",
                "filter.my.driver.smudge=",
                "filter.my.driver.process=",
                "filter.my.driver.required=false",
            ]
        );
        // The switches come after the fixed options, so they win, and before
        // the subcommand.
        let first_filter = status
            .args
            .iter()
            .position(|a| a.starts_with("filter."))
            .unwrap();
        let fsmonitor = status
            .args
            .iter()
            .position(|a| a == "core.fsmonitor=false")
            .unwrap();
        let subcommand_at = status.args.iter().position(|a| a == "status").unwrap();
        assert!(fsmonitor < first_filter && first_filter < subcommand_at);
    }

    #[test]
    fn a_configuration_whose_filters_cannot_be_switched_off_is_not_run() {
        let many: String = (0..=MAX_FILTER_DRIVERS)
            .map(|index| format!("filter.d{index}.clean\n"))
            .collect();
        for names in [many, "filter.a=b.clean\n".to_owned()] {
            let (scanner, commands, _guard) = faked_with(Some(names), healthy);

            let Repository::Unreadable { reason } = scan_with(&scanner) else {
                panic!("expected unreadable");
            };

            assert!(
                reason.starts_with("`git status` was not run here"),
                "{reason}"
            );
            // Git was asked where the repository is and for the filters, and
            // never to compare the working tree.
            let asked: Vec<String> = commands
                .runs()
                .iter()
                .map(|run| subcommand(run).to_owned())
                .collect();
            assert_eq!(asked, ["rev-parse", "config"]);
        }
    }

    #[test]
    fn a_filter_query_that_fails_keeps_the_status_from_running() {
        let (guard, locator) = WithGit::new();
        let commands = Arc::new(FakeCommands::default());
        commands.respond(|spec| {
            if spec.args.iter().any(|arg| arg == "config") {
                (
                    vec![],
                    Ok(outcome(
                        128,
                        "",
                        "fatal: bad config line 3 in file .git/config",
                    )),
                )
            } else {
                healthy(spec)
            }
        });
        let scanner = FsProjectScanner::new(commands.clone(), locator, Path::new("worktrees"));

        let Repository::Unreadable { reason } = scan_with(&scanner) else {
            panic!("expected unreadable");
        };

        assert!(reason.contains("bad config line"), "{reason}");
        assert!(
            commands
                .runs()
                .iter()
                .all(|run| subcommand(run) != "status")
        );
        drop(guard);
    }

    /// A repository whose configuration runs a command for every file Git
    /// compares with the index: the one way `git status` can run code that the
    /// repository brought along.
    #[test]
    fn a_file_filter_the_repository_brought_is_never_run_by_the_look() {
        if !git_available() {
            return;
        }
        let dir = repository();
        // After the commit, so the index does not know the filter. The
        // command leaves a mark in the working tree and passes the text on.
        fs::write(dir.path().join(".gitattributes"), "* filter=evil\n").unwrap();
        let config = fs::read_to_string(dir.path().join(".git/config")).unwrap();
        fs::write(
            dir.path().join(".git/config"),
            // Quoted as a whole: an unquoted `;` starts a comment in a config.
            format!(
                "{config}[filter \"evil\"]\n\tclean = \"sh -c 'echo ran > filter-ran.txt; cat'\"\n"
            ),
        )
        .unwrap();
        let mark = dir.path().join("filter-ran.txt");
        // Same size, new time: the index entry no longer matches, so Git
        // reads the file through the filter to compare.
        fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        // The check of the test itself: left alone, Git does run the filter.
        let plain = Command::new(GIT)
            .arg("-C")
            .arg(dir.path())
            .args(["status", "--porcelain"])
            .output()
            .unwrap();
        assert!(plain.status.success());
        if !mark.exists() {
            eprintln!("this system does not run the test filter: nothing to check");
            return;
        }
        fs::remove_file(&mark).unwrap();
        // Rewritten again: the plain run may have refreshed what the index knows.
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(dir.path().join("a.txt"), "one\n").unwrap();

        let looked = found(look(dir.path()));

        assert!(
            !mark.exists(),
            "the repository's filter ran during the look"
        );
        assert_eq!(looked.branch.as_deref(), Some("main"));
    }

    #[test]
    fn the_instruction_files_alone_need_no_git_and_no_manifest() {
        let (scanner, commands, _guard) = faked(|_| (vec![], Ok(outcome(0, "", ""))));
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("AGENTS.md"), "rules");
        write(
            &dir.path().join("package.json"),
            r#"{"dependencies":{"react":"1"}}"#,
        );

        let files = scanner.instructions(&project(dir.path()), &correlation());

        assert_eq!(
            files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
            ["AGENTS.md"]
        );
        assert!(commands.runs().is_empty());
    }

    #[test]
    fn a_failing_git_is_unreadable_with_one_clean_line() {
        let (scanner, _commands, _guard) = faked(|_| {
            (
                vec![],
                Ok(outcome(
                    128,
                    "",
                    "warning: x\nfatal: detected dubious ownership token: ghp_abcdefghijklmnopqrstuvwxyz0123456789\n",
                )),
            )
        });

        let Repository::Unreadable { reason } = scan_with(&scanner) else {
            panic!("expected unreadable");
        };

        assert!(
            reason.starts_with("fatal: detected dubious ownership"),
            "{reason}"
        );
        assert!(!reason.contains("ghp_abc"));
        assert!(!reason.contains('\n'));
    }

    #[test]
    fn an_answer_that_is_not_what_git_says_is_unreadable_not_a_guess() {
        for stdout in ["", "just one line", "a\nb\nc\nd\n"] {
            let (scanner, _commands, _guard) = faked(move |_| (vec![], Ok(outcome(0, stdout, ""))));
            assert!(
                matches!(scan_with(&scanner), Repository::Unreadable { .. }),
                "{stdout:?}"
            );
        }
        // A status without its header lines.
        let (scanner, _commands, _guard) = faked(|spec| {
            if spec.args.iter().any(|arg| arg == "rev-parse") {
                (vec![], Ok(outcome(0, "/p\n.git\n.git\n", "")))
            } else {
                (
                    vec!["1 .M N... 100644 100644 100644 a b a.txt".into()],
                    Ok(outcome(0, "", "")),
                )
            }
        });
        assert!(matches!(scan_with(&scanner), Repository::Unreadable { .. }));
    }

    #[test]
    fn a_status_that_times_out_keeps_the_header_and_marks_the_counts_cut() {
        let (scanner, _commands, _guard) = faked(|spec| {
            if spec.args.iter().any(|arg| arg == "rev-parse") {
                return (vec![], Ok(outcome(0, "/p\n.git\n.git\n", "")));
            }
            (
                vec![
                    "# branch.oid (initial)".into(),
                    "# branch.head main".into(),
                    "? new.txt".into(),
                ],
                Ok(CommandOutcome {
                    timed_out: true,
                    ..CommandOutcome::default()
                }),
            )
        });

        let state = found(scan_with(&scanner));

        assert!(state.changes.partial);
        assert_eq!(state.changes.untracked, 1);
        assert_eq!(state.head, None);
    }

    #[test]
    fn a_git_that_cannot_be_launched_is_unreadable() {
        let (scanner, _commands, _guard) = faked(|_| {
            (
                vec![],
                Err(CortexError::new(
                    "process.launch_failed",
                    ErrorCategory::Integration,
                    "The process could not start",
                    &CorrelationId::generate(&SequentialIds::new("c")),
                )),
            )
        });

        assert!(matches!(scan_with(&scanner), Repository::Unreadable { .. }));
    }

    #[test]
    fn status_lines_are_counted_by_their_kind() {
        let mut status = Status::default();
        for line in [
            "# branch.oid 0123456789abcdef0123",
            "# branch.head (detached)",
            "# branch.upstream origin/main",
            "1 M. N... 100644 100644 100644 a b staged.txt",
            "1 .M N... 100644 100644 100644 a b modified.txt",
            "1 MM N... 100644 100644 100644 a b both.txt",
            "2 R. N... 100644 100644 100644 a b R100 new.txt\told.txt",
            "u UU N... 1 2 3 a b c conflicted.txt",
            "? untracked.txt",
            "! ignored.txt",
            "warning: something on stderr",
            "",
        ] {
            status.line(line);
        }

        assert_eq!(status.changes.staged, 3);
        assert_eq!(status.changes.modified, 2);
        assert_eq!(status.changes.conflicted, 1);
        assert_eq!(status.changes.untracked, 1);
        assert_eq!(
            status.head(),
            Some((None, true, Some("0123456789ab".to_owned())))
        );
    }

    #[test]
    fn files_lists_what_a_message_may_point_at_and_file_stays_inside_the_root() {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("proj");
        write(&root.join("README.md"), "r");
        write(&root.join("src/main.rs"), "m");
        write(&root.join("node_modules/x/index.js"), "x");
        write(&root.join(".git/config"), "c");
        write(&dir.path().join("outside.txt"), "o");
        let project = project(&root);
        let scanner = scanner();
        assert_eq!(
            scanner.files(&project, &correlation()),
            vec!["README.md".to_owned(), "src/main.rs".to_owned()]
        );
        let found = scanner
            .file(&project, "src/main.rs", &correlation())
            .unwrap();
        assert!(found.ends_with("main.rs") && found.is_file());
        assert_eq!(
            scanner.file(&project, "../outside.txt", &correlation()),
            None
        );
        assert_eq!(scanner.file(&project, "src", &correlation()), None);
        assert_eq!(scanner.file(&project, "missing.rs", &correlation()), None);
    }
}
