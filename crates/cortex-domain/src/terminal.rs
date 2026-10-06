//! The terminal of an interactive session (ADR 0006): its geometry, the
//! bounded buffer of raw bytes the Core keeps for it and what a reader gets
//! from it. The bytes are the pseudoconsole's own VT stream, for an emulator to
//! render: the Core never parses them. Nothing here is persisted.

use std::collections::VecDeque;

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{CorrelationId, SessionId};

/// Bytes kept per terminal session; the oldest go first when it is exceeded.
const MAX_BUFFER_BYTES: usize = 1024 * 1024;

/// Geometry of a terminal in character cells, within [`Self::MIN_COLS`] to
/// [`Self::MAX_ROWS`]: a zero or absurd size is never handed to a console.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    cols: u16,
    rows: u16,
}

impl TerminalSize {
    pub const MIN_COLS: u16 = 20;
    pub const MAX_COLS: u16 = 400;
    pub const MIN_ROWS: u16 = 5;
    pub const MAX_ROWS: u16 = 200;

    /// `validation.invalid_terminal_size` when either side is out of range.
    pub fn parse(
        cols: u16,
        rows: u16,
        correlation_id: &CorrelationId,
    ) -> Result<Self, CortexError> {
        if (Self::MIN_COLS..=Self::MAX_COLS).contains(&cols)
            && (Self::MIN_ROWS..=Self::MAX_ROWS).contains(&rows)
        {
            return Ok(Self { cols, rows });
        }
        Err(CortexError::new(
            "validation.invalid_terminal_size",
            ErrorCategory::User,
            format!("A terminal of {cols} columns by {rows} rows is not allowed"),
            correlation_id,
        )
        .with_remediation(format!(
            "Use {}-{} columns and {}-{} rows.",
            Self::MIN_COLS,
            Self::MAX_COLS,
            Self::MIN_ROWS,
            Self::MAX_ROWS
        )))
    }

    pub fn cols(self) -> u16 {
        self.cols
    }

    pub fn rows(self) -> u16 {
        self.rows
    }
}

/// The size a terminal starts with, before its card has measured itself.
impl Default for TerminalSize {
    fn default() -> Self {
        Self { cols: 80, rows: 24 }
    }
}

/// An Agent's `ACTIVE` terminal session and its current size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalInfo {
    pub session_id: SessionId,
    pub size: TerminalSize,
}

/// The bytes after a cursor. `next` is the cursor to read from next time.
/// `dropped` counts the bytes after the cursor that the buffer had already
/// discarded, so the reader knows it missed them. `ended` means the session is
/// over and `next` is its end: nothing more will ever come.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerminalSlice {
    pub data: Vec<u8>,
    pub next: u64,
    pub dropped: u64,
    pub ended: bool,
}

/// Ring of the last 1 MiB of one terminal session. Every byte has a monotonic
/// offset from the first one the session produced, so a reader's cursor stays
/// valid when the oldest bytes are dropped.
#[derive(Debug, Default)]
pub struct TerminalBuffer {
    bytes: VecDeque<u8>,
    /// Offset of `bytes[0]`; also the count of bytes dropped so far.
    start: u64,
}

impl TerminalBuffer {
    pub fn push(&mut self, data: &[u8]) {
        let end = self.end() + data.len() as u64;
        self.bytes.extend(data);
        let excess = self.bytes.len().saturating_sub(MAX_BUFFER_BYTES);
        self.bytes.drain(..excess);
        self.start = end - self.bytes.len() as u64;
    }

    /// The offset after the last byte.
    pub fn end(&self) -> u64 {
        self.start + self.bytes.len() as u64
    }

    /// At most `max_bytes` bytes from offset `after` (the start for `None`).
    /// A cursor past the end reads nothing and comes back as the end.
    pub fn since(&self, after: Option<u64>, max_bytes: usize) -> TerminalSlice {
        let wanted = after.unwrap_or(0);
        let from = wanted.max(self.start).min(self.end());
        let skip = usize::try_from(from - self.start).expect("the buffer is smaller than usize");
        let end = skip.saturating_add(max_bytes).min(self.bytes.len());
        let data: Vec<u8> = self.bytes.range(skip..end).copied().collect();
        TerminalSlice {
            next: from + data.len() as u64,
            data,
            dropped: self.start.saturating_sub(wanted),
            ended: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::SequentialIds;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    #[test]
    fn a_size_is_accepted_within_the_documented_range_and_refused_outside_it() {
        for (cols, rows) in [(20, 5), (400, 200), (80, 24), (120, 30)] {
            let size = TerminalSize::parse(cols, rows, &cid()).unwrap();
            assert_eq!((size.cols(), size.rows()), (cols, rows));
        }
        for (cols, rows) in [(0, 24), (80, 0), (19, 24), (80, 4), (401, 24), (80, 201)] {
            let error = TerminalSize::parse(cols, rows, &cid()).unwrap_err();
            assert_eq!(error.code(), "validation.invalid_terminal_size");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(
                error
                    .message()
                    .contains(&format!("{cols} columns by {rows} rows"))
            );
            assert!(error.remediation().unwrap().contains("20-400 columns"));
        }
        assert_eq!(
            (
                TerminalSize::default().cols(),
                TerminalSize::default().rows()
            ),
            (80, 24)
        );
    }

    #[test]
    fn bytes_are_read_by_offset_and_the_cursor_continues_where_the_slice_ended() {
        let mut buffer = TerminalBuffer::default();
        buffer.push(b"hello ");
        buffer.push(b"world");

        let all = buffer.since(None, 1024);
        assert_eq!(all.data, b"hello world");
        assert_eq!((all.next, all.dropped, all.ended), (11, 0, false));

        let first = buffer.since(None, 5);
        assert_eq!((first.data.as_slice(), first.next), (&b"hello"[..], 5));
        let rest = buffer.since(Some(first.next), 1024);
        assert_eq!((rest.data.as_slice(), rest.next), (&b" world"[..], 11));

        let nothing = buffer.since(Some(11), 1024);
        assert_eq!((nothing.data.len(), nothing.next), (0, 11));
        let beyond = buffer.since(Some(500), 1024);
        assert_eq!(
            (beyond.data.len(), beyond.next),
            (0, 11),
            "clamped to the end"
        );
    }

    #[test]
    fn the_oldest_bytes_are_dropped_past_the_limit_and_a_late_reader_is_told() {
        let mut buffer = TerminalBuffer::default();
        let chunk = vec![b'x'; 1024];
        let pushed = MAX_BUFFER_BYTES / chunk.len() + 10;

        for _ in 0..pushed {
            buffer.push(&chunk);
        }

        let all = buffer.since(None, usize::MAX);
        assert_eq!(all.dropped, 10 * 1024);
        assert_eq!(all.data.len(), MAX_BUFFER_BYTES);
        assert_eq!(all.next, buffer.end());
        assert_eq!(buffer.end(), (pushed * 1024) as u64, "offsets never reset");
        assert_eq!(buffer.since(Some(4 * 1024), 8).dropped, 6 * 1024);
        assert_eq!(buffer.since(Some(20 * 1024), 8).dropped, 0);
    }

    #[test]
    fn a_chunk_larger_than_the_buffer_keeps_its_tail_and_counts_the_rest_as_dropped() {
        let mut buffer = TerminalBuffer::default();
        buffer.push(b"head");
        let mut huge = vec![b'a'; MAX_BUFFER_BYTES];
        huge.extend_from_slice(b"tail");

        buffer.push(&huge);

        let all = buffer.since(None, usize::MAX);
        assert_eq!(all.data.len(), MAX_BUFFER_BYTES);
        assert!(all.data.ends_with(b"tail"));
        assert_eq!(
            all.dropped, 8,
            "the 4 bytes before and the 4 that did not fit"
        );
        assert_eq!(buffer.end(), (4 + MAX_BUFFER_BYTES + 4) as u64);
    }
}
