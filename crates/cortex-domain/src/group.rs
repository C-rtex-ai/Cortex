//! The main group (WIT-47): one chat the user shares with every Agent of
//! Cortex, whatever its project. It is stored inside the Message Bus's log
//! ([`crate::message::MessageLog`]) and written under the bus's lock; the bus
//! still carries every delivery, one message per Agent the post is for, in that
//! Agent's own project channel. A post is untrusted content like a message
//! body (I24): the Core stores and shows it, never reads it as a command.
//! A direct message from one Agent to another is mirrored here too, so the
//! user follows every exchange in one place.

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{AgentId, CorrelationId, ProjectId, TaskId};
use crate::message::MAX_BODY_BYTES;
use crate::project_context::is_plain_relative_path;
use crate::redaction::Redactor;
use crate::time::Timestamp;
use crate::voice::VoiceClip;

/// Most bytes (UTF-8) of a post, checked before redaction: the same as a
/// message, since a post travels as one.
pub const MAX_POST_BYTES: usize = MAX_BODY_BYTES;
/// The newest posts kept; older ones leave the history.
pub const MAX_POSTS_KEPT: usize = 300;
/// Most posts one read returns.
pub const MAX_READ: usize = 50;
/// Most files and Tasks one post or instruction points at.
pub const MAX_REFERENCES: usize = 20;

/// A file of a project or a Task a post points at, picked by its author: the
/// Core checks it exists when the post is made and tells the Agents the post
/// goes to where it is (a file) or what it is (a Task). The path is relative
/// to the project's root, `/`-separated.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Reference {
    File { project_id: ProjectId, path: String },
    Task { task_id: TaskId },
}

/// `references` without repeats, in order; refused when there are too many or
/// a path is not a plain relative one (no `..`, no root, no hidden character).
pub fn checked_references(
    references: Vec<Reference>,
    correlation_id: &CorrelationId,
) -> Result<Vec<Reference>, CortexError> {
    let mut kept: Vec<Reference> = Vec::new();
    for reference in references {
        if let Reference::File { path, .. } = &reference
            && !is_plain_relative_path(path)
        {
            return Err(invalid(
                "reference.invalid_path",
                format!("`{path}` is not a path inside a project"),
                correlation_id,
            )
            .with_remediation("Pick the file from the suggestions of `@`."));
        }
        if !kept.contains(&reference) {
            kept.push(reference);
        }
    }
    if kept.len() > MAX_REFERENCES {
        return Err(invalid(
            "reference.too_many",
            format!(
                "{} files and tasks; the most is {MAX_REFERENCES}",
                kept.len()
            ),
            correlation_id,
        )
        .with_remediation("Point at fewer files and tasks, or send several messages."));
    }
    Ok(kept)
}

/// Who wrote a post, as the Core authenticated it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    User,
    Agent { agent_id: AgentId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupPost {
    sequence: u64,
    author: Author,
    /// Set on a mirrored direct message: the Agent it was sent to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    to: Option<AgentId>,
    text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    mentions: Vec<AgentId>,
    /// The files and Tasks it points at, as checked when it was posted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    references: Vec<Reference>,
    /// The clip the person recorded it from (WIT-48).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    voice: Option<VoiceClip>,
    at: Timestamp,
}

impl GroupPost {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }
    pub fn author(&self) -> &Author {
        &self.author
    }
    pub fn to(&self) -> Option<&AgentId> {
        self.to.as_ref()
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn mentions(&self) -> &[AgentId] {
        &self.mentions
    }
    pub fn references(&self) -> &[Reference] {
        &self.references
    }
    pub fn voice(&self) -> Option<&VoiceClip> {
        self.voice.as_ref()
    }
    pub fn at(&self) -> Timestamp {
        self.at
    }
}

/// What a post says before it is stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostDraft {
    pub author: Author,
    pub to: Option<AgentId>,
    pub text: String,
    pub mentions: Vec<AgentId>,
    pub references: Vec<Reference>,
    pub voice: Option<VoiceClip>,
}

/// One read: the posts after the cursor, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupPage {
    pub posts: Vec<GroupPost>,
    /// More posts wait after the last one returned.
    pub more: bool,
}

/// The history of the main group, oldest first, and the next sequence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupChat {
    next_sequence: u64,
    posts: VecDeque<GroupPost>,
}

impl Default for GroupChat {
    fn default() -> Self {
        Self {
            next_sequence: 1,
            posts: VecDeque::new(),
        }
    }
}

impl GroupChat {
    /// Stores `draft` (redacted) as the newest post and drops the oldest
    /// beyond [`MAX_POSTS_KEPT`]. Refused when blank or too long.
    pub fn post(
        &mut self,
        draft: PostDraft,
        redactor: &Redactor,
        now: Timestamp,
        correlation_id: &CorrelationId,
    ) -> Result<GroupPost, CortexError> {
        if draft.text.trim().is_empty() {
            return Err(invalid("group.empty", "The post is blank", correlation_id)
                .with_remediation("Write what the post says."));
        }
        if draft.text.len() > MAX_POST_BYTES {
            return Err(invalid(
                "group.payload_too_large",
                format!(
                    "The post has {} bytes; the most is {MAX_POST_BYTES}",
                    draft.text.len()
                ),
                correlation_id,
            )
            .with_remediation("Write a shorter post, or several."));
        }
        let post = GroupPost {
            sequence: self.next_sequence,
            author: draft.author,
            to: draft.to,
            text: redactor.redact(&draft.text),
            mentions: draft.mentions,
            references: draft.references,
            voice: draft.voice,
            at: now,
        };
        self.next_sequence += 1;
        self.posts.push_back(post.clone());
        while self.posts.len() > MAX_POSTS_KEPT {
            self.posts.pop_front();
        }
        Ok(post)
    }

    /// Posts with a sequence after `after`, oldest first, at most `limit`
    /// (capped to [`MAX_READ`]). Without a cursor, the newest `limit` posts:
    /// the context a newcomer needs.
    pub fn read(&self, after: Option<u64>, limit: usize) -> GroupPage {
        let limit = limit.clamp(1, MAX_READ);
        match after {
            Some(after) => {
                let newer: Vec<&GroupPost> = self
                    .posts
                    .iter()
                    .filter(|post| post.sequence > after)
                    .collect();
                GroupPage {
                    more: newer.len() > limit,
                    posts: newer.into_iter().take(limit).cloned().collect(),
                }
            }
            None => GroupPage {
                posts: self
                    .posts
                    .iter()
                    .skip(self.posts.len().saturating_sub(limit))
                    .cloned()
                    .collect(),
                more: false,
            },
        }
    }

    /// Whether a stored history holds together: sequences increasing and
    /// below `next_sequence`.
    pub fn check(&self) -> Result<(), String> {
        let mut last = 0;
        for post in &self.posts {
            if post.sequence <= last || post.sequence >= self.next_sequence {
                return Err(format!("group post {} is out of sequence", post.sequence));
            }
            last = post.sequence;
        }
        Ok(())
    }
}

/// The Agents `text` mentions as `@Name` (case-insensitive, the name followed
/// by a non-name character or the end), in the order of `agents`; each once.
pub fn mentions_in<'a>(
    text: &str,
    agents: impl IntoIterator<Item = (&'a AgentId, &'a str)>,
) -> Vec<AgentId> {
    let lower = text.to_lowercase();
    let mut found = Vec::new();
    for (agent_id, name) in agents {
        let tag = format!("@{}", name.to_lowercase());
        if name.trim().is_empty() || found.contains(agent_id) {
            continue;
        }
        let hit = lower.match_indices(&tag).any(|(at, _)| {
            lower[at + tag.len()..]
                .chars()
                .next()
                .is_none_or(|next| !(next.is_alphanumeric() || next == '_' || next == '-'))
        });
        if hit {
            found.push(agent_id.clone());
        }
    }
    found
}

fn invalid(
    code: &'static str,
    message: impl Into<String>,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(code, ErrorCategory::User, message, correlation_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cid() -> CorrelationId {
        serde_json::from_str("\"call\"").unwrap()
    }

    fn draft(text: &str) -> PostDraft {
        PostDraft {
            author: Author::User,
            to: None,
            text: text.into(),
            mentions: Vec::new(),
            references: Vec::new(),
            voice: None,
        }
    }

    #[test]
    fn posts_are_numbered_kept_bounded_and_read_after_a_cursor() {
        let mut chat = GroupChat::default();
        let redactor = Redactor::default();
        for n in 0..MAX_POSTS_KEPT + 5 {
            chat.post(
                draft(&format!("p{n}")),
                &redactor,
                Timestamp::from_unix_millis(0),
                &cid(),
            )
            .unwrap();
        }
        assert_eq!(chat.posts.len(), MAX_POSTS_KEPT);
        assert!(chat.check().is_ok());
        let newest = chat.read(None, 3);
        assert_eq!(
            newest
                .posts
                .iter()
                .map(GroupPost::sequence)
                .collect::<Vec<_>>(),
            vec![303, 304, 305]
        );
        let page = chat.read(Some(300), 2);
        assert_eq!(page.posts[0].sequence(), 301);
        assert!(page.more);
    }

    #[test]
    fn blank_and_oversized_posts_are_refused() {
        let mut chat = GroupChat::default();
        let redactor = Redactor::default();
        let now = Timestamp::from_unix_millis(0);
        assert_eq!(
            chat.post(draft("  "), &redactor, now, &cid())
                .unwrap_err()
                .code(),
            "group.empty"
        );
        let long = "x".repeat(MAX_POST_BYTES + 1);
        assert_eq!(
            chat.post(draft(&long), &redactor, now, &cid())
                .unwrap_err()
                .code(),
            "group.payload_too_large"
        );
    }

    #[test]
    fn mentions_match_whole_names_once() {
        let dev = AgentId::from_string("a1");
        let rev = AgentId::from_string("a2");
        let agents = [(&dev, "Dev"), (&rev, "Reviewer")];
        assert_eq!(
            mentions_in("@dev and @Dev, ask @reviewer.", agents),
            vec![dev.clone(), rev]
        );
        assert!(mentions_in("@Developer email a@devx", [(&dev, "Dev")]).is_empty());
    }

    #[test]
    fn references_are_deduplicated_and_paths_must_stay_inside_the_project() {
        let file = |path: &str| Reference::File {
            project_id: ProjectId::from_string("p1"),
            path: path.into(),
        };
        let task = Reference::Task {
            task_id: TaskId::from_string("t1"),
        };
        let kept = checked_references(
            vec![file("src/a.rs"), task.clone(), file("src/a.rs")],
            &cid(),
        )
        .unwrap();
        assert_eq!(kept, vec![file("src/a.rs"), task]);
        for bad in ["../secret", "/etc/passwd", "a/./b", r"C:\x", ""] {
            assert_eq!(
                checked_references(vec![file(bad)], &cid())
                    .unwrap_err()
                    .code(),
                "reference.invalid_path",
                "{bad}"
            );
        }
        let many = (0..=MAX_REFERENCES)
            .map(|n| file(&format!("f{n}")))
            .collect();
        assert_eq!(
            checked_references(many, &cid()).unwrap_err().code(),
            "reference.too_many"
        );
    }
}
