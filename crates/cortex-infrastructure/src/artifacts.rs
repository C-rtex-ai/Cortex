//! The sealer of S10 (ADR 0026): the files a Task declares as its outputs,
//! looked up under the root of its project and nowhere else, or, for an
//! attempt that ran isolated (S11, ADR 0027), under its worktree, which is
//! accepted only as a real folder right under the worktrees folder. A declared path
//! must be plain and relative (`check_output_path`); no part of it may be a
//! link or a junction, and what it resolves to must stay under the canonical
//! root, so a malicious path or a link planted by an agent reads as a refusal,
//! never as a file. A file is sealed only if it is a regular file of at most
//! `MAX_ARTIFACT_BYTES`, with its size and SHA-256.
//!
//! shortcut: a file can still be swapped between the check and the read; the
//! digest sealed from what was read is what the consumer later checks against,
//! so a swap shows as `changed`. Upgrade with handle-based opens (`openat`)
//! when an agent is not trusted with the project directory.

use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::handoff::{
    Artifact, ArtifactState, MAX_ARTIFACT_BYTES, OutputSealer, Refusal, RefusedOutput, Sealed,
    check_output_path,
};
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::ports::{IdPort, ProjectRepository};
use sha2::{Digest, Sha256};

/// Seals and checks outputs against the project folders on disk.
pub struct FsOutputSealer {
    projects: Arc<dyn ProjectRepository>,
    ids: Arc<dyn IdPort>,
    /// Where the worktrees of isolated Tasks are; without it every workspace
    /// is refused.
    worktrees: Option<PathBuf>,
}

impl FsOutputSealer {
    pub fn new(projects: Arc<dyn ProjectRepository>, ids: Arc<dyn IdPort>) -> Self {
        Self {
            projects,
            ids,
            worktrees: None,
        }
    }

    /// Accepts the worktrees right under `dir` as roots (ADR 0027).
    pub fn with_worktrees(mut self, dir: PathBuf) -> Self {
        self.worktrees = Some(dir);
        self
    }

    /// The canonical root: the project's folder, or `workspace` when it is a
    /// real folder right under the worktrees folder.
    fn root(&self, project_id: &ProjectId, workspace: Option<&Path>) -> Result<PathBuf, Refusal> {
        if let Some(workspace) = workspace {
            let link = fs::symlink_metadata(workspace)
                .map(|metadata| metadata.file_type().is_symlink())
                .unwrap_or(true);
            let real = fs::canonicalize(workspace).map_err(|_| Refusal::Unreadable)?;
            let dir = self
                .worktrees
                .as_deref()
                .and_then(|dir| fs::canonicalize(dir).ok());
            return match dir {
                Some(dir) if !link && real.parent() == Some(dir.as_path()) => Ok(real),
                _ => Err(Refusal::OutsideProject),
            };
        }
        let correlation_id = CorrelationId::generate(self.ids.as_ref());
        let project = self
            .projects
            .get(project_id, &correlation_id)
            .ok()
            .flatten()
            .ok_or(Refusal::Unreadable)?;
        fs::canonicalize(project.root_path()).map_err(|_| Refusal::Unreadable)
    }
}

impl OutputSealer for FsOutputSealer {
    fn seal(
        &self,
        project_id: &ProjectId,
        workspace: Option<&Path>,
        outputs: &[String],
    ) -> Vec<Sealed> {
        let root = self.root(project_id, workspace);
        outputs
            .iter()
            .map(|path| {
                let sealed = root
                    .clone()
                    .and_then(|root| resolve(&root, path))
                    .and_then(|real| digest(&real));
                match sealed {
                    Ok((bytes, sha256)) => Sealed::Artifact(Artifact {
                        path: path.clone(),
                        bytes,
                        sha256,
                    }),
                    Err(reason) => Sealed::Refused(RefusedOutput {
                        path: path.clone(),
                        reason,
                    }),
                }
            })
            .collect()
    }

    fn check(
        &self,
        project_id: &ProjectId,
        workspace: Option<&Path>,
        artifact: &Artifact,
    ) -> ArtifactState {
        let found = self
            .root(project_id, workspace)
            .and_then(|root| resolve(&root, &artifact.path))
            .and_then(|real| digest(&real));
        match found {
            Ok((bytes, sha256)) if bytes == artifact.bytes && sha256 == artifact.sha256 => {
                ArtifactState::Intact
            }
            Ok(_) => ArtifactState::Changed,
            Err(reason) => ArtifactState::Unavailable(reason),
        }
    }
}

/// The real path of `relative` under `root` (canonical), or why it is none.
fn resolve(root: &Path, relative: &str) -> Result<PathBuf, Refusal> {
    check_output_path(relative)?;
    let mut path = root.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        match fs::symlink_metadata(&path) {
            // Links and junctions are not followed, even inside the project.
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(Refusal::OutsideProject);
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(Refusal::Missing),
            Err(_) => return Err(Refusal::Unreadable),
        }
    }
    let real = fs::canonicalize(&path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => Refusal::Missing,
        _ => Refusal::Unreadable,
    })?;
    if !real.starts_with(root) {
        return Err(Refusal::OutsideProject);
    }
    Ok(real)
}

/// The size and the lowercase hex SHA-256 of a regular file of at most
/// [`MAX_ARTIFACT_BYTES`].
fn digest(real: &Path) -> Result<(u64, String), Refusal> {
    let metadata = fs::metadata(real).map_err(|_| Refusal::Unreadable)?;
    if !metadata.is_file() {
        return Err(Refusal::NotAFile);
    }
    if metadata.len() > MAX_ARTIFACT_BYTES {
        return Err(Refusal::TooLarge);
    }
    let file = File::open(real).map_err(|_| Refusal::Unreadable)?;
    let mut hasher = Sha256::new();
    let mut bytes = 0_u64;
    let mut buffer = [0_u8; 16 * 1024];
    // One byte past the limit, so a file that grew since `metadata` is refused.
    let mut reader = file.take(MAX_ARTIFACT_BYTES + 1);
    loop {
        let read = reader.read(&mut buffer).map_err(|_| Refusal::Unreadable)?;
        if read == 0 {
            break;
        }
        bytes += read as u64;
        hasher.update(&buffer[..read]);
    }
    if bytes > MAX_ARTIFACT_BYTES {
        return Err(Refusal::TooLarge);
    }
    let sha256 = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((bytes, sha256))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use cortex_domain::name::DisplayName;
    use cortex_domain::project::Project;
    use cortex_domain::testing::{InMemoryProjectRepository, SequentialIds};
    use cortex_domain::time::Timestamp;
    use tempfile::TempDir;

    use super::*;

    const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

    fn project(id: &str, root: &Path) -> Project {
        Project::new(
            ProjectId::from_string(id),
            DisplayName::try_from(format!("Project {id}")).unwrap(),
            root.to_path_buf(),
            Timestamp::from_unix_millis(1),
        )
    }

    /// A sealer over the given projects.
    fn sealer(projects: &[Project]) -> FsOutputSealer {
        let repository = Arc::new(InMemoryProjectRepository::new());
        let correlation_id = CorrelationId::generate(&SequentialIds::new("corr"));
        for project in projects {
            repository.insert(project, &correlation_id).unwrap();
        }
        FsOutputSealer::new(repository, Arc::new(SequentialIds::new("id")))
    }

    fn write(path: &Path, content: &[u8]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn outputs(paths: &[&str]) -> Vec<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    fn reasons(sealed: &[Sealed]) -> Vec<Result<&str, Refusal>> {
        sealed
            .iter()
            .map(|sealed| match sealed {
                Sealed::Artifact(artifact) => Ok(artifact.path.as_str()),
                Sealed::Refused(refused) => Err(refused.reason),
            })
            .collect()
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
                || std::process::Command::new("cmd")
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

    #[test]
    fn a_declared_file_is_sealed_with_its_size_and_sha256() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("out/a.txt"), b"hello");
        let sealer = sealer(&[project("p1", dir.path())]);

        let sealed = sealer.seal(
            &ProjectId::from_string("p1"),
            None,
            &outputs(&["out/a.txt"]),
        );

        assert_eq!(
            sealed,
            [Sealed::Artifact(Artifact {
                path: "out/a.txt".to_owned(),
                bytes: 5,
                sha256: HELLO_SHA256.to_owned(),
            })]
        );
    }

    #[test]
    fn every_output_gets_its_own_answer_in_order() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("a.txt"), b"hello");
        fs::create_dir_all(dir.path().join("folder")).unwrap();
        let sealer = sealer(&[project("p1", dir.path())]);

        let sealed = sealer.seal(
            &ProjectId::from_string("p1"),
            None,
            &outputs(&["a.txt", "gone.txt", "folder", "nested/gone.txt"]),
        );

        assert_eq!(
            reasons(&sealed),
            [
                Ok("a.txt"),
                Err(Refusal::Missing),
                Err(Refusal::NotAFile),
                Err(Refusal::Missing)
            ]
        );
    }

    #[test]
    fn a_malicious_path_is_refused_without_looking_for_the_file() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        fs::create_dir_all(&root).unwrap();
        write(&base.path().join("secret.txt"), b"top secret");
        write(&root.join("ok.txt"), b"hello");
        let sealer = sealer(&[project("p1", &root)]);
        let secret = base.path().join("secret.txt");
        let absolute = secret.to_string_lossy().into_owned();

        let sealed = sealer.seal(
            &ProjectId::from_string("p1"),
            None,
            &outputs(&[
                "../secret.txt",
                "ok.txt/../../secret.txt",
                "./ok.txt",
                "/secret.txt",
                &absolute,
                r"..\secret.txt",
                r"C:\Windows\win.ini",
                "ok.txt:stream",
                "",
            ]),
        );

        assert!(
            reasons(&sealed).iter().all(|r| *r == Err(Refusal::Invalid)),
            "{sealed:?}"
        );
    }

    #[test]
    fn a_link_out_of_the_project_is_never_followed() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        let outside = base.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        write(&outside.join("secret.txt"), b"top secret");
        let sealer = sealer(&[project("p1", &root)]);
        let mut paths = Vec::new();
        if link_dir(&root.join("dirlink"), &outside) {
            paths.push("dirlink/secret.txt");
        }
        if link_file(&root.join("filelink.txt"), &outside.join("secret.txt")) {
            paths.push("filelink.txt");
        }
        if paths.is_empty() {
            eprintln!("this system lets the test make no link: nothing to check");
            return;
        }

        let sealed = sealer.seal(&ProjectId::from_string("p1"), None, &outputs(&paths));

        assert!(
            reasons(&sealed)
                .iter()
                .all(|r| *r == Err(Refusal::OutsideProject)),
            "{sealed:?}"
        );
    }

    #[test]
    fn a_link_that_stays_inside_the_project_is_not_followed_either() {
        let dir = TempDir::new().unwrap();
        write(&dir.path().join("real/a.txt"), b"hello");
        if !link_dir(&dir.path().join("alias"), &dir.path().join("real")) {
            eprintln!("this system lets the test make no link: nothing to check");
            return;
        }
        let sealer = sealer(&[project("p1", dir.path())]);

        let sealed = sealer.seal(
            &ProjectId::from_string("p1"),
            None,
            &outputs(&["alias/a.txt"]),
        );

        assert_eq!(reasons(&sealed), [Err(Refusal::OutsideProject)]);
    }

    #[test]
    fn a_file_past_the_size_limit_is_refused() {
        let dir = TempDir::new().unwrap();
        let big = dir.path().join("big.bin");
        let mut file = File::create(&big).unwrap();
        file.set_len(MAX_ARTIFACT_BYTES + 1).unwrap();
        file.flush().unwrap();
        write(&dir.path().join("fits.bin"), &vec![7; 1024]);
        let exact = dir.path().join("exact.bin");
        File::create(&exact)
            .unwrap()
            .set_len(MAX_ARTIFACT_BYTES)
            .unwrap();
        let sealer = sealer(&[project("p1", dir.path())]);

        let sealed = sealer.seal(
            &ProjectId::from_string("p1"),
            None,
            &outputs(&["big.bin", "fits.bin", "exact.bin"]),
        );

        assert_eq!(
            reasons(&sealed),
            [Err(Refusal::TooLarge), Ok("fits.bin"), Ok("exact.bin")]
        );
    }

    #[test]
    fn an_artifact_is_intact_changed_or_unavailable_when_checked_later() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("out/a.txt");
        write(&file, b"hello");
        let sealer = sealer(&[project("p1", dir.path())]);
        let project_id = ProjectId::from_string("p1");
        let Sealed::Artifact(artifact) = sealer
            .seal(&project_id, None, &outputs(&["out/a.txt"]))
            .remove(0)
        else {
            panic!("sealed");
        };
        assert_eq!(
            sealer.check(&project_id, None, &artifact),
            ArtifactState::Intact
        );

        write(&file, b"HELLO");
        assert_eq!(
            sealer.check(&project_id, None, &artifact),
            ArtifactState::Changed,
            "same size, other content"
        );
        write(&file, b"hello, and more");
        assert_eq!(
            sealer.check(&project_id, None, &artifact),
            ArtifactState::Changed
        );
        write(&file, b"hello");
        assert_eq!(
            sealer.check(&project_id, None, &artifact),
            ArtifactState::Intact
        );
        fs::remove_file(&file).unwrap();
        assert_eq!(
            sealer.check(&project_id, None, &artifact),
            ArtifactState::Unavailable(Refusal::Missing)
        );
    }

    #[test]
    fn a_tampered_artifact_path_is_refused_when_checked_too() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        fs::create_dir_all(&root).unwrap();
        write(&base.path().join("secret.txt"), b"hello");
        let sealer = sealer(&[project("p1", &root)]);
        let forged = Artifact {
            path: "../secret.txt".to_owned(),
            bytes: 5,
            sha256: HELLO_SHA256.to_owned(),
        };

        assert_eq!(
            sealer.check(&ProjectId::from_string("p1"), None, &forged),
            ArtifactState::Unavailable(Refusal::Invalid)
        );
    }

    #[test]
    fn projects_do_not_see_each_other_s_files() {
        let first = TempDir::new().unwrap();
        let second = TempDir::new().unwrap();
        write(&first.path().join("a.txt"), b"hello");
        let sealer = sealer(&[project("p1", first.path()), project("p2", second.path())]);

        let in_first = sealer.seal(&ProjectId::from_string("p1"), None, &outputs(&["a.txt"]));
        let in_second = sealer.seal(&ProjectId::from_string("p2"), None, &outputs(&["a.txt"]));
        let nowhere = sealer.seal(&ProjectId::from_string("p3"), None, &outputs(&["a.txt"]));

        assert_eq!(reasons(&in_first), [Ok("a.txt")]);
        assert_eq!(reasons(&in_second), [Err(Refusal::Missing)]);
        assert_eq!(reasons(&nowhere), [Err(Refusal::Unreadable)]);
        let Sealed::Artifact(artifact) = &in_first[0] else {
            panic!("sealed");
        };
        assert_eq!(
            sealer.check(&ProjectId::from_string("p2"), None, artifact),
            ArtifactState::Unavailable(Refusal::Missing),
            "an artifact of one project is not found in another"
        );
    }

    #[test]
    fn an_isolated_attempt_is_sealed_in_its_worktree_and_only_a_worktree_is_taken_as_one() {
        let base = TempDir::new().unwrap();
        let root = base.path().join("project");
        let worktrees = base.path().join("worktrees");
        let workspace = worktrees.join("task-1");
        fs::create_dir_all(&root).unwrap();
        write(&workspace.join("out").join("a.txt"), b"hello");
        let sealer = sealer(&[project("p1", &root)]).with_worktrees(worktrees.clone());
        let p1 = ProjectId::from_string("p1");

        let sealed = sealer.seal(&p1, Some(&workspace), &outputs(&["out/a.txt"]));

        assert_eq!(reasons(&sealed), [Ok("out/a.txt")]);
        let Sealed::Artifact(artifact) = &sealed[0] else {
            panic!("sealed");
        };
        assert_eq!(artifact.sha256, HELLO_SHA256);
        assert_eq!(
            sealer.check(&p1, Some(&workspace), artifact),
            ArtifactState::Intact
        );
        assert_eq!(
            sealer.check(&p1, None, artifact),
            ArtifactState::Unavailable(Refusal::Missing),
            "not in the project folder until a person integrates it"
        );
        for not_a_worktree in [
            root.clone(),
            worktrees.clone(),
            workspace.join("out"),
            base.path().to_path_buf(),
        ] {
            assert_eq!(
                reasons(&sealer.seal(&p1, Some(&not_a_worktree), &outputs(&["out/a.txt"]))),
                [Err(Refusal::OutsideProject)],
                "{not_a_worktree:?}"
            );
        }
        let without = super::tests::sealer(&[project("p1", &root)]);
        assert_eq!(
            reasons(&without.seal(&p1, Some(&workspace), &outputs(&["out/a.txt"]))),
            [Err(Refusal::OutsideProject)],
            "a sealer that knows no worktrees takes none"
        );
        let link = worktrees.join("task-2");
        if link_dir(&link, &root) {
            assert_eq!(
                reasons(&sealer.seal(&p1, Some(&link), &outputs(&["f.txt"]))),
                [Err(Refusal::OutsideProject)],
                "a link among the worktrees is not one"
            );
        }
    }
}
