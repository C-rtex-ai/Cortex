//! Output of an Agent's sessions (`agent.output`, Plan §18.7): kept off the
//! synchronous Event Bus, in a bounded ring buffer read by cursor. The
//! application also hands each line to a `TranscriptStore`, so the console
//! shows it after a restart (QA-002).

use std::collections::VecDeque;

use crate::process::OutputStream;
use crate::time::Timestamp;

/// Text kept per Agent; the oldest lines go first when it is exceeded.
const MAX_BUFFER_BYTES: usize = 256 * 1024;
/// A longer line is cut and marked.
const MAX_LINE_BYTES: usize = 8 * 1024;
pub(crate) const TRUNCATION_MARKER: &str = " [... truncated]";

/// One line, numbered in arrival order across the Agent's sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputLine {
    pub seq: u64,
    pub stream: OutputStream,
    pub text: String,
    /// When Cortex received it; `None` for a line seeded from the transcript
    /// after a restart, which did not keep the time.
    pub at: Option<Timestamp>,
}

/// The lines after a cursor. `dropped` counts the lines after the cursor that
/// the buffer had already discarded, so the reader knows it missed them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutputSlice {
    pub lines: Vec<OutputLine>,
    pub dropped: u64,
}

#[derive(Debug, Default)]
pub struct OutputBuffer {
    lines: VecDeque<OutputLine>,
    bytes: usize,
    next_seq: u64,
}

impl OutputBuffer {
    pub fn push(&mut self, stream: OutputStream, text: &str) {
        self.append(stream, text, None);
    }

    /// [`Self::push`] for a line received at `at`.
    pub fn push_at(&mut self, stream: OutputStream, text: &str, at: Timestamp) {
        self.append(stream, text, Some(at));
    }

    fn append(&mut self, stream: OutputStream, text: &str, at: Option<Timestamp>) {
        let text = bounded(text);
        self.bytes += text.len();
        self.lines.push_back(OutputLine {
            seq: self.next_seq,
            stream,
            text,
            at,
        });
        self.next_seq += 1;
        while self.bytes > MAX_BUFFER_BYTES {
            let Some(oldest) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= oldest.text.len();
        }
    }

    /// The lines whose `seq` is greater than `after`; all of them for `None`.
    pub fn since(&self, after: Option<u64>) -> OutputSlice {
        let first_wanted = after.map_or(0, |seq| seq.saturating_add(1));
        let first_kept = self.lines.front().map_or(self.next_seq, |line| line.seq);
        OutputSlice {
            lines: self
                .lines
                .iter()
                .filter(|line| line.seq >= first_wanted)
                .cloned()
                .collect(),
            dropped: first_kept.saturating_sub(first_wanted),
        }
    }
}

/// `text` cut to the length of a line the buffer keeps, and marked.
pub fn bounded(text: &str) -> String {
    if text.len() <= MAX_LINE_BYTES {
        return text.to_owned();
    }
    let mut end = MAX_LINE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{TRUNCATION_MARKER}", &text[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_streams_apart_and_reads_from_a_cursor() {
        let mut buffer = OutputBuffer::default();
        buffer.push(OutputStream::Stdout, "hello");
        buffer.push(OutputStream::Stderr, "warning");
        buffer.push(OutputStream::Stdout, "bye");

        let all = buffer.since(None);
        let read: Vec<_> = all
            .lines
            .iter()
            .map(|line| (line.seq, line.stream, line.text.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (0, OutputStream::Stdout, "hello"),
                (1, OutputStream::Stderr, "warning"),
                (2, OutputStream::Stdout, "bye"),
            ]
        );
        assert_eq!(all.dropped, 0);
        assert_eq!(buffer.since(Some(1)).lines.len(), 1);
        assert!(buffer.since(Some(2)).lines.is_empty());
    }

    #[test]
    fn a_line_keeps_the_time_it_arrived_and_a_seeded_one_has_none() {
        let mut buffer = OutputBuffer::default();
        buffer.push(OutputStream::Stdout, "seeded");
        buffer.push_at(OutputStream::Event, "{}", Timestamp::from_unix_millis(7));

        let lines = buffer.since(None).lines;

        assert_eq!(lines[0].at, None);
        assert_eq!(lines[1].at, Some(Timestamp::from_unix_millis(7)));
        assert_eq!(lines[1].stream, OutputStream::Event);
        assert_eq!(buffer.since(Some(0)).lines.len(), 1, "same cursor semantics");
    }

    #[test]
    fn a_line_over_the_limit_is_cut_on_a_char_boundary_and_marked() {
        let mut buffer = OutputBuffer::default();
        let long = "é".repeat(MAX_LINE_BYTES);

        buffer.push(OutputStream::Stdout, &long);

        let text = &buffer.since(None).lines[0].text;
        assert!(text.ends_with(TRUNCATION_MARKER));
        assert!(text.len() <= MAX_LINE_BYTES + TRUNCATION_MARKER.len());
        assert!(long.starts_with(text.trim_end_matches(TRUNCATION_MARKER)));
    }

    #[test]
    fn the_oldest_lines_are_dropped_past_the_limit_and_a_late_reader_is_told() {
        let mut buffer = OutputBuffer::default();
        let line = "x".repeat(1024);
        let pushed = MAX_BUFFER_BYTES / line.len() + 10;

        for _ in 0..pushed {
            buffer.push(OutputStream::Stdout, &line);
        }

        let all = buffer.since(None);
        assert_eq!(all.dropped, 10);
        assert_eq!(all.lines.len(), pushed - 10);
        assert_eq!(all.lines[0].seq, 10);
        assert_eq!(all.lines.last().unwrap().seq, pushed as u64 - 1);
        assert_eq!(buffer.since(Some(4)).dropped, 5);
        assert_eq!(buffer.since(Some(20)).dropped, 0);
    }
}
