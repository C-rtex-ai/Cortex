//! A voice clip the person recorded with a message (WIT-48): the main group's
//! post or a direct chat's instruction keeps which clip it came from, so the
//! chat plays it back. The Core never reads the audio; the Agents get the
//! reviewed text only. The clip itself is a file the desktop keeps, named by
//! its id.

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ids::CorrelationId;

/// The longest clip: three minutes of recording, plus the encoder's rounding.
pub const MAX_VOICE_MS: u32 = 3 * 60 * 1000 + 1_000;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct VoiceClip {
    /// 32 lowercase hexadecimal characters, so it is always a plain file name.
    pub id: String,
    pub duration_ms: u32,
}

/// Whether `id` is a clip id: 32 lowercase hexadecimal characters.
pub fn is_voice_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `clip` when its id is a clip id and its length is within
/// [`MAX_VOICE_MS`].
pub fn checked_voice(
    clip: VoiceClip,
    correlation_id: &CorrelationId,
) -> Result<VoiceClip, CortexError> {
    if !is_voice_id(&clip.id) || clip.duration_ms == 0 || clip.duration_ms > MAX_VOICE_MS {
        return Err(CortexError::new(
            "voice.invalid_clip",
            ErrorCategory::User,
            "The voice clip is not one Cortex recorded",
            correlation_id,
        )
        .with_remediation("Record the message again."));
    }
    Ok(clip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(id: &str, duration_ms: u32) -> VoiceClip {
        VoiceClip {
            id: id.to_owned(),
            duration_ms,
        }
    }

    #[test]
    fn only_a_plain_hex_id_and_a_bounded_length_pass() {
        let cid: CorrelationId = serde_json::from_str("\"call\"").unwrap();
        let id = "0123456789abcdef0123456789abcdef";
        assert!(checked_voice(clip(id, 1), &cid).is_ok());
        assert!(checked_voice(clip(id, MAX_VOICE_MS), &cid).is_ok());
        for bad in [
            clip(id, 0),
            clip(id, MAX_VOICE_MS + 1),
            clip("0123456789ABCDEF0123456789ABCDEF", 10),
            clip("../../../../windows/system32/x.dl", 10),
            clip("0123456789abcdef", 10),
        ] {
            let error = checked_voice(bad, &cid).unwrap_err();
            assert_eq!(error.code(), "voice.invalid_clip");
        }
    }
}
