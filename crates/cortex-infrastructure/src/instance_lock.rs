use std::fs::{File, OpenOptions, TryLockError};
use std::path::Path;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;

const LOCK_FILE_NAME: &str = "cortex.lock";

/// Exclusive ownership of a data directory by one Cortex instance (invariant
/// I-L3, Plan §47.13). The lock is an OS file lock, so it disappears with the
/// process even after a crash; no stale lock file can block the next start.
pub struct InstanceLock {
    file: File,
}

impl InstanceLock {
    pub fn acquire(data_dir: &Path, correlation_id: &CorrelationId) -> Result<Self, CortexError> {
        let path = data_dir.join(LOCK_FILE_NAME);
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        // Without FILE_SHARE_DELETE the held file cannot be deleted or renamed;
        // otherwise a second instance could create a fresh file and lock it.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_SHARE_READ: u32 = 0x1;
            const FILE_SHARE_WRITE: u32 = 0x2;
            options.share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE);
        }
        let file = options
            .open(&path)
            .map_err(|error| lock_failed(&path, correlation_id).with_cause(error))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { file }),
            Err(TryLockError::WouldBlock) => Err(CortexError::new(
                "instance.already_running",
                ErrorCategory::User,
                format!(
                    "Another Cortex instance is already using the data directory {}",
                    data_dir.display()
                ),
                correlation_id,
            )
            .with_remediation(
                "Switch to the running Cortex window, or close it before starting a new one. \
                 To run a separate instance, set CORTEX_DATA_DIR to another directory.",
            )),
            Err(TryLockError::Error(error)) => {
                Err(lock_failed(&path, correlation_id).with_cause(error))
            }
        }
    }
}

impl Drop for InstanceLock {
    fn drop(&mut self) {
        // Closing the handle also releases the lock, but Windows may do so
        // lazily; unlocking first makes the directory available immediately.
        // A failed unlock changes nothing: the close that follows releases it.
        let _ = self.file.unlock();
    }
}

fn lock_failed(path: &Path, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "instance.lock_failed",
        ErrorCategory::Integration,
        format!("Could not lock {}", path.display()),
        correlation_id,
    )
    .with_remediation("Check that the Cortex data directory exists and is writable.")
}

#[cfg(test)]
mod tests {
    use cortex_domain::ports::IdPort;

    use super::*;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-lock".to_owned()
        }
    }

    #[test]
    fn refuses_a_second_owner_until_the_first_releases() {
        let data_dir = tempfile::tempdir().unwrap();
        let correlation_id = CorrelationId::generate(&FixedId);

        let first = InstanceLock::acquire(data_dir.path(), &correlation_id).unwrap();
        let error = InstanceLock::acquire(data_dir.path(), &correlation_id)
            .err()
            .expect("second owner is refused");
        assert_eq!(error.code(), "instance.already_running");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(
            error
                .message()
                .contains(&data_dir.path().display().to_string())
        );
        assert!(error.remediation().is_some());

        drop(first);
        InstanceLock::acquire(data_dir.path(), &correlation_id).expect("lock is free again");
    }

    #[cfg(windows)]
    #[test]
    fn the_held_lock_file_cannot_be_deleted_to_steal_ownership() {
        let data_dir = tempfile::tempdir().unwrap();
        let correlation_id = CorrelationId::generate(&FixedId);
        let _owner = InstanceLock::acquire(data_dir.path(), &correlation_id).unwrap();

        assert!(std::fs::remove_file(data_dir.path().join(LOCK_FILE_NAME)).is_err());
        let error = InstanceLock::acquire(data_dir.path(), &correlation_id)
            .err()
            .expect("second owner is still refused");
        assert_eq!(error.code(), "instance.already_running");
    }
}
