//! The desktop's per-user preferences (S13.1, ADR 0030): which in-app notices
//! it shows and which workspace it opens at start. They belong to the user,
//! not to a workspace, so they are kept as `preferences.json` beside the
//! workspace history in the default data directory (ADR 0017).

use std::fs;
use std::io;
use std::ops::RangeInclusive;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde::{Deserialize, Serialize};

use crate::config::CONFIG_RECORD;
use crate::ids::UuidV7Ids;
use crate::storage::{CORRUPT_RECORD, FileStorage};

/// Storage key of `preferences.json`.
pub const PREFERENCES_RECORD: &str = "preferences";
const SCHEMA_VERSION: u32 = 1;

/// The Agent card sizes the Settings page offers, in CSS pixels.
const CARD_WIDTH_RANGE: RangeInclusive<u32> = 280..=800;
const CARD_HEIGHT_RANGE: RangeInclusive<u32> = 220..=800;
const DEFAULT_CARD_WIDTH: u32 = 320;
const DEFAULT_CARD_HEIGHT: u32 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppPreferences {
    pub notify_task_completed: bool,
    pub notify_task_failed: bool,
    pub notify_approval_required: bool,
    /// The workspace the app opens at start; `None`: the default one.
    /// Saving it never switches the workspace that runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_workspace: Option<PathBuf>,
    /// The size of every Agent card. A file saved before cards were resizable keeps the defaults.
    #[serde(default = "default_card_width")]
    pub card_width: u32,
    #[serde(default = "default_card_height")]
    pub card_height: u32,
    /// Set by the first launch, which invites no feedback; a later launch may.
    #[serde(default)]
    pub has_completed_first_launch: bool,
    /// Set only once the beta backend confirmed a feedback entry; the reminder never returns after it.
    #[serde(default)]
    pub has_submitted_feedback: bool,
}

fn default_card_width() -> u32 {
    DEFAULT_CARD_WIDTH
}

fn default_card_height() -> u32 {
    DEFAULT_CARD_HEIGHT
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            notify_task_completed: true,
            notify_task_failed: true,
            notify_approval_required: true,
            default_workspace: None,
            card_width: DEFAULT_CARD_WIDTH,
            card_height: DEFAULT_CARD_HEIGHT,
            has_completed_first_launch: false,
            has_submitted_feedback: false,
        }
    }
}

impl AppPreferences {
    /// Keeps the card size inside the range the Settings page offers, so a size
    /// sent from outside the app never leaves the grid unusable.
    pub fn clamp_card_size(mut self) -> Self {
        self.card_width = within(self.card_width, &CARD_WIDTH_RANGE);
        self.card_height = within(self.card_height, &CARD_HEIGHT_RANGE);
        self
    }
}

fn within(value: u32, range: &RangeInclusive<u32>) -> u32 {
    value.clamp(*range.start(), *range.end())
}

pub struct PreferencesStore {
    dir: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
    storage: FileStorage,
    writer: Mutex<()>,
}

impl PreferencesStore {
    /// The preferences kept in `dir` (the default data directory).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
            dir,
            filesystem,
            writer: Mutex::new(()),
        }
    }

    /// The defaults until the first save; an unreadable file is an error.
    pub fn load(&self) -> Result<AppPreferences, CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        let Some(fields) =
            self.storage
                .read_record(PREFERENCES_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(AppPreferences::default());
        };
        serde_path_to_error::deserialize(fields).map_err(|error| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!(
                    "Record \"{PREFERENCES_RECORD}\" is not valid: {}: {}",
                    error.path(),
                    error.inner()
                ),
                correlation_id,
            )
            .with_remediation("Save the preferences again in Settings, or delete preferences.json.")
        })
    }

    /// Validates the default workspace, then saves.
    pub fn save(&self, preferences: &AppPreferences) -> Result<(), CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        if let Some(workspace) = &preferences.default_workspace {
            check_default_workspace(workspace, correlation_id)?;
        }
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        self.write_fields(preferences)
    }

    /// Asks once per launch whether this launch invites feedback, and records the first launch: the first one
    /// invites no one, a later one invites until feedback was submitted. The default workspace is not checked here,
    /// so a workspace moved since the last save never blocks it. A file that cannot be read is an error and is left
    /// as it is.
    pub fn feedback_invitation_due(&self) -> Result<bool, CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut preferences = self.load()?;
        if !preferences.has_completed_first_launch {
            preferences.has_completed_first_launch = true;
            self.write_fields(&preferences)?;
            return Ok(false);
        }
        Ok(!preferences.has_submitted_feedback)
    }

    /// Keeps a feedback entry the beta backend confirmed: the reminder never returns.
    pub fn record_feedback_submitted(&self) -> Result<(), CortexError> {
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let mut preferences = self.load()?;
        preferences.has_submitted_feedback = true;
        self.write_fields(&preferences)
    }

    fn write_fields(&self, preferences: &AppPreferences) -> Result<(), CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        let fields = serde_json::to_value(preferences).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{PREFERENCES_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.storage
            .write_record(PREFERENCES_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// A folder the app may open as its workspace at start: an absolute path,
/// and, when it exists, a folder that is empty or already a Cortex workspace.
pub fn check_default_workspace(
    path: &Path,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let refused = |message: String, remediation: &str| {
        Err(CortexError::new(
            "preferences.invalid_workspace",
            ErrorCategory::User,
            message,
            correlation_id,
        )
        .with_remediation(remediation))
    };
    if !path.is_absolute() {
        return refused(
            format!(
                "The default workspace must be an absolute path (got \"{}\")",
                path.display()
            ),
            "Write the full path of the folder, e.g. D:\\Cortex\\client-a.",
        );
    }
    match fs::read_dir(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) if path.exists() && !path.is_dir() => refused(
            format!("{} is a file, not a folder", path.display()),
            "Choose a folder.",
        ),
        Err(error) => Err(CortexError::new(
            "preferences.invalid_workspace",
            ErrorCategory::User,
            format!("Could not read the folder {}: {error}", path.display()),
            correlation_id,
        )
        .with_remediation("Check that you can read the folder.")),
        Ok(mut entries) => {
            if entries.next().is_none() || path.join(format!("{CONFIG_RECORD}.json")).is_file() {
                Ok(())
            } else {
                refused(
                    format!(
                        "{} is not empty and is not a Cortex workspace",
                        path.display()
                    ),
                    "Choose an empty folder, or one Cortex already uses as a workspace.",
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use cortex_domain::testing::SequentialIds;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("c"))
    }

    fn store(dir: &Path) -> PreferencesStore {
        PreferencesStore::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    #[test]
    fn the_defaults_show_every_notice_and_a_save_survives_a_restart() {
        let dir = TempDir::new().unwrap();
        assert_eq!(store(dir.path()).load().unwrap(), AppPreferences::default());

        let workspace = dir.path().join("client-a");
        let saved = AppPreferences {
            notify_task_completed: false,
            default_workspace: Some(workspace.clone()),
            ..AppPreferences::default()
        };
        store(dir.path()).save(&saved).unwrap();

        assert_eq!(store(dir.path()).load().unwrap(), saved);
        assert!(
            !workspace.exists(),
            "saving never creates nor opens the workspace"
        );
    }

    #[test]
    fn the_first_launch_invites_no_one_and_a_later_one_invites_until_feedback_is_sent() {
        let dir = TempDir::new().unwrap();
        assert!(!store(dir.path()).feedback_invitation_due().unwrap());
        assert!(store(dir.path()).load().unwrap().has_completed_first_launch);
        assert!(store(dir.path()).feedback_invitation_due().unwrap());
        // Nothing was submitted, so the next launch invites again.
        assert!(store(dir.path()).feedback_invitation_due().unwrap());
    }

    #[test]
    fn a_confirmed_submission_turns_the_invitation_off_for_good_across_restarts() {
        let dir = TempDir::new().unwrap();
        store(dir.path()).feedback_invitation_due().unwrap();
        store(dir.path()).record_feedback_submitted().unwrap();

        assert!(!store(dir.path()).feedback_invitation_due().unwrap());
        assert!(!store(dir.path()).feedback_invitation_due().unwrap());
        assert!(store(dir.path()).load().unwrap().has_submitted_feedback);
    }

    #[test]
    fn a_default_workspace_moved_since_the_save_does_not_block_the_reminder_state() {
        let dir = TempDir::new().unwrap();
        let workspace = dir.path().join("client-a");
        fs::create_dir(&workspace).unwrap();
        store(dir.path())
            .save(&AppPreferences {
                default_workspace: Some(workspace.clone()),
                ..AppPreferences::default()
            })
            .unwrap();
        fs::remove_dir(&workspace).unwrap();

        assert!(!store(dir.path()).feedback_invitation_due().unwrap());
        assert!(store(dir.path()).feedback_invitation_due().unwrap());
        store(dir.path()).record_feedback_submitted().unwrap();
        assert!(store(dir.path()).load().unwrap().has_submitted_feedback);
    }

    #[test]
    fn a_file_that_cannot_be_read_invites_no_one_and_is_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("preferences.json");
        let broken = r#"{"schema_version":1,"notify_task_completed":"yes"}"#;
        fs::write(&file, broken).unwrap();

        assert_eq!(
            store(dir.path())
                .feedback_invitation_due()
                .unwrap_err()
                .code(),
            CORRUPT_RECORD
        );
        assert_eq!(
            store(dir.path())
                .record_feedback_submitted()
                .unwrap_err()
                .code(),
            CORRUPT_RECORD
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
    }

    #[test]
    fn a_broken_file_is_an_error_not_a_silent_default() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("preferences.json"),
            r#"{"schema_version":1,"notify_task_completed":"yes"}"#,
        )
        .unwrap();

        assert_eq!(store(dir.path()).load().unwrap_err().code(), CORRUPT_RECORD);
    }

    #[test]
    fn a_file_saved_before_resizable_cards_keeps_the_default_card_size() {
        let dir = TempDir::new().unwrap();
        fs::write(
            dir.path().join("preferences.json"),
            r#"{"schema_version":1,"notify_task_completed":false,"notify_task_failed":true,"notify_approval_required":true}"#,
        )
        .unwrap();

        let loaded = store(dir.path()).load().unwrap();
        assert!(!loaded.notify_task_completed);
        assert_eq!(
            (loaded.card_width, loaded.card_height),
            (DEFAULT_CARD_WIDTH, DEFAULT_CARD_HEIGHT)
        );
    }

    #[test]
    fn a_card_size_outside_the_range_the_settings_offer_is_kept_inside_it() {
        let clamped = AppPreferences {
            card_width: 10,
            card_height: 5000,
            ..AppPreferences::default()
        }
        .clamp_card_size();

        assert_eq!((clamped.card_width, clamped.card_height), (280, 800));
        assert_eq!(
            AppPreferences::default().clamp_card_size(),
            AppPreferences::default()
        );
    }

    #[test]
    fn only_an_absolute_empty_or_cortex_folder_may_be_the_default_workspace() {
        let dir = TempDir::new().unwrap();
        let busy = dir.path().join("project");
        fs::create_dir(&busy).unwrap();
        fs::write(busy.join("main.rs"), "").unwrap();
        let file = dir.path().join("file.txt");
        fs::write(&file, "").unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("config.json"), "{}").unwrap();
        let empty = dir.path().join("empty");
        fs::create_dir(&empty).unwrap();

        for refused in [
            Path::new("relative\\folder"),
            busy.as_path(),
            file.as_path(),
        ] {
            let error = check_default_workspace(refused, &cid()).unwrap_err();
            assert_eq!(error.code(), "preferences.invalid_workspace", "{refused:?}");
        }
        for accepted in [workspace, empty, dir.path().join("new")] {
            check_default_workspace(&accepted, &cid()).unwrap();
        }
        let saved = AppPreferences {
            default_workspace: Some(busy),
            ..AppPreferences::default()
        };
        assert!(store(dir.path()).save(&saved).is_err());
        assert!(!dir.path().join("preferences.json").exists());
    }
}
