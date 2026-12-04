//! Snapshots on disk (ADR 0043): one zip per snapshot under
//! `<data dir>/snapshots/<project id>/<taken at ms>-<reason>.zip`, written to a
//! `.part` file first so a cut write never looks like a snapshot. Folders and
//! files that are links are skipped, never followed. A restore deletes the
//! files the snapshot does not have and writes the ones it has; what the domain
//! leaves out ([`cortex_domain::snapshot`]) is never read nor touched.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::project::Project;
use cortex_domain::snapshot::{
    KEPT_PER_PROJECT, MAX_FILE_BYTES, MAX_SNAPSHOT_BYTES, MAX_SNAPSHOT_FILES, RestoreReport,
    SnapshotInfo, SnapshotPort, SnapshotReason, is_excluded_dir,
};
use cortex_domain::time::Timestamp;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

/// Failures listed in a [`RestoreReport`]: the rest are counted only.
const MAX_FAILURES_LISTED: usize = 10;

pub struct FileSnapshots {
    dir: PathBuf,
}

impl FileSnapshots {
    /// `dir` holds every Project's snapshots (`<data dir>/snapshots`).
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn project_dir(&self, project_id: &ProjectId) -> PathBuf {
        let safe: String = project_id
            .as_str()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        self.dir.join(safe)
    }

    fn zip_path(&self, snapshot: &SnapshotInfo) -> PathBuf {
        self.project_dir(&snapshot.project_id)
            .join(format!("{}.zip", snapshot.snapshot_id))
    }
}

fn failed(message: impl Into<String>, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "snapshot.failed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
}

fn io_failure(what: &str, error: &(impl std::fmt::Display + ?Sized), cid: &CorrelationId) -> CortexError {
    failed(format!("{what}: {error}"), cid)
}

/// A file of the folder: its path, its name inside the archive (`/` between
/// the parts) and its size.
struct Entry {
    path: PathBuf,
    name: String,
    bytes: u64,
}

/// The files a snapshot or a restore looks at: every regular file of `root`
/// but those in an excluded folder, in a link or in `skip` (the snapshots
/// folder, for a Project rooted at the data directory), each with whether it
/// is larger than [`MAX_FILE_BYTES`].
fn walk(root: &Path, skip: &Path) -> io::Result<Vec<(Entry, bool)>> {
    let mut found = Vec::new();
    let mut pending = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, prefix)) = pending.pop() {
        for item in fs::read_dir(&dir)? {
            let item = item?;
            let file_type = item.file_type()?;
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            if file_type.is_symlink() || item.path() == skip {
                continue;
            }
            if file_type.is_dir() {
                if !is_excluded_dir(&name) {
                    pending.push((item.path(), format!("{prefix}{name}/")));
                }
            } else if file_type.is_file() {
                let bytes = item.metadata()?.len();
                found.push((
                    Entry {
                        path: item.path(),
                        name: format!("{prefix}{name}"),
                        bytes,
                    },
                    bytes > MAX_FILE_BYTES,
                ));
            }
        }
    }
    found.sort_by(|a, b| a.0.name.cmp(&b.0.name));
    Ok(found)
}

/// `taken at ms` and the reason out of a `<ms>-<reason>.zip` file name.
fn parse_name(file_name: &str) -> Option<(i64, SnapshotReason)> {
    let stem = file_name.strip_suffix(".zip")?;
    let (millis, reason) = stem.split_once('-')?;
    Some((millis.parse().ok()?, SnapshotReason::parse(reason)?))
}

fn info_of(project_id: &ProjectId, path: &Path) -> Option<SnapshotInfo> {
    let file_name = path.file_name()?.to_str()?;
    let (millis, reason) = parse_name(file_name)?;
    let mut archive = ZipArchive::new(fs::File::open(path).ok()?).ok()?;
    let mut bytes = 0u64;
    let mut files = 0u32;
    for index in 0..archive.len() {
        let entry = archive.by_index_raw(index).ok()?;
        if !entry.is_dir() {
            files += 1;
            bytes += entry.size();
        }
    }
    Some(SnapshotInfo {
        snapshot_id: file_name.trim_end_matches(".zip").to_owned(),
        project_id: project_id.clone(),
        taken_at: Timestamp::from_unix_millis(millis),
        reason,
        files,
        bytes,
    })
}

impl SnapshotPort for FileSnapshots {
    fn take(
        &self,
        project: &Project,
        reason: SnapshotReason,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<SnapshotInfo, CortexError> {
        let root = project.root_path();
        let found = walk(root, &self.dir).map_err(|error| io_failure("the folder cannot be read", &error, correlation_id))?;
        let files: Vec<&Entry> = found
            .iter()
            .filter(|(_, too_large)| !too_large)
            .map(|(entry, _)| entry)
            .collect();
        let total: u64 = files.iter().map(|entry| entry.bytes).sum();
        if files.len() > MAX_SNAPSHOT_FILES || total > MAX_SNAPSHOT_BYTES {
            return Err(CortexError::new(
                "snapshot.too_large",
                ErrorCategory::User,
                format!(
                    "{} files and {} MiB are more than a snapshot takes ({MAX_SNAPSHOT_FILES} files, {} MiB)",
                    files.len(),
                    total / (1024 * 1024),
                    MAX_SNAPSHOT_BYTES / (1024 * 1024)
                ),
                correlation_id,
            )
            .with_remediation("Keep large generated folders out of the project, or restore with git."));
        }
        let dir = self.project_dir(project.project_id());
        fs::create_dir_all(&dir)
            .map_err(|error| io_failure("the snapshots folder cannot be created", &error, correlation_id))?;
        let name = format!("{}-{}", now.as_unix_millis(), reason.as_str());
        let part = dir.join(format!("{name}.zip.part"));
        let written = write_zip(&part, &files);
        let (count, bytes) = match written {
            Ok(done) => done,
            Err(error) => {
                let _ = fs::remove_file(&part);
                return Err(io_failure("the snapshot could not be written", &error, correlation_id));
            }
        };
        fs::rename(&part, dir.join(format!("{name}.zip")))
            .map_err(|error| io_failure("the snapshot could not be saved", &error, correlation_id))?;
        prune(&dir);
        Ok(SnapshotInfo {
            snapshot_id: name,
            project_id: project.project_id().clone(),
            taken_at: now,
            reason,
            files: count,
            bytes,
        })
    }

    fn list(
        &self,
        project_id: &ProjectId,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<SnapshotInfo>, CortexError> {
        let dir = self.project_dir(project_id);
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => {
                return Err(io_failure("the snapshots cannot be listed", &error, correlation_id));
            }
        };
        let mut found: Vec<SnapshotInfo> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| info_of(project_id, &entry.path()))
            .collect();
        found.sort_by_key(|info| std::cmp::Reverse(info.taken_at.as_unix_millis()));
        Ok(found)
    }

    fn restore(
        &self,
        snapshot: &SnapshotInfo,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<RestoreReport, CortexError> {
        let root = project.root_path();
        let file = fs::File::open(self.zip_path(snapshot))
            .map_err(|error| io_failure("the snapshot cannot be opened", &error, correlation_id))?;
        let mut archive = ZipArchive::new(file)
            .map_err(|error| io_failure("the snapshot is not a valid archive", &error, correlation_id))?;
        let mut report = RestoreReport::default();

        // What the snapshot has: only plain, relative names that stay in the folder.
        let mut wanted = HashSet::new();
        let mut names: Vec<(usize, PathBuf)> = Vec::new();
        for index in 0..archive.len() {
            let entry = archive
                .by_index_raw(index)
                .map_err(|error| io_failure("the snapshot cannot be read", &error, correlation_id))?;
            let Some(name) = entry.enclosed_name() else {
                continue;
            };
            let plain = name.components().all(|part| match part {
                Component::Normal(part) => part.to_str().is_some_and(|part| !is_excluded_dir(part)),
                _ => false,
            });
            if entry.is_dir() || !plain {
                continue;
            }
            wanted.insert(key(&name));
            names.push((index, name));
        }

        // What it does not have goes, but for what it never could have: a file too large.
        let current = walk(root, &self.dir)
            .map_err(|error| io_failure("the folder cannot be read", &error, correlation_id))?;
        for (entry, too_large) in &current {
            if *too_large || wanted.contains(&entry.name.to_lowercase()) {
                continue;
            }
            match fs::remove_file(&entry.path) {
                Ok(()) => {
                    report.removed += 1;
                    remove_empty_parents(&entry.path, root);
                }
                Err(error) => note_failure(&mut report, format!("{}: {error}", entry.name)),
            }
        }

        for (index, name) in names {
            let target = root.join(&name);
            let shown = name.display().to_string();
            let written = (|| -> io::Result<()> {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut entry = archive.by_index(index).map_err(io::Error::other)?;
                io::copy(&mut entry, &mut fs::File::create(&target)?)?;
                Ok(())
            })();
            match written {
                Ok(()) => report.restored += 1,
                Err(error) => note_failure(&mut report, format!("{shown}: {error}")),
            }
        }
        Ok(report)
    }
}

fn note_failure(report: &mut RestoreReport, what: String) {
    if report.failed.len() < MAX_FAILURES_LISTED {
        report.failed.push(what);
    }
}

/// Comparison key of a name in the archive: `/` between parts, lower case
/// (the file system of the folder ignores case).
fn key(name: &Path) -> String {
    name.components()
        .filter_map(|part| part.as_os_str().to_str())
        .collect::<Vec<_>>()
        .join("/")
        .to_lowercase()
}

fn write_zip(path: &Path, files: &[&Entry]) -> io::Result<(u32, u64)> {
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let (mut count, mut bytes) = (0u32, 0u64);
    for entry in files {
        // A file that cannot be read now (open elsewhere, or gone) is left out.
        let Ok(mut source) = fs::File::open(&entry.path) else {
            continue;
        };
        zip.start_file(entry.name.as_str(), options)
            .map_err(io::Error::other)?;
        bytes += io::copy(&mut source, &mut zip)?;
        count += 1;
    }
    zip.finish().map_err(io::Error::other)?;
    Ok((count, bytes))
}

/// Deletes the oldest snapshots of a Project beyond [`KEPT_PER_PROJECT`], and
/// any `.part` a cut write left.
fn prune(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut kept: Vec<(i64, PathBuf)> = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".part") {
            let _ = fs::remove_file(&path);
        } else if let Some((millis, _)) = parse_name(&name) {
            kept.push((millis, path));
        }
    }
    kept.sort_by_key(|(millis, _)| std::cmp::Reverse(*millis));
    for (_, path) in kept.into_iter().skip(KEPT_PER_PROJECT) {
        let _ = fs::remove_file(path);
    }
}

/// Removes the folders above `file` that its deletion left empty, up to `root`.
fn remove_empty_parents(file: &Path, root: &Path) {
    let mut parent = file.parent();
    while let Some(dir) = parent {
        if dir == root || fs::remove_dir(dir).is_err() {
            return;
        }
        parent = dir.parent();
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::ids::ProjectId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::testing::SequentialIds;
    use tempfile::TempDir;

    use super::*;

    fn cid() -> CorrelationId {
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

    fn write(root: &Path, name: &str, text: &str) {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn read(root: &Path, name: &str) -> Option<String> {
        fs::read_to_string(root.join(name)).ok()
    }

    #[test]
    fn a_restore_puts_the_files_back_and_removes_the_ones_made_since_but_not_history_or_build_output() {
        let data = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write(root.path(), "src/main.rs", "fn main() {}");
        write(root.path(), "README.md", "hello");
        write(root.path(), ".git/HEAD", "ref");
        write(root.path(), "node_modules/dep/index.js", "dep");
        let snapshots = FileSnapshots::new(data.path().to_path_buf());
        let project = project(root.path());

        let taken = snapshots
            .take(&project, SnapshotReason::Session, Timestamp::from_unix_millis(1_000), &cid())
            .unwrap();
        assert_eq!((taken.files, taken.reason), (2, SnapshotReason::Session));

        // The session: an edit, a deletion, a new file in a new folder, history, build output.
        write(root.path(), "src/main.rs", "fn main() { oops() }");
        fs::remove_file(root.path().join("README.md")).unwrap();
        write(root.path(), "src/new/extra.rs", "extra");
        write(root.path(), ".git/HEAD", "ref2");
        write(root.path(), "node_modules/dep/index.js", "dep2");

        let report = snapshots.restore(&taken, &project, &cid()).unwrap();

        assert_eq!((report.restored, report.removed), (2, 1), "{report:?}");
        assert!(report.failed.is_empty(), "{report:?}");
        assert_eq!(read(root.path(), "src/main.rs").as_deref(), Some("fn main() {}"));
        assert_eq!(read(root.path(), "README.md").as_deref(), Some("hello"));
        assert_eq!(read(root.path(), "src/new/extra.rs"), None, "made since: gone");
        assert!(!root.path().join("src/new").exists(), "and its folder with it");
        assert_eq!(read(root.path(), ".git/HEAD").as_deref(), Some("ref2"), "history untouched");
        assert_eq!(read(root.path(), "node_modules/dep/index.js").as_deref(), Some("dep2"));
    }

    #[test]
    fn a_project_rooted_at_the_data_dir_never_snapshots_or_deletes_the_snapshots_folder() {
        let root = TempDir::new().unwrap();
        write(root.path(), "config.json", "{}");
        let snapshots = FileSnapshots::new(root.path().join("snapshots"));
        let project = project(root.path());

        let first = snapshots
            .take(&project, SnapshotReason::Session, Timestamp::from_unix_millis(1_000), &cid())
            .unwrap();
        let second = snapshots
            .take(&project, SnapshotReason::Session, Timestamp::from_unix_millis(2_000), &cid())
            .unwrap();
        write(root.path(), "extra.txt", "made since");
        let report = snapshots.restore(&second, &project, &cid()).unwrap();

        assert_eq!((first.files, second.files), (1, 1), "only config.json, never a snapshot");
        assert_eq!(report.removed, 1, "{report:?}");
        assert_eq!(snapshots.list(project.project_id(), &cid()).unwrap().len(), 2);
    }

    #[test]
    fn snapshots_list_newest_first_and_only_the_newest_five_are_kept() {
        let data = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        write(root.path(), "a.txt", "a");
        let snapshots = FileSnapshots::new(data.path().to_path_buf());
        let project = project(root.path());

        for at in 1..=7 {
            let reason = if at == 7 { SnapshotReason::Restore } else { SnapshotReason::Session };
            snapshots
                .take(&project, reason, Timestamp::from_unix_millis(at * 1_000), &cid())
                .unwrap();
        }

        let listed = snapshots.list(project.project_id(), &cid()).unwrap();
        let taken: Vec<i64> = listed.iter().map(|info| info.taken_at.as_unix_millis()).collect();
        assert_eq!(taken, [7_000, 6_000, 5_000, 4_000, 3_000]);
        assert_eq!(listed[0].reason, SnapshotReason::Restore);
        assert_eq!(
            snapshots.list(&ProjectId::from_string("other"), &cid()).unwrap(),
            []
        );
    }

    #[test]
    fn an_archive_name_that_climbs_out_of_the_folder_is_never_written() {
        let data = TempDir::new().unwrap();
        let root = TempDir::new().unwrap();
        let outside = TempDir::new().unwrap();
        write(root.path(), "keep.txt", "keep");
        let snapshots = FileSnapshots::new(data.path().to_path_buf());
        let project = project(root.path());
        let info = SnapshotInfo {
            snapshot_id: "5000-session".to_owned(),
            project_id: project.project_id().clone(),
            taken_at: Timestamp::from_unix_millis(5_000),
            reason: SnapshotReason::Session,
            files: 2,
            bytes: 2,
        };
        let dir = data.path().join("p1");
        fs::create_dir_all(&dir).unwrap();
        let mut zip = ZipWriter::new(fs::File::create(dir.join("5000-session.zip")).unwrap());
        let options = SimpleFileOptions::default();
        let escape = format!("../{}/escaped.txt", outside.path().file_name().unwrap().to_string_lossy());
        zip.start_file(escape.as_str(), options).unwrap();
        io::Write::write_all(&mut zip, b"bad").unwrap();
        zip.start_file("ok.txt", options).unwrap();
        io::Write::write_all(&mut zip, b"ok").unwrap();
        zip.finish().unwrap();

        let report = snapshots.restore(&info, &project, &cid()).unwrap();

        assert_eq!(report.restored, 1, "{report:?}");
        assert!(!outside.path().join("escaped.txt").exists());
        assert_eq!(read(root.path(), "ok.txt").as_deref(), Some("ok"));
        assert_eq!(read(root.path(), "keep.txt"), None, "not in the snapshot: removed");
    }
}
