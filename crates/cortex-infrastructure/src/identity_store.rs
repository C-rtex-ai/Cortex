//! Where the Cortex account session is kept between runs (ADR 0038): `identity_session.json` beside the workspace
//! history, outside any workspace, so it survives switching workspaces. Its tokens are sealed with DPAPI for this
//! Windows user (SEC-002); where they cannot be sealed for real nothing is written, and the session lasts only as long
//! as Cortex runs.

use std::path::PathBuf;
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::{
    LinkedIdentity, Profile, Provider, Session, SessionStore, avatar_url_allowed,
};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;
use serde::{Deserialize, Serialize};

use crate::dpapi;
use crate::storage::{CORRUPT_RECORD, FileStorage, UNSUPPORTED_SCHEMA_VERSION};

/// Storage key of `identity_session.json`.
pub const IDENTITY_SESSION_RECORD: &str = "identity_session";
const SCHEMA_VERSION: u32 = 1;
/// What a value sealed without DPAPI starts with: it would be in the clear on disk.
const PLAIN_PREFIX: &str = "plain:";

pub const VAULT_UNAVAILABLE: &str = "auth.vault_unavailable";
pub const SESSION_UNREADABLE: &str = "auth.session_unreadable";
pub const NOT_SAVED: &str = "auth.not_saved";

/// The shape of the record. Strict, like every record that holds credentials.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredSession {
    access_token: String,
    refresh_token: String,
    expires_at: i64,
    profile: StoredProfile,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredProfile {
    user_id: String,
    display_name: Option<String>,
    email: Option<String>,
    identities: Vec<StoredIdentity>,
    /// Added after the first release: a record without it still loads (no picture).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    avatar_url: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredIdentity {
    identity_id: String,
    provider: String,
    email: Option<String>,
}

/// The session kept sealed in `identity_session.json` of a directory.
pub struct FileSessionStore {
    dir: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
    storage: FileStorage,
}

impl FileSessionStore {
    /// The session kept in `dir` (the directory of the workspace history).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
            dir,
            filesystem,
        }
    }
}

impl SessionStore for FileSessionStore {
    /// The kept session, or `None` when there is none. A record that cannot be opened is an error and is left as it
    /// is; signing in again replaces it.
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<Session>, CortexError> {
        let fields =
            match self
                .storage
                .read_record(IDENTITY_SESSION_RECORD, SCHEMA_VERSION, correlation_id)
            {
                Ok(Some(fields)) => fields,
                Ok(None) => return Ok(None),
                Err(error)
                    if error.code() == CORRUPT_RECORD
                        || error.code() == UNSUPPORTED_SCHEMA_VERSION =>
                {
                    return Err(unreadable(correlation_id));
                }
                Err(error) => return Err(error),
            };
        // Deserialization errors may quote a value of the record, so none is kept.
        let stored: StoredSession =
            serde_json::from_value(fields).map_err(|_| unreadable(correlation_id))?;
        into_session(stored)
            .ok_or_else(|| unreadable(correlation_id))
            .map(Some)
    }

    fn save(&self, session: &Session, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let seal = |secret: &Secret| match dpapi::seal(secret.expose()) {
            Ok(sealed) if !sealed.starts_with(PLAIN_PREFIX) => Ok(sealed),
            _ => Err(CortexError::new(
                VAULT_UNAVAILABLE,
                ErrorCategory::Integration,
                "The session cannot be sealed for this user, so it is not kept after Cortex closes",
                correlation_id,
            )),
        };
        let profile = &session.profile;
        let stored = StoredSession {
            access_token: seal(&session.access_token)?,
            refresh_token: seal(&session.refresh_token)?,
            expires_at: session.expires_at.as_unix_millis(),
            profile: StoredProfile {
                user_id: profile.user_id.clone(),
                display_name: profile.display_name.clone(),
                email: profile.email.clone(),
                identities: profile
                    .identities
                    .iter()
                    .map(|identity| StoredIdentity {
                        identity_id: identity.identity_id.clone(),
                        provider: identity.provider.as_str().to_owned(),
                        email: identity.email.clone(),
                    })
                    .collect(),
                avatar_url: profile.avatar_url.clone(),
            },
        };
        let fields = serde_json::to_value(&stored).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{IDENTITY_SESSION_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.storage.write_record(
            IDENTITY_SESSION_RECORD,
            SCHEMA_VERSION,
            &fields,
            correlation_id,
        )
    }

    /// Removes the record; there being none is fine.
    fn clear(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let file = self.storage.record_path(IDENTITY_SESSION_RECORD);
        match std::fs::remove_file(&file) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(CortexError::new(
                "storage.remove_failed",
                ErrorCategory::Integration,
                format!("{} could not be removed", file.display()),
                correlation_id,
            )
            .with_cause(error)
            .with_remediation("Close other programs that may hold the file, then sign out again.")),
        }
    }
}

/// The session of a record, or `None` when a token cannot be opened by this user or a field is not one Cortex wrote.
fn into_session(stored: StoredSession) -> Option<Session> {
    let open = |sealed: &str| dpapi::unseal(sealed).ok().map(Secret::new);
    let identities = stored
        .profile
        .identities
        .into_iter()
        .map(|identity| {
            Some(LinkedIdentity {
                identity_id: identity.identity_id,
                provider: Provider::parse(&identity.provider)?,
                email: identity.email,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Session {
        access_token: open(&stored.access_token)?,
        refresh_token: open(&stored.refresh_token)?,
        expires_at: Timestamp::from_unix_millis(stored.expires_at),
        profile: Profile {
            user_id: stored.profile.user_id,
            display_name: stored.profile.display_name,
            email: stored.profile.email,
            identities,
            // A record edited by hand cannot point the picture fetch elsewhere.
            avatar_url: stored
                .profile
                .avatar_url
                .filter(|url| avatar_url_allowed(url)),
        },
    })
}

fn unreadable(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        SESSION_UNREADABLE,
        ErrorCategory::Integration,
        "The saved Cortex account session cannot be read by this user",
        correlation_id,
    )
    .with_remediation("Sign in again.")
}

/// The store used when there is no data directory: it keeps nothing, so `save` refuses and the session held by the
/// account service lasts only until Cortex closes (`remembered: false`).
#[derive(Default)]
pub struct MemorySessionStore;

impl SessionStore for MemorySessionStore {
    fn load(&self, _correlation_id: &CorrelationId) -> Result<Option<Session>, CortexError> {
        Ok(None)
    }

    fn save(&self, _session: &Session, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Err(CortexError::new(
            NOT_SAVED,
            ErrorCategory::Integration,
            "The session cannot be kept: Cortex has no data directory.",
            correlation_id,
        ))
    }

    fn clear(&self, _correlation_id: &CorrelationId) -> Result<(), CortexError> {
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

    const ACCESS: &str = "eyJhbGciOiJIUzI1NiJ9.access-token-value.signature";
    const REFRESH: &str = "refresh-token-value-0123";

    fn cid() -> CorrelationId {
        CorrelationId::generate(&UuidV7Ids)
    }

    fn store(dir: &std::path::Path) -> FileSessionStore {
        FileSessionStore::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    fn session() -> Session {
        Session {
            access_token: Secret::new(ACCESS),
            refresh_token: Secret::new(REFRESH),
            expires_at: Timestamp::from_unix_millis(1_900_000_000_000),
            profile: Profile {
                user_id: "user-1".to_owned(),
                display_name: Some("Ada".to_owned()),
                email: Some("ada@example.com".to_owned()),
                identities: vec![LinkedIdentity {
                    identity_id: "i-1".to_owned(),
                    provider: Provider::GitHub,
                    email: None,
                }],
                avatar_url: Some("https://avatars.githubusercontent.com/u/1?v=4".to_owned()),
            },
        }
    }

    #[test]
    fn nothing_is_kept_before_the_first_sign_in() {
        let dir = TempDir::new().unwrap();
        assert!(store(dir.path()).load(&cid()).unwrap().is_none());
    }

    #[cfg(windows)]
    #[test]
    fn a_saved_session_comes_back_after_a_restart_and_its_tokens_are_sealed() {
        let dir = TempDir::new().unwrap();
        store(dir.path()).save(&session(), &cid()).unwrap();

        let loaded = store(dir.path()).load(&cid()).unwrap().unwrap();

        assert_eq!(loaded.access_token.expose(), ACCESS);
        assert_eq!(loaded.refresh_token.expose(), REFRESH);
        assert_eq!(loaded.expires_at, session().expires_at);
        assert_eq!(loaded.profile, session().profile);
        let on_disk = fs::read_to_string(dir.path().join("identity_session.json")).unwrap();
        assert!(!on_disk.contains(ACCESS) && !on_disk.contains(REFRESH));
        assert!(!on_disk.contains("plain:"));
    }

    #[cfg(not(windows))]
    #[test]
    fn a_session_that_cannot_be_sealed_is_not_written() {
        let dir = TempDir::new().unwrap();
        let error = store(dir.path()).save(&session(), &cid()).unwrap_err();
        assert_eq!(error.code(), VAULT_UNAVAILABLE);
        assert!(!dir.path().join("identity_session.json").exists());
    }

    #[test]
    fn clearing_removes_the_record_and_clearing_twice_is_fine() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("identity_session.json");
        fs::write(&file, "{}").unwrap();

        store(dir.path()).clear(&cid()).unwrap();
        store(dir.path()).clear(&cid()).unwrap();

        assert!(!file.exists());
        assert!(store(dir.path()).load(&cid()).unwrap().is_none());
    }

    #[test]
    fn a_record_that_cannot_be_opened_is_unreadable_and_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("identity_session.json");
        let unsealed = r#"{"schema_version":1,"access_token":"not-sealed","refresh_token":"not-sealed","expires_at":1,"profile":{"user_id":"u","display_name":null,"email":null,"identities":[]}}"#;
        for broken in ["not json", r#"{"schema_version":1,"other":true}"#, unsealed] {
            fs::write(&file, broken).unwrap();

            let error = store(dir.path()).load(&cid()).unwrap_err();

            assert_eq!(error.code(), SESSION_UNREADABLE, "{broken}");
            assert_eq!(error.remediation(), Some("Sign in again."));
            assert!(!error.message().contains("not-sealed"));
            assert_eq!(fs::read_to_string(&file).unwrap(), broken);
        }
    }

    /// A record written before profiles had a picture: exactly the shape of the first release.
    const FIRST_RELEASE_RECORD: &str = r#"{"schema_version":1,"access_token":"ACCESS","refresh_token":"REFRESH","expires_at":1900000000000,"profile":{"user_id":"user-1","display_name":"Ada","email":"ada@example.com","identities":[{"identity_id":"i-1","provider":"github","email":null}]}}"#;

    #[test]
    fn a_record_of_the_first_release_still_reads_without_a_picture() {
        let stored: StoredSession =
            serde_json::from_str(&FIRST_RELEASE_RECORD.replace(r#""schema_version":1,"#, ""))
                .unwrap();
        assert_eq!(stored.profile.avatar_url, None);
        assert_eq!(stored.profile.user_id, "user-1");
    }

    #[cfg(windows)]
    #[test]
    fn a_session_saved_by_the_first_release_loads_and_signs_in() {
        let dir = TempDir::new().unwrap();
        let record = FIRST_RELEASE_RECORD
            .replace("ACCESS", &dpapi::seal(ACCESS).unwrap())
            .replace("REFRESH", &dpapi::seal(REFRESH).unwrap());
        fs::write(dir.path().join("identity_session.json"), record).unwrap();

        let loaded = store(dir.path()).load(&cid()).unwrap().unwrap();

        assert_eq!(loaded.access_token.expose(), ACCESS);
        assert_eq!(loaded.refresh_token.expose(), REFRESH);
        assert_eq!(
            loaded.profile,
            Profile {
                avatar_url: None,
                ..session().profile
            }
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_picture_off_the_allowed_hosts_is_dropped_when_the_record_is_read() {
        let dir = TempDir::new().unwrap();
        let mut tampered = session();
        tampered.profile.avatar_url =
            Some("https://evil.com/?x=lh3.googleusercontent.com".to_owned());
        store(dir.path()).save(&tampered, &cid()).unwrap();

        let loaded = store(dir.path()).load(&cid()).unwrap().unwrap();

        assert_eq!(loaded.profile.avatar_url, None);
        assert_eq!(loaded.profile.user_id, "user-1");
    }

    #[test]
    fn the_memory_store_refuses_to_keep_a_session() {
        let memory = MemorySessionStore;

        let error = memory.save(&session(), &cid()).unwrap_err();

        assert_eq!(error.code(), NOT_SAVED);
        assert_eq!(error.category(), ErrorCategory::Integration);
        assert!(memory.load(&cid()).unwrap().is_none());
        memory.clear(&cid()).unwrap();
    }
}
