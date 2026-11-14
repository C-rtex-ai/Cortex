//! Where the GitHub authorization is kept between runs (ADR 0041): `github_integration.json` beside the workspace
//! history and `identity_session.json`, outside any workspace. It is its own file, never a field of the sign-in
//! session: signing out does not disconnect GitHub and disconnecting does not sign out. Its tokens are sealed with
//! DPAPI for this Windows user; where they cannot be sealed for real nothing is written and the authorization lasts
//! only as long as Cortex runs.

use std::path::PathBuf;
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::github::{
    AUTHORIZATION_UNREADABLE, GitHubAuthorization, GitHubTokenStore, VAULT_UNAVAILABLE, error,
};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::dpapi;
use crate::storage::{CORRUPT_RECORD, FileStorage, UNSUPPORTED_SCHEMA_VERSION};

/// Storage key of `github_integration.json`.
pub const GITHUB_INTEGRATION_RECORD: &str = "github_integration";
const SCHEMA_VERSION: u32 = 1;
/// What a value sealed without DPAPI starts with: it would be in the clear on disk.
const PLAIN_PREFIX: &str = "plain:";

/// The shape of the record. Strict, like every record that holds credentials.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredAuthorization {
    login: String,
    access_token: String,
    refresh_token: Option<String>,
    access_expires_at: Option<i64>,
    refresh_expires_at: Option<i64>,
}

pub struct FileGitHubTokenStore {
    dir: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
    storage: FileStorage,
}

impl FileGitHubTokenStore {
    /// The authorization kept in `dir` (the directory of the workspace history).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
            dir,
            filesystem,
        }
    }
}

impl GitHubTokenStore for FileGitHubTokenStore {
    /// The kept authorization, or `None`. A record that cannot be opened is an error and is left as it is;
    /// disconnecting or connecting again replaces it.
    fn load(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Option<GitHubAuthorization>, CortexError> {
        let fields = match self.storage.read_record(
            GITHUB_INTEGRATION_RECORD,
            SCHEMA_VERSION,
            correlation_id,
        ) {
            Ok(Some(fields)) => fields,
            Ok(None) => return Ok(None),
            Err(failure)
                if failure.code() == CORRUPT_RECORD
                    || failure.code() == UNSUPPORTED_SCHEMA_VERSION =>
            {
                return Err(error(AUTHORIZATION_UNREADABLE, correlation_id));
            }
            Err(failure) => return Err(failure),
        };
        // Deserialization errors may quote a value of the record, so none is kept.
        let stored: StoredAuthorization = serde_json::from_value(fields)
            .map_err(|_| error(AUTHORIZATION_UNREADABLE, correlation_id))?;
        let open = |sealed: &str| dpapi::unseal(sealed).ok().map(Secret::new);
        let refresh_token = match stored.refresh_token.as_deref() {
            Some(sealed) => {
                Some(open(sealed).ok_or_else(|| error(AUTHORIZATION_UNREADABLE, correlation_id))?)
            }
            None => None,
        };
        Ok(Some(GitHubAuthorization {
            login: stored.login,
            access_token: open(&stored.access_token)
                .ok_or_else(|| error(AUTHORIZATION_UNREADABLE, correlation_id))?,
            refresh_token,
            access_expires_at: stored.access_expires_at.map(Timestamp::from_unix_millis),
            refresh_expires_at: stored.refresh_expires_at.map(Timestamp::from_unix_millis),
        }))
    }

    fn save(
        &self,
        authorization: &GitHubAuthorization,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let seal = |secret: &Secret| match dpapi::seal(secret.expose()) {
            Ok(sealed) if !sealed.starts_with(PLAIN_PREFIX) => Ok(sealed),
            _ => Err(error(VAULT_UNAVAILABLE, correlation_id)),
        };
        let stored = StoredAuthorization {
            login: authorization.login.clone(),
            access_token: seal(&authorization.access_token)?,
            refresh_token: authorization
                .refresh_token
                .as_ref()
                .map(&seal)
                .transpose()?,
            access_expires_at: authorization
                .access_expires_at
                .map(Timestamp::as_unix_millis),
            refresh_expires_at: authorization
                .refresh_expires_at
                .map(Timestamp::as_unix_millis),
        };
        let fields = serde_json::to_value(&stored).map_err(|failure| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{GITHUB_INTEGRATION_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(failure)
        })?;
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.storage.write_record(
            GITHUB_INTEGRATION_RECORD,
            SCHEMA_VERSION,
            &fields,
            correlation_id,
        )
    }

    /// Removes the record; there being none is fine. Never touches a checkout, a project or the sign-in session.
    fn clear(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let file = self.storage.record_path(GITHUB_INTEGRATION_RECORD);
        match std::fs::remove_file(&file) {
            Ok(()) => Ok(()),
            Err(failure) if failure.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(failure) => Err(CortexError::new(
                "storage.remove_failed",
                ErrorCategory::Integration,
                format!("{} could not be removed", file.display()),
                correlation_id,
            )
            .with_cause(failure)
            .with_remediation(
                "Close other programs that may hold the file, then disconnect again.",
            )),
        }
    }
}

/// The store used when there is no data directory: it keeps nothing, so `save` refuses and the authorization held by
/// the service lasts only until Cortex closes.
#[derive(Default)]
pub struct MemoryGitHubTokenStore;

impl GitHubTokenStore for MemoryGitHubTokenStore {
    fn load(&self, _: &CorrelationId) -> Result<Option<GitHubAuthorization>, CortexError> {
        Ok(None)
    }

    fn save(
        &self,
        _: &GitHubAuthorization,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Err(error(VAULT_UNAVAILABLE, correlation_id))
    }

    fn clear(&self, _: &CorrelationId) -> Result<(), CortexError> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use crate::ids::UuidV7Ids;

    const ACCESS: &str = "ghu_ACCESS0123456789abcdefghij";
    const REFRESH: &str = "ghr_REFRESH0123456789abcdefghij";

    fn cid() -> CorrelationId {
        CorrelationId::generate(&UuidV7Ids)
    }

    fn store(dir: &std::path::Path) -> FileGitHubTokenStore {
        FileGitHubTokenStore::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    fn authorization() -> GitHubAuthorization {
        GitHubAuthorization {
            login: "octocat".to_owned(),
            access_token: Secret::new(ACCESS),
            refresh_token: Some(Secret::new(REFRESH)),
            access_expires_at: Some(Timestamp::from_unix_millis(1_900_000_000_000)),
            refresh_expires_at: Some(Timestamp::from_unix_millis(1_910_000_000_000)),
        }
    }

    #[test]
    fn nothing_is_kept_before_the_first_connection() {
        let dir = TempDir::new().unwrap();
        assert!(store(dir.path()).load(&cid()).unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_saved_authorization_comes_back_after_a_restart_and_its_tokens_are_sealed() {
        let dir = TempDir::new().unwrap();
        store(dir.path()).save(&authorization(), &cid()).unwrap();

        let loaded = store(dir.path()).load(&cid()).unwrap().unwrap();

        assert_eq!(loaded.login, "octocat");
        assert_eq!(loaded.access_token.expose(), ACCESS);
        assert_eq!(
            loaded.refresh_token.as_ref().map(Secret::expose),
            Some(REFRESH)
        );
        assert_eq!(loaded.access_expires_at, authorization().access_expires_at);
        let on_disk = fs::read_to_string(dir.path().join("github_integration.json")).unwrap();
        assert!(!on_disk.contains(ACCESS) && !on_disk.contains(REFRESH));
        assert!(!on_disk.contains("plain:"));
    }

    #[cfg(windows)]
    #[test]
    fn a_token_that_never_expires_has_no_refresh_token_to_seal() {
        let dir = TempDir::new().unwrap();
        let eternal = GitHubAuthorization {
            refresh_token: None,
            access_expires_at: None,
            refresh_expires_at: None,
            ..authorization()
        };
        store(dir.path()).save(&eternal, &cid()).unwrap();
        let loaded = store(dir.path()).load(&cid()).unwrap().unwrap();
        assert!(loaded.refresh_token.is_none() && loaded.access_expires_at.is_none());
    }

    #[cfg(not(windows))]
    #[test]
    fn an_authorization_that_cannot_be_sealed_is_not_written() {
        let dir = TempDir::new().unwrap();
        let failure = store(dir.path())
            .save(&authorization(), &cid())
            .unwrap_err();
        assert_eq!(failure.code(), VAULT_UNAVAILABLE);
        assert!(!dir.path().join("github_integration.json").exists());
    }

    #[test]
    fn disconnecting_removes_only_this_record_and_twice_is_fine() {
        let dir = TempDir::new().unwrap();
        let mine = dir.path().join("github_integration.json");
        let login = dir.path().join("identity_session.json");
        fs::write(&mine, "{}").unwrap();
        fs::write(&login, "{}").unwrap();

        store(dir.path()).clear(&cid()).unwrap();
        store(dir.path()).clear(&cid()).unwrap();

        assert!(!mine.exists());
        assert!(login.exists(), "the sign-in session is a different file");
        assert!(store(dir.path()).load(&cid()).unwrap().is_none());
    }

    #[test]
    fn a_record_that_cannot_be_opened_is_unreadable_and_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("github_integration.json");
        let unsealed = r#"{"schema_version":1,"login":"o","access_token":"not-sealed","refresh_token":null,"access_expires_at":null,"refresh_expires_at":null}"#;
        for broken in ["not json", r#"{"schema_version":1,"other":true}"#, unsealed] {
            fs::write(&file, broken).unwrap();

            let failure = store(dir.path()).load(&cid()).unwrap_err();

            assert_eq!(failure.code(), AUTHORIZATION_UNREADABLE, "{broken}");
            assert!(!failure.message().contains("not-sealed"));
            assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        }
    }

    /// Signing out and disconnecting are different things: each leaves the other's sealed file alone.
    #[cfg(windows)]
    #[test]
    fn the_sign_in_session_and_the_github_authorization_are_kept_and_cleared_apart() {
        use cortex_domain::identity::{Profile, Session, SessionStore};

        use crate::identity_store::FileSessionStore;

        let dir = TempDir::new().unwrap();
        let login = FileSessionStore::new(dir.path().to_path_buf(), Arc::new(LocalFilesystem));
        login
            .save(
                &Session {
                    access_token: Secret::new("login-access-token"),
                    refresh_token: Secret::new("login-refresh-token"),
                    expires_at: Timestamp::from_unix_millis(1_900_000_000_000),
                    profile: Profile {
                        user_id: "user-1".to_owned(),
                        display_name: None,
                        email: None,
                        identities: Vec::new(),
                        avatar_url: None,
                    },
                },
                &cid(),
            )
            .unwrap();
        store(dir.path()).save(&authorization(), &cid()).unwrap();

        login.clear(&cid()).unwrap();
        assert!(login.load(&cid()).unwrap().is_none());
        assert_eq!(
            store(dir.path()).load(&cid()).unwrap().unwrap().login,
            "octocat"
        );

        store(dir.path()).clear(&cid()).unwrap();
        assert!(store(dir.path()).load(&cid()).unwrap().is_none());
    }

    #[test]
    fn the_memory_store_refuses_to_keep_an_authorization() {
        let memory = MemoryGitHubTokenStore;
        let failure = memory.save(&authorization(), &cid()).unwrap_err();
        assert_eq!(failure.code(), VAULT_UNAVAILABLE);
        assert!(memory.load(&cid()).unwrap().is_none());
        memory.clear(&cid()).unwrap();
    }
}
