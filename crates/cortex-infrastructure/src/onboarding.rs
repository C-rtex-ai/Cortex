//! The progress of the getting-started guide (WIT-28): which of its three parts the person finished or skipped, and the
//! answers of the short interview. It belongs to the person, not to a workspace, so it is kept as `onboarding.json`
//! beside `preferences.json` in the default data directory (ADR 0017), like the beta access token.
//!
//! It is a record of its own and not a field of `preferences.json` on purpose: the Settings form saves the whole
//! preferences record, and an older Cortex rejects a preferences file with a field it does not know. Real preferences
//! (the notices) stay in `preferences.json`; this record holds only the progress and the answers.
//!
//! Nothing here is free text: every answer is one of a closed set of ids, checked on every change, so the record can
//! never hold a name, a path or a piece of code. A missing record means "not started" and reading never writes it, so
//! an install that already exists is left exactly as it is.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde::{Deserialize, Serialize};

use crate::ids::UuidV7Ids;
use crate::storage::{CORRUPT_RECORD, FileStorage};

/// Storage key of `onboarding.json`.
pub const ONBOARDING_RECORD: &str = "onboarding";
const SCHEMA_VERSION: u32 = 1;

/// The questions of the interview. The options are ids; the window owns their words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Question {
    /// Which agent CLIs the person uses (several may be picked).
    Tools,
    /// What kind of project they want to start with.
    ProjectKind,
    /// How they want to work with agents.
    WorkStyle,
}

impl Question {
    pub const ALL: [Question; 3] = [Question::Tools, Question::ProjectKind, Question::WorkStyle];

    /// The ids this question accepts, in the order the window lists them. The tool ids are the runtime ids Cortex
    /// ships; picking one declares a habit and never claims the CLI is installed.
    pub fn options(self) -> &'static [&'static str] {
        match self {
            Question::Tools => &["claude-code", "codex", "opencode", "other"],
            Question::ProjectKind => &["existing", "new", "exploring"],
            Question::WorkStyle => &["terminal", "console", "orchestrator"],
        }
    }

    /// Only the tools question takes several ids, and an empty selection is an answer there ("none of these yet").
    fn multiple(self) -> bool {
        self == Question::Tools
    }

    fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|question| question.id() == id)
    }

    fn id(self) -> &'static str {
        match self {
            Question::Tools => "tools",
            Question::ProjectKind => "project_kind",
            Question::WorkStyle => "work_style",
        }
    }
}

/// What the person did with a question. A question with no entry was never reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Answer {
    /// "Skip for now": nothing was said, and the question can be answered later.
    Skipped,
    /// A saved answer. For the tools question the list may be empty: that says "none of these", which is not a skip.
    Answered { values: Vec<String> },
}

/// The three parts of the guide, independent of one another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    Interview,
    Guide,
    Notifications,
}

impl Part {
    pub const ALL: [Part; 3] = [Part::Interview, Part::Guide, Part::Notifications];

    fn from_id(id: &str) -> Option<Self> {
        match id {
            "interview" => Some(Part::Interview),
            "guide" => Some(Part::Guide),
            "notifications" => Some(Part::Notifications),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartState {
    /// Not finished: never opened, or left halfway.
    Open,
    Done,
    /// "Skip for now": the person chose to leave it, and can come back.
    Skipped,
}

/// One step of the person through the guide. Every change is idempotent.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// Saves an answer. Rejected unless every value is one of the question's options.
    Answer {
        question: Question,
        values: Vec<String>,
    },
    /// "Skip for now". A saved answer is never replaced by a skip.
    SkipQuestion {
        question: Question,
    },
    FinishPart {
        part: Part,
    },
    SkipPart {
        part: Part,
    },
    ReopenPart {
        part: Part,
    },
    /// Skips every part that is still open and leaves the others as they are.
    SkipAll,
    /// Forgets everything. The way out of a record that cannot be read.
    Reset,
}

/// The progress and the answers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Onboarding {
    answers: BTreeMap<Question, Answer>,
    /// A part with no entry is open.
    parts: BTreeMap<Part, PartState>,
}

impl Onboarding {
    fn part(&self, part: Part) -> PartState {
        self.parts.get(&part).copied().unwrap_or(PartState::Open)
    }

    /// Something was answered, skipped or finished.
    pub fn started(&self) -> bool {
        !self.answers.is_empty() || self.parts.values().any(|state| *state != PartState::Open)
    }

    /// No part is open any more: each was finished or skipped.
    pub fn finished(&self) -> bool {
        Part::ALL
            .into_iter()
            .all(|part| self.part(part) != PartState::Open)
    }

    /// Applies `change`; `true` when it altered anything.
    fn apply(
        &mut self,
        change: &Change,
        correlation_id: &CorrelationId,
    ) -> Result<bool, CortexError> {
        let before = self.clone();
        match change {
            Change::Answer { question, values } => {
                let values = checked_values(*question, values, correlation_id)?;
                self.answers.insert(*question, Answer::Answered { values });
            }
            Change::SkipQuestion { question } => {
                if !matches!(self.answers.get(question), Some(Answer::Answered { .. })) {
                    self.answers.insert(*question, Answer::Skipped);
                }
            }
            Change::FinishPart { part } => self.set_part(*part, PartState::Done),
            Change::SkipPart { part } => self.set_part(*part, PartState::Skipped),
            Change::ReopenPart { part } => self.set_part(*part, PartState::Open),
            Change::SkipAll => {
                for part in Part::ALL {
                    if self.part(part) == PartState::Open {
                        self.set_part(part, PartState::Skipped);
                    }
                }
            }
            Change::Reset => *self = Self::default(),
        }
        Ok(*self != before)
    }

    fn set_part(&mut self, part: Part, state: PartState) {
        if state == PartState::Open {
            self.parts.remove(&part);
        } else {
            self.parts.insert(part, state);
        }
    }

    fn view(&self, remembered: bool) -> OnboardingView {
        OnboardingView {
            answers: self.answers.clone(),
            parts: Part::ALL
                .into_iter()
                .map(|part| (part, self.part(part)))
                .collect(),
            started: self.started(),
            finished: self.finished(),
            remembered,
        }
    }
}

/// The values of an answer, each one of the question's options, once, in the order the window lists them.
fn checked_values(
    question: Question,
    values: &[String],
    correlation_id: &CorrelationId,
) -> Result<Vec<String>, CortexError> {
    let refused = |message: String| {
        CortexError::new(
            "onboarding.invalid_answer",
            ErrorCategory::User,
            message,
            correlation_id,
        )
        .with_remediation("Pick one of the options the question offers.")
    };
    if let Some(unknown) = values
        .iter()
        .find(|value| !question.options().contains(&value.as_str()))
    {
        return Err(refused(format!(
            "\"{unknown}\" is not an option of the question \"{}\"",
            question.id()
        )));
    }
    let kept: Vec<String> = question
        .options()
        .iter()
        .filter(|option| values.iter().any(|value| value == **option))
        .map(|option| (*option).to_owned())
        .collect();
    if !question.multiple() && kept.len() != 1 {
        return Err(refused(format!(
            "The question \"{}\" takes exactly one option",
            question.id()
        )));
    }
    Ok(kept)
}

/// What the window reads: the answers, each part with its state, and whether the progress is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OnboardingView {
    /// Only the questions the person reached.
    pub answers: BTreeMap<Question, Answer>,
    /// Always the three parts.
    pub parts: BTreeMap<Part, PartState>,
    pub started: bool,
    pub finished: bool,
    /// The progress is saved on disk. `false` while `CORTEX_DATA_DIR` pins the workspace: it lasts until Cortex
    /// closes, so the window does not offer to resume it.
    pub remembered: bool,
}

/// The record as it lies on disk. Reading is lenient where a newer or older Cortex may differ (a key it does not
/// know is ignored) and strict where the shape is wrong (that is a corrupt record).
#[derive(Deserialize)]
struct Fields {
    #[serde(default)]
    answers: BTreeMap<String, Answer>,
    #[serde(default)]
    parts: BTreeMap<String, PartState>,
}

#[derive(Serialize)]
struct StoredFields<'a> {
    answers: &'a BTreeMap<Question, Answer>,
    parts: &'a BTreeMap<Part, PartState>,
}

enum Backend {
    Disk {
        dir: PathBuf,
        filesystem: Arc<dyn FilesystemPort>,
        storage: FileStorage,
    },
    /// No data directory to keep it in: the progress lasts until Cortex closes.
    Memory(Mutex<Onboarding>),
}

pub struct OnboardingStore {
    backend: Backend,
    /// Held through a whole read-change-write.
    writer: Mutex<()>,
}

impl OnboardingStore {
    /// The progress kept in `dir` (the default data directory).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            backend: Backend::Disk {
                storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
                dir,
                filesystem,
            },
            writer: Mutex::new(()),
        }
    }

    /// A store that keeps nothing on disk, for a run whose data directory is pinned.
    pub fn volatile() -> Self {
        Self {
            backend: Backend::Memory(Mutex::new(Onboarding::default())),
            writer: Mutex::new(()),
        }
    }

    pub fn remembered(&self) -> bool {
        matches!(self.backend, Backend::Disk { .. })
    }

    /// The progress. Nothing saved yet is "not started". A record that cannot be read is an error and is left as it
    /// is: [`Change::Reset`] replaces it.
    pub fn load(&self) -> Result<OnboardingView, CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        Ok(self.read(correlation_id)?.view(self.remembered()))
    }

    /// Applies `change` and keeps the result. Nothing is written when it changes nothing, and nothing changes when
    /// the write fails, so the window can offer the same step again.
    pub fn update(&self, change: &Change) -> Result<OnboardingView, CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        let _writer = self.writer.lock().unwrap_or_else(PoisonError::into_inner);
        let reset = *change == Change::Reset;
        let mut current = if reset {
            // Whatever is there, even what cannot be read, is replaced on purpose.
            Onboarding::default()
        } else {
            self.read(correlation_id)?
        };
        if current.apply(change, correlation_id)? || reset {
            self.write(&current, correlation_id)?;
        }
        Ok(current.view(self.remembered()))
    }

    fn read(&self, correlation_id: &CorrelationId) -> Result<Onboarding, CortexError> {
        let storage = match &self.backend {
            Backend::Memory(held) => {
                return Ok(held.lock().unwrap_or_else(PoisonError::into_inner).clone());
            }
            Backend::Disk { storage, .. } => storage,
        };
        let Some(fields) =
            storage.read_record(ONBOARDING_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(Onboarding::default());
        };
        let fields: Fields = serde_path_to_error::deserialize(fields).map_err(|error| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!(
                    "Record \"{ONBOARDING_RECORD}\" is not valid: {}: {}",
                    error.path(),
                    error.inner()
                ),
                correlation_id,
            )
            .with_remediation("Start the getting-started guide over, or delete onboarding.json.")
        })?;
        Ok(Onboarding {
            // An id this version does not know (a newer Cortex wrote it) is left out, not an error.
            answers: fields
                .answers
                .into_iter()
                .filter_map(|(id, answer)| {
                    let question = Question::from_id(&id)?;
                    known(question, &answer).then_some((question, answer))
                })
                .collect(),
            parts: fields
                .parts
                .into_iter()
                .filter_map(|(id, state)| {
                    let part = Part::from_id(&id)?;
                    (state != PartState::Open).then_some((part, state))
                })
                .collect(),
        })
    }

    fn write(
        &self,
        onboarding: &Onboarding,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        match &self.backend {
            Backend::Memory(held) => {
                *held.lock().unwrap_or_else(PoisonError::into_inner) = onboarding.clone();
                Ok(())
            }
            Backend::Disk {
                dir,
                filesystem,
                storage,
            } => {
                let fields = serde_json::to_value(StoredFields {
                    answers: &onboarding.answers,
                    parts: &onboarding.parts,
                })
                .map_err(|error| {
                    CortexError::new(
                        "storage.serialize_failed",
                        ErrorCategory::Internal,
                        format!("Record \"{ONBOARDING_RECORD}\" could not be serialized"),
                        correlation_id,
                    )
                    .with_cause(error)
                })?;
                filesystem.create_dir_all(dir, correlation_id)?;
                storage.write_record(ONBOARDING_RECORD, SCHEMA_VERSION, &fields, correlation_id)
            }
        }
    }
}

/// Whether an answer read from disk still makes sense in this version.
fn known(question: Question, answer: &Answer) -> bool {
    match answer {
        Answer::Skipped => true,
        Answer::Answered { values } => {
            values
                .iter()
                .all(|value| question.options().contains(&value.as_str()))
                && (question.multiple() || values.len() == 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::{Value, json};
    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use crate::storage::UNSUPPORTED_SCHEMA_VERSION;

    fn store(dir: &Path) -> OnboardingStore {
        OnboardingStore::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    fn file(dir: &Path) -> PathBuf {
        dir.join("onboarding.json")
    }

    fn answer(question: Question, values: &[&str]) -> Change {
        Change::Answer {
            question,
            values: values.iter().map(|value| (*value).to_owned()).collect(),
        }
    }

    fn on_disk(dir: &Path) -> Value {
        serde_json::from_str(&fs::read_to_string(file(dir)).unwrap()).unwrap()
    }

    #[test]
    fn a_fresh_install_is_not_started_and_reading_writes_nothing() {
        let dir = TempDir::new().unwrap();
        let view = store(dir.path()).load().unwrap();

        assert!(!view.started && !view.finished && view.remembered);
        assert!(view.answers.is_empty());
        assert_eq!(view.parts.len(), 3);
        assert!(view.parts.values().all(|state| *state == PartState::Open));
        assert!(
            !file(dir.path()).exists(),
            "reading never creates the record"
        );
    }

    #[test]
    fn answers_and_finished_parts_survive_a_restart() {
        let dir = TempDir::new().unwrap();
        store(dir.path())
            .update(&answer(Question::Tools, &["codex", "claude-code"]))
            .unwrap();
        store(dir.path())
            .update(&Change::SkipQuestion {
                question: Question::ProjectKind,
            })
            .unwrap();
        store(dir.path())
            .update(&Change::FinishPart {
                part: Part::Interview,
            })
            .unwrap();

        // A new store over the same directory is a restart of the app.
        let view = store(dir.path()).load().unwrap();
        assert_eq!(
            view.answers[&Question::Tools],
            Answer::Answered {
                values: vec!["claude-code".into(), "codex".into()]
            },
            "values come back once, in the order the window lists them"
        );
        assert_eq!(view.answers[&Question::ProjectKind], Answer::Skipped);
        assert!(!view.answers.contains_key(&Question::WorkStyle));
        assert_eq!(view.parts[&Part::Interview], PartState::Done);
        assert_eq!(view.parts[&Part::Guide], PartState::Open);
        assert!(view.started && !view.finished);
        assert_eq!(
            on_disk(dir.path()),
            json!({
                "schema_version": 1,
                "answers": {
                    "tools": {"state": "answered", "values": ["claude-code", "codex"]},
                    "project_kind": {"state": "skipped"},
                },
                "parts": {"interview": "done"},
            })
        );
    }

    #[test]
    fn skipping_is_not_the_same_as_saving_an_empty_answer() {
        let dir = TempDir::new().unwrap();
        store(dir.path())
            .update(&Change::SkipQuestion {
                question: Question::Tools,
            })
            .unwrap();
        let skipped = store(dir.path()).load().unwrap().answers[&Question::Tools].clone();

        store(dir.path())
            .update(&answer(Question::Tools, &[]))
            .unwrap();
        let none = store(dir.path()).load().unwrap().answers[&Question::Tools].clone();

        assert_eq!(skipped, Answer::Skipped);
        assert_eq!(none, Answer::Answered { values: vec![] });
        assert_ne!(skipped, none);
    }

    #[test]
    fn a_skip_never_replaces_a_saved_answer_and_a_later_answer_replaces_a_skip() {
        let dir = TempDir::new().unwrap();
        let skip = Change::SkipQuestion {
            question: Question::WorkStyle,
        };
        store(dir.path()).update(&skip).unwrap();
        store(dir.path())
            .update(&answer(Question::WorkStyle, &["terminal"]))
            .unwrap();
        let after_skip = store(dir.path()).update(&skip).unwrap();

        assert_eq!(
            after_skip.answers[&Question::WorkStyle],
            Answer::Answered {
                values: vec!["terminal".into()]
            }
        );
    }

    #[test]
    fn only_the_options_of_a_question_are_accepted_and_nothing_is_written_otherwise() {
        let dir = TempDir::new().unwrap();
        let rejected = [
            answer(Question::Tools, &["notepad"]),
            answer(Question::ProjectKind, &[]),
            answer(Question::ProjectKind, &["new", "existing"]),
            answer(Question::WorkStyle, &["C:\\Users\\someone\\code"]),
            answer(Question::WorkStyle, &["Terminal"]),
        ];
        for change in &rejected {
            let error = store(dir.path()).update(change).unwrap_err();
            assert_eq!(error.code(), "onboarding.invalid_answer", "{change:?}");
        }
        assert!(!file(dir.path()).exists());
    }

    #[test]
    fn every_change_is_idempotent_and_a_repeat_writes_nothing() {
        let dir = TempDir::new().unwrap();
        let changes = [
            answer(Question::ProjectKind, &["new"]),
            Change::SkipQuestion {
                question: Question::Tools,
            },
            Change::SkipPart { part: Part::Guide },
            Change::FinishPart {
                part: Part::Interview,
            },
        ];
        for change in &changes {
            let first = store(dir.path()).update(change).unwrap();
            let bytes = fs::read(file(dir.path())).unwrap();
            let second = store(dir.path()).update(change).unwrap();
            assert_eq!(first, second, "{change:?}");
            assert_eq!(bytes, fs::read(file(dir.path())).unwrap(), "{change:?}");
        }
        // Reopening what is open, and skipping everything twice, are no-ops too.
        let reopened = store(dir.path())
            .update(&Change::ReopenPart {
                part: Part::Notifications,
            })
            .unwrap();
        assert_eq!(reopened.parts[&Part::Notifications], PartState::Open);
    }

    #[test]
    fn skip_all_closes_only_what_is_open_and_keeps_every_answer() {
        let dir = TempDir::new().unwrap();
        store(dir.path())
            .update(&answer(Question::WorkStyle, &["orchestrator"]))
            .unwrap();
        store(dir.path())
            .update(&Change::FinishPart { part: Part::Guide })
            .unwrap();
        let view = store(dir.path()).update(&Change::SkipAll).unwrap();

        assert_eq!(view.parts[&Part::Interview], PartState::Skipped);
        assert_eq!(view.parts[&Part::Guide], PartState::Done);
        assert_eq!(view.parts[&Part::Notifications], PartState::Skipped);
        assert!(view.finished);
        assert!(view.answers.contains_key(&Question::WorkStyle));

        // A skipped part can be taken up again.
        let reopened = store(dir.path())
            .update(&Change::ReopenPart {
                part: Part::Interview,
            })
            .unwrap();
        assert_eq!(reopened.parts[&Part::Interview], PartState::Open);
        assert!(!reopened.finished);
    }

    #[test]
    fn a_record_without_parts_or_with_keys_this_version_does_not_know_still_loads() {
        let dir = TempDir::new().unwrap();
        fs::write(
            file(dir.path()),
            r#"{"schema_version":1,
                "answers":{"tools":{"state":"answered","values":["codex","vim"]},
                           "project_kind":{"state":"answered","values":["new"]},
                           "favourite_colour":{"state":"skipped"}},
                "parts":{"interview":"done","tour":"done"},
                "something_newer":true}"#,
        )
        .unwrap();

        let view = store(dir.path()).load().unwrap();
        // An answer with an id this version lacks is left out; the rest is kept.
        assert!(!view.answers.contains_key(&Question::Tools));
        assert_eq!(
            view.answers[&Question::ProjectKind],
            Answer::Answered {
                values: vec!["new".into()]
            }
        );
        assert_eq!(view.parts[&Part::Interview], PartState::Done);
        assert_eq!(view.parts.len(), 3);

        fs::write(file(dir.path()), r#"{"schema_version":1}"#).unwrap();
        let bare = store(dir.path()).load().unwrap();
        assert!(
            !bare.started,
            "a record with no fields is a record not started"
        );
    }

    #[test]
    fn an_install_that_already_has_preferences_keeps_them_byte_for_byte() {
        let dir = TempDir::new().unwrap();
        let preferences = r#"{"schema_version":1,"notify_task_completed":false,"notify_task_failed":true,"notify_approval_required":true}"#;
        fs::write(dir.path().join("preferences.json"), preferences).unwrap();

        let loaded = store(dir.path()).load().unwrap();
        assert!(!loaded.started, "an existing install is simply not started");
        store(dir.path())
            .update(&answer(Question::ProjectKind, &["existing"]))
            .unwrap();
        store(dir.path()).update(&Change::SkipAll).unwrap();

        assert_eq!(
            fs::read_to_string(dir.path().join("preferences.json")).unwrap(),
            preferences
        );
        assert!(file(dir.path()).exists());
    }

    #[test]
    fn a_record_that_cannot_be_read_is_an_error_left_alone_until_the_person_starts_over() {
        let dir = TempDir::new().unwrap();
        let broken = r#"{"schema_version":1,"answers":"yes"}"#;
        fs::write(file(dir.path()), broken).unwrap();

        assert_eq!(store(dir.path()).load().unwrap_err().code(), CORRUPT_RECORD);
        let error = store(dir.path())
            .update(&Change::SkipPart { part: Part::Guide })
            .unwrap_err();
        assert_eq!(error.code(), CORRUPT_RECORD);
        assert_eq!(fs::read_to_string(file(dir.path())).unwrap(), broken);

        let fresh = store(dir.path()).update(&Change::Reset).unwrap();
        assert!(!fresh.started);
        assert!(store(dir.path()).load().is_ok());
        assert_eq!(on_disk(dir.path())["schema_version"], 1);
    }

    #[test]
    fn a_record_of_another_version_is_never_overwritten_by_a_change() {
        let dir = TempDir::new().unwrap();
        let newer = r#"{"schema_version":2,"answers":{}}"#;
        fs::write(file(dir.path()), newer).unwrap();

        let error = store(dir.path()).load().unwrap_err();
        assert_eq!(error.code(), UNSUPPORTED_SCHEMA_VERSION);
        assert!(
            store(dir.path())
                .update(&Change::SkipPart { part: Part::Guide })
                .is_err()
        );
        assert_eq!(fs::read_to_string(file(dir.path())).unwrap(), newer);
    }

    /// The real disk, except that it refuses to write while `failing` is set.
    struct FlakyDisk {
        disk: LocalFilesystem,
        failing: AtomicBool,
    }

    impl FilesystemPort for FlakyDisk {
        fn create_dir_all(&self, path: &Path, cid: &CorrelationId) -> Result<(), CortexError> {
            self.disk.create_dir_all(path, cid)
        }

        fn is_directory(&self, path: &Path, cid: &CorrelationId) -> Result<bool, CortexError> {
            self.disk.is_directory(path, cid)
        }

        fn read_file(
            &self,
            path: &Path,
            cid: &CorrelationId,
        ) -> Result<Option<Vec<u8>>, CortexError> {
            self.disk.read_file(path, cid)
        }

        fn write_file_atomic(
            &self,
            path: &Path,
            contents: &[u8],
            cid: &CorrelationId,
        ) -> Result<(), CortexError> {
            if self.failing.load(Ordering::SeqCst) {
                return Err(CortexError::new(
                    "storage.write_failed",
                    ErrorCategory::Integration,
                    "The disk refused the write",
                    cid,
                ));
            }
            self.disk.write_file_atomic(path, contents, cid)
        }
    }

    #[test]
    fn a_failed_write_is_an_error_that_leaves_the_saved_progress_alone_and_can_be_tried_again() {
        let dir = TempDir::new().unwrap();
        let disk = Arc::new(FlakyDisk {
            disk: LocalFilesystem,
            failing: AtomicBool::new(false),
        });
        let store = OnboardingStore::new(dir.path().to_path_buf(), disk.clone());
        let saved = store
            .update(&answer(Question::ProjectKind, &["new"]))
            .unwrap();
        let bytes = fs::read(file(dir.path())).unwrap();

        disk.failing.store(true, Ordering::SeqCst);
        let error = store
            .update(&Change::SkipPart { part: Part::Guide })
            .unwrap_err();
        assert_eq!(error.code(), "storage.write_failed");
        assert_eq!(
            store.load().unwrap(),
            saved,
            "the failed step left no trace"
        );
        assert_eq!(fs::read(file(dir.path())).unwrap(), bytes);

        // The disk recovers and the very same step goes through.
        disk.failing.store(false, Ordering::SeqCst);
        let retried = store
            .update(&Change::SkipPart { part: Part::Guide })
            .unwrap();
        assert_eq!(retried.parts[&Part::Guide], PartState::Skipped);
        assert_eq!(store.load().unwrap(), retried);
    }

    #[test]
    fn without_a_data_directory_the_progress_lasts_only_in_memory_and_says_so() {
        let memory = OnboardingStore::volatile();
        assert!(!memory.remembered());
        let view = memory
            .update(&answer(Question::WorkStyle, &["console"]))
            .unwrap();

        assert!(!view.remembered && view.started);
        assert_eq!(memory.load().unwrap(), view);
        assert!(!OnboardingStore::volatile().load().unwrap().started);
    }

    #[test]
    fn the_view_has_the_shape_the_window_reads() {
        let dir = TempDir::new().unwrap();
        let store = store(dir.path());
        store.update(&answer(Question::Tools, &[])).unwrap();
        store
            .update(&Change::SkipQuestion {
                question: Question::WorkStyle,
            })
            .unwrap();
        let view = store
            .update(&Change::SkipPart { part: Part::Guide })
            .unwrap();

        assert_eq!(
            serde_json::to_value(&view).unwrap(),
            json!({
                "answers": {
                    "tools": {"state": "answered", "values": []},
                    "work_style": {"state": "skipped"},
                },
                "parts": {"interview": "open", "guide": "skipped", "notifications": "open"},
                "started": true,
                "finished": false,
                "remembered": true,
            })
        );
    }

    #[test]
    fn the_changes_the_window_sends_are_read_by_their_kind() {
        let read = |value: Value| serde_json::from_value::<Change>(value);
        assert_eq!(
            read(json!({"kind": "answer", "question": "tools", "values": ["codex"]})).unwrap(),
            answer(Question::Tools, &["codex"])
        );
        assert_eq!(
            read(json!({"kind": "skip_question", "question": "work_style"})).unwrap(),
            Change::SkipQuestion {
                question: Question::WorkStyle
            }
        );
        assert_eq!(
            read(json!({"kind": "skip_part", "part": "notifications"})).unwrap(),
            Change::SkipPart {
                part: Part::Notifications
            }
        );
        assert_eq!(read(json!({"kind": "skip_all"})).unwrap(), Change::SkipAll);
        assert_eq!(read(json!({"kind": "reset"})).unwrap(), Change::Reset);
        assert!(read(json!({"kind": "answer", "question": "colour", "values": []})).is_err());
    }

    /// The window keeps the words of these ids in `onboarding/model.ts`; this pins the ids both sides share.
    #[test]
    fn the_vocabulary_is_closed() {
        assert_eq!(
            Question::Tools.options(),
            ["claude-code", "codex", "opencode", "other"]
        );
        assert_eq!(
            Question::ProjectKind.options(),
            ["existing", "new", "exploring"]
        );
        assert_eq!(
            Question::WorkStyle.options(),
            ["terminal", "console", "orchestrator"]
        );
    }
}
