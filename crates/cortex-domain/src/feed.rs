//! The Console feed (WIT-30): what an Agent does, as entries in the ordered
//! output buffer of `agent.output`. An entry is one JSON object kept as a line
//! of the `event` stream, so it keeps its place among the Agent's own text.
//! Nothing here is invented: an entry exists only for a fact a runtime, a CLI
//! or Cortex reported.
//!
//! An entry is built as a typed value and serialized once, never put together
//! by hand. Its text fields are redacted first and cut before they are
//! serialized, so the JSON is never cut and a secret is never half-kept.

use serde::Serialize;

use crate::output::TRUNCATION_MARKER;
use crate::redaction::Redactor;
use crate::runtime::TurnOutcome;
use crate::time::Timestamp;
use crate::voice::VoiceClip;
use crate::work::{RuntimeActivity, StepProgress, ToolKind};

/// The most a serialized entry may take. The output buffer cuts a line at
/// 8 KiB, which would break the JSON, so an entry stays well under it.
const MAX_ENTRY_BYTES: usize = 6 * 1024;
/// The deepest the limits are halved to fit [`MAX_ENTRY_BYTES`].
const MAX_DIVISOR: usize = 64;
const MAX_ID_CHARS: usize = 128;
const MAX_LABEL_CHARS: usize = 512;
const MAX_TEXT_CHARS: usize = 2_000;

/// One fact for the feed. `kind` names it on the wire; the time (`at`) is
/// added when the entry is written ([`Self::to_line`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FeedEntry {
    /// Input delivered to this Agent.
    Message {
        from: FeedSender,
        text: String,
        /// The clip the person recorded the input from (WIT-48).
        #[serde(skip_serializing_if = "Option::is_none")]
        voice: Option<VoiceClip>,
    },
    /// The runtime started a tool call.
    Tool {
        call_id: String,
        tool: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        target: Option<String>,
    },
    /// A tool call ended.
    ToolEnd {
        call_id: String,
        ok: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        output: Option<String>,
    },
    /// The runtime wrote its plan: only the statuses of its steps are known.
    Plan {
        completed: u32,
        total: u32,
    },
    Reasoning {
        text: String,
    },
    /// A permission the adapter denied.
    Denied {
        #[serde(skip_serializing_if = "Option::is_none")]
        call_id: Option<String>,
    },
    /// A turn ended: `completed` (`message` is its result) or `failed`
    /// (`cause` and `message`).
    Turn {
        outcome: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")]
        cause: Option<&'static str>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    /// An Agent asked another to do a Task, or the outcome came back; `peer`
    /// is the other Agent.
    Delegation {
        phase: &'static str,
        direction: &'static str,
        peer: FeedPeer,
        #[serde(skip_serializing_if = "Option::is_none")]
        task_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        outcome: Option<String>,
    },
}

/// Who an input delivered to an Agent came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FeedSender {
    User,
    Agent {
        agent_id: String,
        name: String,
    },
    /// The orchestration handing the Agent a Task.
    Task {
        task_id: String,
        title: String,
    },
    /// A hook running its action.
    Hook {
        name: String,
    },
}

/// The other Agent of a delegation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FeedPeer {
    pub agent_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// The kinds of text an entry holds, each with its own limit.
#[derive(Clone, Copy)]
enum Field {
    Id,
    Label,
    Body,
    /// A tool's result: its head and its tail are the useful parts.
    Output,
}

impl FeedEntry {
    /// The entry for what a runtime reported, if it is something to show: a
    /// plan with no usable steps and a reasoning with no text are not.
    pub fn from_activity(activity: &RuntimeActivity) -> Option<Self> {
        Some(match activity {
            RuntimeActivity::ToolStarted {
                call_id,
                tool,
                detail,
            } => {
                let (label, command) = match tool {
                    ToolKind::Read => ("read", None),
                    ToolKind::Search => ("search", None),
                    ToolKind::Fetch => ("fetch", None),
                    ToolKind::Edit => ("edit", None),
                    ToolKind::Execute { command } => ("execute", command.clone()),
                    ToolKind::Plan => ("plan", None),
                    ToolKind::Other => ("other", None),
                };
                Self::Tool {
                    call_id: call_id.clone(),
                    tool: label,
                    name: detail.name.clone(),
                    target: detail.target.clone().or(command),
                }
            }
            RuntimeActivity::ToolFinished {
                call_id,
                succeeded,
                output,
            } => Self::ToolEnd {
                call_id: call_id.clone(),
                ok: *succeeded,
                output: output.clone(),
            },
            RuntimeActivity::PlanUpdated { steps } => {
                let progress = StepProgress::of(steps)?;
                Self::Plan {
                    completed: progress.completed,
                    total: progress.total,
                }
            }
            RuntimeActivity::PermissionDenied { call_id } => Self::Denied {
                call_id: call_id.clone(),
            },
            RuntimeActivity::Reasoning { text } if !text.trim().is_empty() => {
                Self::Reasoning { text: text.clone() }
            }
            RuntimeActivity::Reasoning { .. } => return None,
        })
    }

    /// The entry for how a turn ended.
    pub fn from_turn(outcome: &TurnOutcome) -> Self {
        match outcome {
            TurnOutcome::Completed { result } => Self::Turn {
                outcome: "completed",
                cause: None,
                message: result.clone(),
            },
            TurnOutcome::Failed { cause } => Self::Turn {
                outcome: "failed",
                cause: Some(cause.kind.as_str()),
                message: Some(cause.message.clone()),
            },
        }
    }

    /// The entry with every text field redacted. It comes before the cut: a
    /// secret cut in two would no longer look like one.
    pub fn redacted(self, redactor: &Redactor) -> Self {
        self.map_text(|text, _| redactor.redact(&text))
    }

    /// The JSON of the entry at `at` (`at` is RFC 3339), as the one line of
    /// the `event` stream. Its text fields are cut to their limits, and to
    /// less if the worst case (every character takes bytes) would still be
    /// over [`MAX_ENTRY_BYTES`].
    pub fn to_line(&self, at: Timestamp) -> String {
        #[derive(Serialize)]
        struct Stamped<'a> {
            #[serde(flatten)]
            entry: &'a FeedEntry,
            at: &'a str,
        }
        let at = at.to_rfc3339();
        let mut divisor = 1;
        loop {
            let entry = self.clone().map_text(|text, kind| cut(text, kind, divisor));
            // Plain strings and numbers: serializing them cannot fail.
            let line = serde_json::to_string(&Stamped {
                entry: &entry,
                at: &at,
            })
            .unwrap_or_default();
            if line.len() <= MAX_ENTRY_BYTES || divisor >= MAX_DIVISOR {
                return line;
            }
            divisor *= 2;
        }
    }

    /// Every text field of the entry through `change`.
    fn map_text(self, change: impl Fn(String, Field) -> String) -> Self {
        let optional = |text: Option<String>, kind: Field| text.map(|text| change(text, kind));
        match self {
            Self::Message { from, text, voice } => Self::Message {
                from: match from {
                    FeedSender::User => FeedSender::User,
                    FeedSender::Agent { agent_id, name } => FeedSender::Agent {
                        agent_id: change(agent_id, Field::Id),
                        name: change(name, Field::Label),
                    },
                    FeedSender::Task { task_id, title } => FeedSender::Task {
                        task_id: change(task_id, Field::Id),
                        title: change(title, Field::Label),
                    },
                    FeedSender::Hook { name } => FeedSender::Hook {
                        name: change(name, Field::Label),
                    },
                },
                text: change(text, Field::Body),
                voice,
            },
            Self::Tool {
                call_id,
                tool,
                name,
                target,
            } => Self::Tool {
                call_id: change(call_id, Field::Id),
                tool,
                name: optional(name, Field::Label),
                target: optional(target, Field::Label),
            },
            Self::ToolEnd {
                call_id,
                ok,
                output,
            } => Self::ToolEnd {
                call_id: change(call_id, Field::Id),
                ok,
                output: optional(output, Field::Output),
            },
            Self::Plan { completed, total } => Self::Plan { completed, total },
            Self::Reasoning { text } => Self::Reasoning {
                text: change(text, Field::Body),
            },
            Self::Denied { call_id } => Self::Denied {
                call_id: optional(call_id, Field::Id),
            },
            Self::Turn {
                outcome,
                cause,
                message,
            } => Self::Turn {
                outcome,
                cause,
                message: optional(message, Field::Body),
            },
            Self::Delegation {
                phase,
                direction,
                peer,
                task_id,
                title,
                outcome,
            } => Self::Delegation {
                phase,
                direction,
                peer: FeedPeer {
                    agent_id: change(peer.agent_id, Field::Id),
                    name: optional(peer.name, Field::Label),
                },
                task_id: optional(task_id, Field::Id),
                title: optional(title, Field::Label),
                outcome: optional(outcome, Field::Label),
            },
        }
    }
}

/// `text` cut to the limit of its `kind` divided by `divisor`, on a char
/// boundary and marked.
fn cut(text: String, kind: Field, divisor: usize) -> String {
    let limit = match kind {
        Field::Id => MAX_ID_CHARS,
        Field::Label => MAX_LABEL_CHARS,
        Field::Body | Field::Output => MAX_TEXT_CHARS,
    };
    let limit = (limit / divisor).max(2);
    if text.chars().count() <= limit {
        return text;
    }
    let head_end = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(index, _)| index)
    };
    match kind {
        Field::Output => {
            let tail = limit - limit / 2;
            let tail_start = text
                .char_indices()
                .rev()
                .nth(tail - 1)
                .map_or(0, |(index, _)| index);
            format!(
                "{}{TRUNCATION_MARKER}
{}",
                &text[..head_end(limit / 2)],
                &text[tail_start..]
            )
        }
        _ => format!("{}{TRUNCATION_MARKER}", &text[..head_end(limit)]),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::runtime::{TurnFailure, TurnFailureKind};
    use crate::work::{PlanStepStatus, ToolDetail};

    fn at() -> Timestamp {
        Timestamp::from_unix_millis(1_000)
    }

    fn line(entry: &FeedEntry) -> Value {
        serde_json::from_str(&entry.to_line(at())).unwrap()
    }

    #[test]
    fn each_kind_serializes_with_its_fields_and_leaves_out_what_is_unknown() {
        let activity = |activity| FeedEntry::from_activity(&activity).unwrap();
        let started = activity(RuntimeActivity::ToolStarted {
            call_id: "c1".to_owned(),
            tool: ToolKind::Execute {
                command: Some("cargo test".to_owned()),
            },
            detail: ToolDetail {
                name: Some("Bash".to_owned()),
                target: None,
            },
        });
        let bare = activity(RuntimeActivity::ToolStarted {
            call_id: "c2".to_owned(),
            tool: ToolKind::Other,
            detail: ToolDetail::default(),
        });
        let finished = activity(RuntimeActivity::ToolFinished {
            call_id: "c1".to_owned(),
            succeeded: false,
            output: Some("boom".to_owned()),
        });
        let silent = activity(RuntimeActivity::ToolFinished {
            call_id: "c2".to_owned(),
            succeeded: true,
            output: None,
        });

        assert_eq!(
            line(&started),
            json!({"kind": "tool", "call_id": "c1", "tool": "execute", "name": "Bash",
                   "target": "cargo test", "at": "1970-01-01T00:00:01.000Z"})
        );
        assert_eq!(
            line(&bare),
            json!({"kind": "tool", "call_id": "c2", "tool": "other",
                   "at": "1970-01-01T00:00:01.000Z"})
        );
        assert_eq!(
            line(&finished),
            json!({"kind": "tool_end", "call_id": "c1", "ok": false, "output": "boom",
                   "at": "1970-01-01T00:00:01.000Z"})
        );
        assert_eq!(
            line(&silent),
            json!({"kind": "tool_end", "call_id": "c2", "ok": true,
                   "at": "1970-01-01T00:00:01.000Z"})
        );
    }

    #[test]
    fn a_target_the_runtime_gave_wins_over_the_command_of_the_kind() {
        let entry = FeedEntry::from_activity(&RuntimeActivity::ToolStarted {
            call_id: "c".to_owned(),
            tool: ToolKind::Execute {
                command: Some("from the kind".to_owned()),
            },
            detail: ToolDetail {
                name: None,
                target: Some("from the detail".to_owned()),
            },
        })
        .unwrap();

        assert_eq!(line(&entry)["target"], "from the detail");
    }

    #[test]
    fn plan_reasoning_denied_and_turn_entries_carry_only_what_was_reported() {
        let plan = FeedEntry::from_activity(&RuntimeActivity::PlanUpdated {
            steps: vec![
                PlanStepStatus::Completed,
                PlanStepStatus::InProgress,
                PlanStepStatus::Pending,
            ],
        })
        .unwrap();
        let denied =
            FeedEntry::from_activity(&RuntimeActivity::PermissionDenied { call_id: None }).unwrap();
        let reasoning = FeedEntry::from_activity(&RuntimeActivity::Reasoning {
            text: "think".to_owned(),
        })
        .unwrap();
        let done = FeedEntry::from_turn(&TurnOutcome::Completed {
            result: Some("ok".to_owned()),
        });
        let failed = FeedEntry::from_turn(&TurnOutcome::Failed {
            cause: TurnFailure {
                kind: TurnFailureKind::Interrupted,
                message: "stopped".to_owned(),
            },
        });

        assert_eq!(line(&plan)["completed"], 1);
        assert_eq!(line(&plan)["total"], 3);
        assert_eq!(line(&denied)["kind"], "denied");
        assert!(line(&denied).get("call_id").is_none());
        assert_eq!(line(&reasoning)["text"], "think");
        assert_eq!(line(&done)["outcome"], "completed");
        assert_eq!(line(&done)["message"], "ok");
        assert!(line(&done).get("cause").is_none());
        assert_eq!(line(&failed)["cause"], "interrupted");
        assert_eq!(line(&failed)["message"], "stopped");
    }

    #[test]
    fn nothing_is_made_up_for_an_empty_plan_or_an_empty_reasoning() {
        assert_eq!(
            FeedEntry::from_activity(&RuntimeActivity::PlanUpdated { steps: Vec::new() }),
            None
        );
        assert_eq!(
            FeedEntry::from_activity(&RuntimeActivity::Reasoning {
                text: "  \n".to_owned()
            }),
            None
        );
    }

    #[test]
    fn message_and_delegation_entries_name_their_sender_and_peer() {
        let message = |from| FeedEntry::Message {
            from,
            text: "hi".to_owned(),
            voice: None,
        };
        let delegation = FeedEntry::Delegation {
            phase: "created",
            direction: "out",
            peer: FeedPeer {
                agent_id: "a2".to_owned(),
                name: Some("Reviewer".to_owned()),
            },
            task_id: Some("t1".to_owned()),
            title: None,
            outcome: None,
        };

        assert_eq!(
            line(&message(FeedSender::User))["from"],
            json!({"type": "user"})
        );
        assert_eq!(
            line(&message(FeedSender::Agent {
                agent_id: "a1".to_owned(),
                name: "Coder".to_owned()
            }))["from"],
            json!({"type": "agent", "agent_id": "a1", "name": "Coder"})
        );
        assert_eq!(
            line(&message(FeedSender::Task {
                task_id: "t1".to_owned(),
                title: "Fix".to_owned()
            }))["from"],
            json!({"type": "task", "task_id": "t1", "title": "Fix"})
        );
        assert_eq!(
            line(&delegation),
            json!({"kind": "delegation", "phase": "created", "direction": "out",
                   "peer": {"agent_id": "a2", "name": "Reviewer"}, "task_id": "t1",
                   "at": "1970-01-01T00:00:01.000Z"})
        );
    }

    #[test]
    fn a_secret_is_redacted_in_every_text_field_before_the_entry_is_written() {
        let secret = "sk-abcdefghijklmnopqrstuvwxyz0123456789";
        let entry = FeedEntry::Tool {
            call_id: "c".to_owned(),
            tool: "execute",
            name: None,
            target: Some(format!("curl -H 'Authorization: {secret}' https://x")),
        }
        .redacted(&Redactor::default());

        let written = entry.to_line(at());

        assert!(!written.contains(secret), "{written}");
        assert!(written.contains("[REDACTED]"));
    }

    #[test]
    fn a_long_text_is_cut_and_marked_and_the_json_stays_valid() {
        let long = "é".repeat(MAX_TEXT_CHARS * 3);
        let entry = FeedEntry::ToolEnd {
            call_id: "c".to_owned(),
            ok: true,
            output: Some(format!("HEAD{long}TAIL")),
        };
        let long_label = FeedEntry::Tool {
            call_id: "c".to_owned(),
            tool: "read",
            name: None,
            target: Some(long.clone()),
        };

        let output = line(&entry)["output"].as_str().unwrap().to_owned();
        let target = line(&long_label)["target"].as_str().unwrap().to_owned();

        assert!(output.starts_with("HEAD"), "the head is kept");
        assert!(output.ends_with("TAIL"), "the tail is kept");
        assert!(output.contains(TRUNCATION_MARKER));
        assert!(output.chars().count() < MAX_TEXT_CHARS + 40);
        assert!(target.ends_with(TRUNCATION_MARKER));
        assert_eq!(
            target.chars().count(),
            MAX_LABEL_CHARS + TRUNCATION_MARKER.len()
        );
    }

    #[test]
    fn the_worst_entry_still_fits_the_line_of_the_buffer_as_valid_json() {
        // Control characters take 6 bytes each once escaped, four-byte
        // characters 4: every field at its limit overflows 6 KiB.
        let nasty = |character: char| character.to_string().repeat(MAX_TEXT_CHARS * 2);
        for character in ['\u{1}', '😀', '"'] {
            let entry = FeedEntry::Message {
                from: FeedSender::Agent {
                    agent_id: nasty(character),
                    name: nasty(character),
                },
                text: nasty(character),
                voice: None,
            };

            let written = entry.to_line(at());

            assert!(written.len() <= MAX_ENTRY_BYTES, "{} bytes", written.len());
            let parsed: Value = serde_json::from_str(&written).unwrap();
            assert_eq!(parsed["kind"], "message");
        }
    }
}
