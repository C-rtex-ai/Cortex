//! The conversations with the orchestrator: the chats of its history. An
//! Objective names the conversation it was given in (see
//! [`crate::task::Objective::conversation_id`]).

use serde::{Deserialize, Serialize};

use crate::ids::ConversationId;
use crate::time::Timestamp;

/// A chat with the orchestrator. The newest one is the current chat, where
/// new Objectives go; the others stay in the history, read-only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    conversation_id: ConversationId,
    created_at: Timestamp,
}

impl Conversation {
    pub fn new(conversation_id: ConversationId, created_at: Timestamp) -> Self {
        Self {
            conversation_id,
            created_at,
        }
    }

    pub fn conversation_id(&self) -> &ConversationId {
        &self.conversation_id
    }

    pub fn created_at(&self) -> Timestamp {
        self.created_at
    }
}
