use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use uuid::Uuid;

/// Pauses between attempts to replace a file that another program (antivirus,
/// indexer, editor) briefly holds open (Plan §47.10). Bounded: ~150 ms in total.
const REPLACE_RETRY_DELAYS: [Duration; 4] = [
    Duration::from_millis(10),
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
];

const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;

/// The local filesystem.
pub struct LocalFilesystem;

impl FilesystemPort for LocalFilesystem {
    fn create_dir_all(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        fs::create_dir_all(path).map_err(|error| {
            CortexError::new(
                "filesystem.create_dir_failed",
                ErrorCategory::Integration,
                format!("Could not create the directory {}", path.display()),
                correlation_id,
            )
            .with_remediation("Check that the parent directory exists and is writable.")
            .with_cause(error)
        })
    }

    fn is_directory(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        match fs::metadata(path) {
            Ok(metadata) => Ok(metadata.is_dir()),
            // A path that cannot exist (a file used as a directory, a character
            // Windows forbids in names) is simply not a directory.
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound
                        | io::ErrorKind::NotADirectory
                        | io::ErrorKind::InvalidFilename
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(CortexError::new(
                "filesystem.read_failed",
                ErrorCategory::Integration,
                format!("Could not inspect {}", path.display()),
                correlation_id,
            )
            .with_remediation("Check that the path is accessible and that Cortex may read it.")
            .with_cause(error)),
        }
    }

    fn read_file(
        &self,
        path: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Vec<u8>>, CortexError> {
        match fs::read(path) {
            Ok(contents) => Ok(Some(contents)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(CortexError::new(
                "filesystem.read_failed",
                ErrorCategory::Integration,
                format!("Could not read {}", path.display()),
                correlation_id,
            )
            .with_remediation("Check that the file is readable and not locked by another program.")
            .with_cause(error)),
        }
    }

    fn write_file_atomic(
        &self,
        path: &Path,
        contents: &[u8],
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        write_atomic(
            path,
            contents,
            |file, bytes| file.write_all(bytes),
            correlation_id,
        )
    }
}

/// Writes `contents` to a temporary file in the same directory, flushes it to
/// disk and only then renames it over `path`, so `path` is never partially
/// written. On failure the temporary file is removed and `path` is untouched.
fn write_atomic(
    path: &Path,
    contents: &[u8],
    write_contents: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let temp_path = temp_path_for(path);
    let result = write_temp_file(&temp_path, contents, write_contents)
        .and_then(|()| replace_with_retry(&temp_path, path));
    let Err(error) = result else {
        return Ok(());
    };
    let cleanup = match fs::remove_file(&temp_path) {
        Ok(()) => String::new(),
        Err(cleanup_error) if cleanup_error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(cleanup_error) => format!(
            "; the temporary file {} could not be removed: {cleanup_error}",
            temp_path.display()
        ),
    };
    Err(CortexError::new(
        "filesystem.write_failed",
        ErrorCategory::Integration,
        format!("Could not write {}{cleanup}", path.display()),
        correlation_id,
    )
    .with_remediation(
        "Check that the directory is writable and that no other program (antivirus, editor) \
         keeps the file locked, then retry.",
    )
    .with_cause(error))
}

/// Unique across processes, so an orphan left by a crashed process (whose PID
/// may since have been reused) can never collide with a new write. Random, not
/// time-based: it must not depend on the system clock, which a v7 UUID would
/// (and panics on one set before 1970).
fn temp_path_for(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4()))
}

/// Whether `name` is what `temp_path_for` makes: `.<file name>.<uuid>.tmp`.
fn is_partial_write(name: &str) -> bool {
    let Some(inner) = name
        .strip_prefix('.')
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    inner
        .rsplit_once('.')
        .is_some_and(|(file, id)| !file.is_empty() && id.len() == 36 && Uuid::try_parse(id).is_ok())
}

/// What `remove_partial_writes` did.
#[derive(Debug, Default)]
pub struct PartialWrites {
    pub removed: Vec<String>,
    pub failed: Vec<(String, io::Error)>,
    /// The listing broke off: the files after it were not looked at.
    pub interrupted: Option<io::Error>,
}

/// Removes the temporary files that writes cut short (a Cortex killed between
/// the write and the rename) left directly in `dir`: only regular files named
/// as `write_atomic` names them. The target of such a write was never
/// replaced, so nothing is lost. For a directory its caller owns exclusively,
/// before the first write of the run: a file of another writer in flight would
/// be taken for a leftover. `foreign` names the files of `dir` that a writer
/// outside that ownership also writes (they are not looked at).
pub fn remove_partial_writes(dir: &Path, foreign: &[&str]) -> io::Result<PartialWrites> {
    let mut outcome = PartialWrites::default();
    for entry in fs::read_dir(dir)? {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                outcome.interrupted = Some(error);
                break;
            }
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_partial_write(&name) || foreign.iter().any(|file| is_temp_of(&name, file)) {
            continue;
        }
        match entry.file_type() {
            Ok(kind) if kind.is_file() => {}
            Ok(_) => continue,
            Err(error) => {
                outcome.failed.push((name, error));
                continue;
            }
        }
        match fs::remove_file(entry.path()) {
            Ok(()) => outcome.removed.push(name),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => outcome.failed.push((name, error)),
        }
    }
    outcome.removed.sort();
    Ok(outcome)
}

/// Whether `name` is a temporary file of a write to `file`.
fn is_temp_of(name: &str, file: &str) -> bool {
    name.strip_prefix('.')
        .and_then(|rest| rest.strip_prefix(file))
        .is_some_and(|rest| rest.starts_with('.'))
}

fn write_temp_file(
    temp_path: &Path,
    contents: &[u8],
    write_contents: impl FnOnce(&mut File, &[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(temp_path)?;
    write_contents(&mut file, contents)?;
    file.sync_all()
}

/// Renames `from` over `to`, retrying with backoff while another program holds
/// one of them open (Plan §47.10).
pub(crate) fn replace_with_retry(from: &Path, to: &Path) -> io::Result<()> {
    let mut delays = REPLACE_RETRY_DELAYS.iter();
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) if is_transient_lock(&error) => match delays.next() {
                Some(delay) => thread::sleep(*delay),
                None => return Err(error),
            },
            Err(error) => return Err(error),
        }
    }
}

fn is_transient_lock(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::PermissionDenied
        || matches!(
            error.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        )
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use cortex_domain::ports::IdPort;

    use super::*;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-fs".to_owned()
        }
    }

    fn correlation_id() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn entries(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn replaces_the_file_and_leaves_no_temporary_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("record with spaces.json");

        LocalFilesystem
            .write_file_atomic(&path, b"first", &correlation_id())
            .unwrap();
        LocalFilesystem
            .write_file_atomic(&path, b"second", &correlation_id())
            .unwrap();

        assert_eq!(
            LocalFilesystem
                .read_file(&path, &correlation_id())
                .unwrap()
                .as_deref(),
            Some(&b"second"[..])
        );
        assert_eq!(entries(dir.path()), ["record with spaces.json"]);
    }

    #[test]
    fn the_name_of_a_temporary_file_is_what_the_cleanup_recognises() {
        for target in ["agents.json", "record with spaces.json", "x"] {
            let temp = temp_path_for(&Path::new("data").join(target));
            let name = temp.file_name().unwrap().to_string_lossy().into_owned();
            assert!(is_partial_write(&name), "{name}");
        }
        for name in [
            "agents.json",
            ".agents.json.tmp",
            ".agents.json.not-a-uuid.tmp",
            "..01a1503f-685a-7502-b896-25ba0ca34a4c.tmp",
            "agents.json.01a1503f-685a-7502-b896-25ba0ca34a4c.tmp",
            ".agents.json.01a1503f-685a-7502-b896-25ba0ca34a4c.json",
        ] {
            assert!(!is_partial_write(name), "{name}");
        }
    }

    #[test]
    fn partial_writes_are_removed_and_nothing_else_is_touched() {
        let dir = tempfile::tempdir().unwrap();
        let record = dir.path().join("agents.json");
        fs::write(&record, "{}").unwrap();
        let cut_short = [
            temp_path_for(&record),
            temp_path_for(&dir.path().join("processes.json")),
        ];
        for path in &cut_short {
            fs::write(path, "{ half a record").unwrap();
        }
        // Look like leftovers but are not what `write_atomic` names.
        let kept_files = [".hidden.tmp", "notes.tmp", ".agents.json.tmp"];
        for name in kept_files {
            fs::write(dir.path().join(name), "mine").unwrap();
        }
        let kept_dir = dir
            .path()
            .join(".logs.01a1503f-685a-7502-b896-25ba0ca34a4c.tmp");
        fs::create_dir(&kept_dir).unwrap();

        // Another writer's file, in the same directory, with a perfect name.
        let foreign = temp_path_for(&dir.path().join("workspaces.json"));
        fs::write(&foreign, "in flight").unwrap();

        let outcome = remove_partial_writes(dir.path(), &["workspaces.json"]).unwrap();

        let mut expected: Vec<String> = cut_short
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        expected.sort();
        assert_eq!(outcome.removed, expected);
        assert!(outcome.failed.is_empty());
        let mut kept: Vec<String> = kept_files.iter().map(|name| (*name).to_owned()).collect();
        kept.extend([
            "agents.json".to_owned(),
            foreign.file_name().unwrap().to_string_lossy().into_owned(),
            kept_dir.file_name().unwrap().to_string_lossy().into_owned(),
        ]);
        kept.sort();
        assert_eq!(entries(dir.path()), kept);
        assert_eq!(
            remove_partial_writes(dir.path(), &["workspaces.json"])
                .unwrap()
                .removed,
            Vec::<String>::new(),
            "a second run finds nothing"
        );
    }

    #[test]
    fn interrupted_write_keeps_the_previous_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        LocalFilesystem
            .write_file_atomic(&path, b"{\"valid\":true}", &correlation_id())
            .unwrap();

        let error = write_atomic(
            &path,
            b"{\"valid\":false,\"padding\":\"................\"}",
            |file, bytes| {
                file.write_all(&bytes[..10])?;
                Err(io::Error::other("simulated interruption"))
            },
            &correlation_id(),
        )
        .unwrap_err();

        assert_eq!(error.code(), "filesystem.write_failed");
        assert_eq!(
            error.source().map(ToString::to_string).as_deref(),
            Some("simulated interruption")
        );
        assert_eq!(fs::read(&path).unwrap(), b"{\"valid\":true}");
        assert_eq!(entries(dir.path()), ["config.json"]);
    }

    #[cfg(windows)]
    #[test]
    fn replace_blocked_by_another_handle_fails_after_bounded_retries() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.json");
        fs::write(&path, b"previous").unwrap();
        // Simulates another program holding the file without FILE_SHARE_DELETE.
        let holder = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .unwrap();

        let started = std::time::Instant::now();
        let error = LocalFilesystem
            .write_file_atomic(&path, b"next", &correlation_id())
            .unwrap_err();
        let elapsed = started.elapsed();
        drop(holder);

        assert_eq!(error.code(), "filesystem.write_failed");
        assert!(error.source().is_some());
        assert!(
            elapsed >= Duration::from_millis(150),
            "retried with backoff: {elapsed:?}"
        );
        assert_eq!(fs::read(&path).unwrap(), b"previous");
        assert_eq!(entries(dir.path()), ["config.json"]);
    }

    #[test]
    fn reading_a_missing_file_returns_none() {
        let dir = tempfile::tempdir().unwrap();

        let contents = LocalFilesystem
            .read_file(&dir.path().join("missing.json"), &correlation_id())
            .unwrap();

        assert_eq!(contents, None);
    }

    #[test]
    fn is_directory_is_true_only_for_an_existing_directory() {
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("My Project");
        fs::create_dir(&project).unwrap();
        let file = dir.path().join("notes.txt");
        fs::write(&file, b"x").unwrap();
        let is_directory = |path: &Path| {
            LocalFilesystem
                .is_directory(path, &correlation_id())
                .unwrap()
        };

        assert!(is_directory(&project));
        assert!(!is_directory(&file), "a file is not a directory");
        assert!(!is_directory(&dir.path().join("missing")));
        assert!(
            !is_directory(&file.join("child")),
            "a path through a file does not exist"
        );
    }

    #[cfg(windows)]
    #[test]
    fn is_directory_is_false_for_a_path_with_characters_windows_forbids() {
        let dir = tempfile::tempdir().unwrap();

        let exists = LocalFilesystem
            .is_directory(&dir.path().join("what?<name>"), &correlation_id())
            .unwrap();

        assert!(!exists);
    }

    #[test]
    fn is_directory_reports_unexpected_io_errors() {
        let error = LocalFilesystem
            .is_directory(Path::new("embedded\0nul"), &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), "filesystem.read_failed");
        assert_eq!(error.category(), ErrorCategory::Integration);
        assert!(error.remediation().is_some());
        assert!(error.source().is_some());
    }
}
