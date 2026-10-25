//! Verification of a Task's completion by evidence (ADR 0020, D-02). A turn
//! that ends well is not a completed Task: the project's configured command
//! must pass, or a person must approve. This module holds the values of that
//! contract; the Orchestrator owns the transitions, the Application runs the
//! command, and the infrastructure resolves it.

use serde::{Deserialize, Serialize};

use crate::ids::{ExecutionId, ObjectiveId, ProcessId, TaskId};
use crate::redaction;
use crate::task::{Cause, ResultText};
use crate::time::Timestamp;

/// The most elements of a verification command (the executable included).
pub const MAX_COMMAND_ELEMENTS: usize = 32;
/// The most extra variable names a project may let through.
pub const MAX_ENV_ALLOW: usize = 32;
/// The bounds of `timeout_secs`, both included.
pub const TIMEOUT_SECS_RANGE: (u32, u32) = (1, 3600);
pub const DEFAULT_TIMEOUT_SECS: u32 = 600;
/// Bytes of each stream kept in the attempt (cut on a character boundary).
pub const MAX_PERSISTED_TAIL_BYTES: usize = 4 * 1024;
/// Bytes of each stream the next attempt's input repeats.
pub const MAX_FEEDBACK_TAIL_BYTES: usize = 1024;
/// The longest note a person may attach to a decision.
pub const MAX_NOTE_CHARS: usize = 1000;

/// Characters no argument may carry: with them `cmd.exe` would expand a
/// variable, redirect, chain or group (ADR 0020, Decisão 3). Refused for
/// every command, so validation does not depend on what `PATH` resolves to.
pub const UNSAFE_ARGUMENT_CHARS: [char; 10] = ['"', '%', '!', '^', '&', '|', '<', '>', '(', ')'];

/// Parts of a variable name that make it look like a secret.
const SECRET_NAME_MARKERS: [&str; 8] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

/// Whether `name` looks like the name of a secret.
pub fn is_secret_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    SECRET_NAME_MARKERS
        .iter()
        .any(|marker| upper.contains(marker))
}

/// A project's verification (the `verification.projects.<id>` entry of the
/// configuration): the command whose exit code proves the work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationSpec {
    /// argv: the executable, then its arguments. Never a shell string.
    pub command: Vec<String>,
    pub expected_exit_code: i32,
    pub timeout_secs: u32,
    /// Variables of the Cortex environment passed on besides the allow-list.
    pub env_allow: Vec<String>,
}

/// What is wrong with a spec: the field (relative to the entry) and why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpecProblem {
    pub field: String,
    pub reason: String,
}

impl VerificationSpec {
    /// The first rule the spec breaks, if any (ADR 0020, Decisão 1).
    pub fn problem(&self) -> Option<SpecProblem> {
        let problem = |field: String, reason: &str| {
            Some(SpecProblem {
                field,
                reason: reason.to_owned(),
            })
        };
        if self.command.is_empty() || self.command.len() > MAX_COMMAND_ELEMENTS {
            return problem(
                "command".to_owned(),
                &format!("must have 1 to {MAX_COMMAND_ELEMENTS} elements"),
            );
        }
        for (index, element) in self.command.iter().enumerate() {
            let field = format!("command[{index}]");
            if element.trim().is_empty() {
                return problem(field, "must not be empty");
            }
            if element.chars().any(char::is_control) {
                return problem(field, "must not have control characters");
            }
            if index == 0 {
                // The executable is quoted where it is used; only what would
                // still expand inside quotes is refused.
                if element.contains(['"', '%']) {
                    return problem(field, "must not contain `\"` or `%`");
                }
                continue;
            }
            if element.contains(UNSAFE_ARGUMENT_CHARS) {
                return problem(
                    field,
                    "must not contain any of \" % ! ^ & | < > ( ); put such a command in a script of the project",
                );
            }
            if redaction::looks_secret(element) {
                return problem(
                    field,
                    "looks like a secret; arguments are shown in the Processes view, so pass no secret on the command line",
                );
            }
        }
        let (min, max) = TIMEOUT_SECS_RANGE;
        if self.timeout_secs < min || self.timeout_secs > max {
            return problem(
                "timeout_secs".to_owned(),
                &format!("must be between {min} and {max}"),
            );
        }
        if self.env_allow.len() > MAX_ENV_ALLOW {
            return problem(
                "env_allow".to_owned(),
                &format!("may name at most {MAX_ENV_ALLOW} variables"),
            );
        }
        for (index, name) in self.env_allow.iter().enumerate() {
            let field = format!("env_allow[{index}]");
            let valid = !name.is_empty()
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '(' | ')' | '.'));
            if !valid {
                return problem(field, "must be a variable name (letters, digits, `_`)");
            }
            if is_secret_name(name) {
                return problem(
                    field,
                    "looks like the name of a secret; secrets never reach the verification",
                );
            }
            if name.to_ascii_uppercase().starts_with("CORTEX_") {
                return problem(field, "names a variable of Cortex itself");
            }
        }
        None
    }
}

/// Where a verification is (ADR 0020 §6). Only the Orchestrator writes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VerificationStatus {
    /// Recorded at the end of the turn; no process yet.
    Pending,
    /// The Verifier took it and launches or runs the command.
    Running,
    Passed,
    Failed,
    TimedOut,
    /// The command could not run (not found, refused, not launched).
    NotRun,
    /// The attempt was cancelled: by the user, a stop of its Agent or the
    /// shutdown.
    Cancelled,
    /// The attempt ended because its Agent crashed, failed or was lost.
    Aborted,
    /// Cortex restarted while it ran.
    Interrupted,
    /// The project has no verification: nothing ran.
    NotConfigured,
}

impl VerificationStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "PENDING",
            Self::Running => "RUNNING",
            Self::Passed => "PASSED",
            Self::Failed => "FAILED",
            Self::TimedOut => "TIMED_OUT",
            Self::NotRun => "NOT_RUN",
            Self::Cancelled => "CANCELLED",
            Self::Aborted => "ABORTED",
            Self::Interrupted => "INTERRUPTED",
            Self::NotConfigured => "NOT_CONFIGURED",
        }
    }

    /// Still to end: `PENDING` or `RUNNING`.
    pub fn is_open(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }

    /// An end the command itself produced (the Verifier records only these).
    pub fn is_natural_end(self) -> bool {
        matches!(
            self,
            Self::Passed | Self::Failed | Self::TimedOut | Self::NotRun
        )
    }
}

/// The spec a verification ran, kept with it, and its fingerprint (the
/// SHA-256 of its canonical JSON), so every result names its check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpecSnapshot {
    pub command: Vec<String>,
    pub expected_exit_code: i32,
    pub timeout_secs: u32,
    pub env_allow: Vec<String>,
    pub fingerprint: String,
}

impl SpecSnapshot {
    /// The command as one line, for people.
    pub fn display(&self) -> String {
        self.command.join(" ")
    }
}

/// The end of one output stream, redacted and bounded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputTail {
    pub text: String,
    /// Something before `text` was dropped.
    pub truncated: bool,
    /// Every byte the stream produced, kept or not.
    pub total_bytes: u64,
}

impl OutputTail {
    /// The last `max_bytes` of `text`, cut on a character boundary.
    pub fn tail_of(text: &str, max_bytes: usize) -> &str {
        if text.len() <= max_bytes {
            return text;
        }
        let mut start = text.len() - max_bytes;
        while !text.is_char_boundary(start) {
            start += 1;
        }
        &text[start..]
    }
}

/// The verification of one attempt, inside the attempt (`objectives.json`
/// v2). Absent values are `null`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerificationRecord {
    pub status: VerificationStatus,
    #[serde(default)]
    pub spec: Option<SpecSnapshot>,
    /// The turn's final text: the Task's result if the check passes or a
    /// person approves.
    #[serde(default)]
    pub candidate_result: Option<ResultText>,
    #[serde(default)]
    pub started_at: Option<Timestamp>,
    #[serde(default)]
    pub finished_at: Option<Timestamp>,
    /// Measured on a monotonic clock; `null` when it never ran (I15).
    #[serde(default)]
    pub duration_ms: Option<u64>,
    /// `null` when Cortex ended the command or the OS reported none.
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub process_id: Option<ProcessId>,
    #[serde(default)]
    pub stdout: Option<OutputTail>,
    #[serde(default)]
    pub stderr: Option<OutputTail>,
    /// Why it did not pass, when it did not.
    #[serde(default)]
    pub cause: Option<Cause>,
}

impl VerificationRecord {
    /// The record of a turn that ends in a project without verification.
    pub fn not_configured(candidate_result: ResultText, now: Timestamp) -> Self {
        Self {
            status: VerificationStatus::NotConfigured,
            spec: None,
            candidate_result: Some(candidate_result),
            started_at: None,
            finished_at: Some(now),
            duration_ms: None,
            exit_code: None,
            process_id: None,
            stdout: None,
            stderr: None,
            cause: None,
        }
    }

    pub(crate) fn pending(spec: SpecSnapshot, candidate_result: ResultText) -> Self {
        Self {
            status: VerificationStatus::Pending,
            spec: Some(spec),
            candidate_result: Some(candidate_result),
            started_at: None,
            finished_at: None,
            duration_ms: None,
            exit_code: None,
            process_id: None,
            stdout: None,
            stderr: None,
            cause: None,
        }
    }

    /// The fingerprint of the spec it ran, if one ran.
    pub fn fingerprint(&self) -> Option<&str> {
        self.spec.as_ref().map(|spec| spec.fingerprint.as_str())
    }
}

/// How a verification ended on its own, as the Verifier reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationOutcome {
    /// `PASSED`, `FAILED`, `TIMED_OUT` or `NOT_RUN`.
    pub status: VerificationStatus,
    pub exit_code: Option<i32>,
    pub duration_ms: Option<u64>,
    pub process_id: Option<ProcessId>,
    pub stdout: Option<OutputTail>,
    pub stderr: Option<OutputTail>,
    /// Why the command did not pass; the Orchestrator writes one when absent.
    pub cause: Option<Cause>,
}

/// Who decided, as the Core resolved the caller (ADR 0020 §2.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approver {
    /// `desktop` or `mcp`.
    pub origin: String,
    /// `user`, `client:<id>`: the caller as the log names it.
    pub caller: String,
}

/// Why a Task is `COMPLETED` (I5): its check passed, or a person approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    Verification {
        execution_id: ExecutionId,
        fingerprint: String,
        exit_code: i32,
    },
    HumanApproval {
        approver: Approver,
        decided_at: Timestamp,
    },
}

impl Evidence {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Verification { .. } => "verification",
            Self::HumanApproval { .. } => "human_approval",
        }
    }
}

/// What a person decided about a `BLOCKED` Task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionKind {
    Approve,
    Retry,
    Cancel,
}

impl DecisionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approve => "approve",
            Self::Retry => "retry",
            Self::Cancel => "cancel",
        }
    }
}

/// The audit record of a person's decision about a `BLOCKED` Task (I21):
/// who, what, when, and the cause of the block it resolved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HumanDecision {
    pub decision: DecisionKind,
    pub task_id: TaskId,
    pub objective_id: ObjectiveId,
    /// The attempt (Execution) whose block this resolved: the last one when
    /// it was decided. `null` in a record written before it was kept.
    #[serde(default)]
    pub execution_id: Option<ExecutionId>,
    pub blocked_cause: String,
    pub approver: Approver,
    pub decided_at: Timestamp,
    #[serde(default)]
    pub note: Option<String>,
}

/// A note as stored: trimmed, at most [`MAX_NOTE_CHARS`] characters, no
/// control characters; `None` when blank. `Err` with why it is refused.
pub fn parse_note(note: Option<&str>) -> Result<Option<String>, String> {
    let Some(note) = note.map(str::trim).filter(|note| !note.is_empty()) else {
        return Ok(None);
    };
    if note.chars().count() > MAX_NOTE_CHARS || note.chars().any(char::is_control) {
        return Err(format!(
            "a note has at most {MAX_NOTE_CHARS} characters and no control characters"
        ));
    }
    Ok(Some(note.to_owned()))
}

/// `value`, a record of this module as serialized, with its timestamps as
/// RFC 3339 strings: they persist as milliseconds, but every surface shows
/// RFC 3339 (`docs/reference.md`).
pub fn with_rfc3339_timestamps(mut value: serde_json::Value) -> serde_json::Value {
    fn rewrite(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(fields) => {
                for (key, field) in fields.iter_mut() {
                    match field.as_i64() {
                        Some(millis)
                            if matches!(key.as_str(), "decided_at" | "started_at" | "finished_at") =>
                        {
                            *field = Timestamp::from_unix_millis(millis).to_rfc3339().into();
                        }
                        _ => rewrite(field),
                    }
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(rewrite),
            _ => {}
        }
    }
    rewrite(&mut value);
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surfaces_get_rfc3339_timestamps_where_the_records_keep_milliseconds() {
        let shown = with_rfc3339_timestamps(serde_json::json!([{
            "decided_at": 0,
            "attempt": { "finished_at": 951_782_400_000_i64, "exit_code": 3 },
        }]));
        assert_eq!(
            shown,
            serde_json::json!([{
                "decided_at": "1970-01-01T00:00:00.000Z",
                "attempt": { "finished_at": "2000-02-29T00:00:00.000Z", "exit_code": 3 },
            }])
        );
    }

    #[test]
    fn a_decision_stored_before_it_named_its_attempt_still_reads() {
        let stored = serde_json::json!({
            "decision": "approve",
            "task_id": "t1",
            "objective_id": "o1",
            "blocked_cause": "verification.failed",
            "approver": { "origin": "desktop", "caller": "user" },
            "decided_at": 7_000,
        });

        let read: HumanDecision = serde_json::from_value(stored).unwrap();

        assert_eq!(read.execution_id, None);
        assert_eq!(read.note, None);
    }

    fn spec(command: &[&str]) -> VerificationSpec {
        VerificationSpec {
            command: command.iter().map(|part| (*part).to_owned()).collect(),
            expected_exit_code: 0,
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            env_allow: Vec::new(),
        }
    }

    #[test]
    fn a_plain_command_is_valid() {
        assert_eq!(spec(&["npm", "test"]).problem(), None);
        assert_eq!(
            spec(&[
                "cargo",
                "test",
                "-p",
                "cortex-domain",
                "--",
                "--test-threads=1"
            ])
            .problem(),
            None
        );
        assert_eq!(
            spec(&["C:\\Program Files (x86)\\nodejs\\npm.cmd", "run", "a test"]).problem(),
            None,
            "parentheses in the executable and spaces in an argument are fine"
        );
    }

    #[test]
    fn every_rule_of_the_spec_names_its_field() {
        let cases: Vec<(VerificationSpec, &str)> = vec![
            (spec(&[]), "command"),
            (spec(&["npm", ""]), "command[1]"),
            (spec(&["npm", "te\u{7}st"]), "command[1]"),
            (spec(&["np%m%"]), "command[0]"),
            (spec(&["npm", "test", "x|y"]), "command[2]"),
            (spec(&["npm", "%PATH%"]), "command[1]"),
            (spec(&["npm", "a&b"]), "command[1]"),
            (
                spec(&["npm", "--token=ghp_abcdefghijklmnopqrstuvwxyz0123456789"]),
                "command[1]",
            ),
            (
                VerificationSpec {
                    timeout_secs: 0,
                    ..spec(&["npm"])
                },
                "timeout_secs",
            ),
            (
                VerificationSpec {
                    timeout_secs: 3601,
                    ..spec(&["npm"])
                },
                "timeout_secs",
            ),
            (
                VerificationSpec {
                    env_allow: vec!["GITHUB_TOKEN".to_owned()],
                    ..spec(&["npm"])
                },
                "env_allow[0]",
            ),
            (
                VerificationSpec {
                    env_allow: vec!["CORTEX_MCP_URL".to_owned()],
                    ..spec(&["npm"])
                },
                "env_allow[0]",
            ),
            (
                VerificationSpec {
                    env_allow: vec!["A=B".to_owned()],
                    ..spec(&["npm"])
                },
                "env_allow[0]",
            ),
        ];
        for (spec, field) in cases {
            let problem = spec.problem().unwrap_or_else(|| panic!("{spec:?} passed"));
            assert_eq!(problem.field, field, "{spec:?}: {}", problem.reason);
        }
        let too_long = VerificationSpec {
            command: vec!["a".to_owned(); MAX_COMMAND_ELEMENTS + 1],
            ..spec(&["npm"])
        };
        assert_eq!(
            too_long.problem().map(|p| p.field),
            Some("command".to_owned())
        );
    }

    #[test]
    fn secret_names_are_recognised_whatever_the_case() {
        for name in [
            "GITHUB_TOKEN",
            "npm_token",
            "AWS_SECRET_ACCESS_KEY",
            "DB_PASSWORD",
            "OPENAI_API_KEY",
            "MY_CREDENTIALS",
        ] {
            assert!(is_secret_name(name), "{name}");
        }
        for name in ["PATH", "JAVA_HOME", "CI", "NODE_ENV"] {
            assert!(!is_secret_name(name), "{name}");
        }
    }

    #[test]
    fn a_tail_is_cut_on_a_character_boundary() {
        assert_eq!(OutputTail::tail_of("abc", 10), "abc");
        assert_eq!(OutputTail::tail_of("abcdef", 3), "def");
        // "é" is two bytes: a cut inside it moves forward.
        assert_eq!(OutputTail::tail_of("aéb", 2), "b");
        assert_eq!(OutputTail::tail_of("aéb", 3), "éb");
    }

    #[test]
    fn statuses_are_open_or_ended_and_only_four_ends_are_natural() {
        use VerificationStatus as S;
        let all = [
            S::Pending,
            S::Running,
            S::Passed,
            S::Failed,
            S::TimedOut,
            S::NotRun,
            S::Cancelled,
            S::Aborted,
            S::Interrupted,
            S::NotConfigured,
        ];
        let open: Vec<_> = all.iter().filter(|s| s.is_open()).collect();
        assert_eq!(open, vec![&S::Pending, &S::Running]);
        let natural: Vec<_> = all.iter().filter(|s| s.is_natural_end()).collect();
        assert_eq!(
            natural,
            vec![&S::Passed, &S::Failed, &S::TimedOut, &S::NotRun]
        );
        for status in all {
            let json = serde_json::to_value(status).unwrap();
            assert_eq!(json, status.as_str());
        }
    }

    #[test]
    fn evidence_is_tagged_by_kind() {
        let evidence = Evidence::HumanApproval {
            approver: Approver {
                origin: "mcp".to_owned(),
                caller: "client:abc".to_owned(),
            },
            decided_at: Timestamp::from_unix_millis(0),
        };
        let json = serde_json::to_value(&evidence).unwrap();
        assert_eq!(json["kind"], "human_approval");
        assert_eq!(json["approver"]["caller"], "client:abc");
        let back: Evidence = serde_json::from_value(json).unwrap();
        assert_eq!(back, evidence);
        assert_eq!(evidence.kind(), "human_approval");
    }

    #[test]
    fn a_note_is_trimmed_bounded_and_without_control_characters() {
        assert_eq!(parse_note(None), Ok(None));
        assert_eq!(parse_note(Some("   ")), Ok(None));
        assert_eq!(parse_note(Some(" ok ")), Ok(Some("ok".to_owned())));
        assert!(parse_note(Some("a\u{1b}b")).is_err());
        assert!(parse_note(Some(&"x".repeat(MAX_NOTE_CHARS + 1))).is_err());
        assert!(parse_note(Some(&"x".repeat(MAX_NOTE_CHARS))).is_ok());
    }
}
