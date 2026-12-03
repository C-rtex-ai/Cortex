//! What an account's home shares with the default login, and how a home is
//! removed without touching what it shares. Ported from ccswap's `session.py`
//! and `codex_session.py` (MIT, see `third_party/ccswap/LICENSE`): files are
//! copies, directories are links (a junction on Windows, which needs no
//! privilege), and a credential is never part of either.

use std::fs;
use std::io;
use std::path::{Component, Path};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;

/// Copies `source` to `destination`, through `transform`, when there is no copy
/// yet or the source changed since: what the CLI wrote into the copy stays
/// until then. Nothing happens without a source.
pub(super) fn share_file(
    source: &Path,
    destination: &Path,
    transform: impl FnOnce(String) -> String,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let Ok(changed) = fs::metadata(source).and_then(|metadata| metadata.modified()) else {
        return Ok(());
    };
    let copied = fs::metadata(destination).and_then(|metadata| metadata.modified());
    if copied.is_ok_and(|copied| copied >= changed) {
        return Ok(());
    }
    fs::read_to_string(source)
        .and_then(|text| fs::write(destination, transform(text)))
        .map_err(|error| failed("share", destination, error, correlation_id))
}

/// Links the directory `target` at `destination`, leaving what is already there.
pub(super) fn share_directory(
    target: &Path,
    destination: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if !target.is_dir() || fs::symlink_metadata(destination).is_ok() {
        return Ok(());
    }
    link_directory(target, destination)
        .map_err(|error| failed("link", destination, error, correlation_id))
}

#[cfg(windows)]
fn link_directory(target: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};

    if std::os::windows::fs::symlink_dir(target, destination).is_ok() {
        return Ok(());
    }
    // Without the symlink privilege: a junction, which `mklink /J` makes.
    let (Some(target), Some(destination)) = (target.to_str(), destination.to_str()) else {
        return Err(io::Error::other("the path is not valid Unicode"));
    };
    if [target, destination]
        .iter()
        .any(|path| path.contains(['"', '%']))
    {
        return Err(io::Error::other("the path contains `\"` or `%`"));
    }
    let status = Command::new(crate::windows_cmd::system_cmd()?)
        .raw_arg(format!(
            "/d /v:off /s /c \"mklink /J \"{destination}\" \"{target}\"\""
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .status()?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| io::Error::other("mklink could not make a junction"))
}

#[cfg(not(windows))]
fn link_directory(target: &Path, destination: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, destination)
}

/// Deletes the account home `home`, which must be inside `root`. Links go
/// first and as links, so what they point to is never walked into.
pub(super) fn remove(
    root: &Path,
    home: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let inside = home.strip_prefix(root).is_ok_and(|rest| {
        rest.components().count() > 0
            && rest
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
    });
    if !inside {
        return Err(CortexError::new(
            "accounts.home_outside",
            ErrorCategory::Internal,
            format!(
                "{} is not an account home of Cortex, so it is not removed",
                home.display()
            ),
            correlation_id,
        ));
    }
    match fs::symlink_metadata(home) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(failed("remove", home, error, correlation_id)),
        Ok(metadata) if metadata.is_symlink() => {
            return unlink(home).map_err(|error| failed("remove", home, error, correlation_id));
        }
        Ok(_) => {}
    }
    unlink_all(home)
        .and_then(|()| fs::remove_dir_all(home))
        .map_err(|error| failed("remove", home, error, correlation_id))
}

fn unlink_all(directory: &Path) -> io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            unlink(&entry.path())?;
        } else if kind.is_dir() {
            unlink_all(&entry.path())?;
        }
    }
    Ok(())
}

/// Removes the link itself, whatever it points to.
fn unlink(link: &Path) -> io::Result<()> {
    // A directory link is removed as a directory on Windows, a file one as a file.
    fs::remove_dir(link).or_else(|_| fs::remove_file(link))
}

pub(super) fn failed(
    what: &str,
    path: &Path,
    error: io::Error,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "accounts.home_failed",
        ErrorCategory::Integration,
        format!("Could not {what} {}", path.display()),
        correlation_id,
    )
    .with_remediation("Close the programs using the folder, check its permissions and try again.")
    .with_cause(error)
}

#[cfg(test)]
mod tests {
    use super::super::testing::cid;
    use super::*;

    #[test]
    fn removing_a_home_never_reaches_what_it_shares() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("accounts");
        let shared = dir.path().join("default/skills");
        fs::create_dir_all(shared.join("mine")).unwrap();
        fs::write(shared.join("mine/SKILL.md"), "keep me").unwrap();
        let home = root.join("claude-code/work");
        fs::create_dir_all(home.join("nested")).unwrap();
        share_directory(&shared, &home.join("skills"), &cid()).unwrap();
        share_directory(&shared, &home.join("nested/skills"), &cid()).unwrap();
        assert_eq!(
            fs::read_to_string(home.join("skills/mine/SKILL.md")).unwrap(),
            "keep me"
        );

        remove(&root, &home, &cid()).unwrap();

        assert!(!home.exists());
        assert_eq!(
            fs::read_to_string(shared.join("mine/SKILL.md")).unwrap(),
            "keep me"
        );
        remove(&root, &home, &cid()).unwrap();
    }

    #[test]
    fn nothing_outside_the_accounts_folder_is_removed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("accounts");
        let other = dir.path().join("other");
        fs::create_dir_all(&other).unwrap();
        fs::create_dir_all(&root).unwrap();

        for path in [other.clone(), root.clone(), root.join("../other")] {
            let error = remove(&root, &path, &cid()).unwrap_err();
            assert_eq!(error.code(), "accounts.home_outside", "{}", path.display());
        }
        assert!(other.exists() && root.exists());
    }

    #[test]
    fn a_copy_follows_its_source_but_keeps_what_the_cli_wrote_meanwhile() {
        let dir = tempfile::tempdir().unwrap();
        let (source, copy) = (dir.path().join("source"), dir.path().join("copy"));
        let share = || share_file(&source, &copy, |text| text.to_uppercase(), &cid()).unwrap();
        share();
        assert!(!copy.exists(), "no source, no copy");

        fs::write(&source, "one").unwrap();
        share();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "ONE");

        fs::write(&copy, "written by the cli").unwrap();
        share();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "written by the cli");

        fs::write(&source, "two").unwrap();
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
        fs::File::options()
            .write(true)
            .open(&source)
            .unwrap()
            .set_modified(later)
            .unwrap();
        share();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "TWO");
    }
}
