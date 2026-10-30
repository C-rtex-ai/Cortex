//! The folder-trust question Claude Code asks in its terminal before it
//! takes any input (QA-001). A terminal session is live as soon as the CLI
//! draws, so its Agent is `READY` while the CLI still waits for that answer,
//! and an instruction typed into the console would answer it. This watch
//! reads the terminal's bytes on their way to the Core and reports the
//! question each time the CLI draws it; the Core forgets it once the user
//! types Enter or Esc into the terminal.

use std::sync::{Arc, Mutex, PoisonError};

use cortex_domain::redaction::strip_terminal;
use cortex_domain::runtime::{RuntimeEvent, RuntimeEventSink, TerminalPrompt};

/// The text of the question, in any of the CLI's wordings seen so far.
const MARKERS: [&str; 2] = ["trust this folder", "trust the files in this folder"];
/// The latest text kept to find a marker split across two reads.
const WINDOW_BYTES: usize = 4096;

pub(crate) struct TrustPromptWatch {
    inner: Arc<dyn RuntimeEventSink>,
    seen: Mutex<String>,
}

impl TrustPromptWatch {
    pub(crate) fn new(inner: Arc<dyn RuntimeEventSink>) -> Self {
        Self {
            inner,
            seen: Mutex::default(),
        }
    }

    /// Whether the text read so far shows the question; a drawn question is
    /// reported once, and the text kept starts over.
    fn shows_question(&self, bytes: &[u8]) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let text = strip_terminal(&String::from_utf8_lossy(bytes)).to_lowercase();
        // The CLI draws words apart by cursor moves as well as by spaces.
        for word in text.split_whitespace() {
            seen.push_str(word);
            seen.push(' ');
        }
        if seen.len() > WINDOW_BYTES {
            let mut cut = seen.len() - WINDOW_BYTES;
            while !seen.is_char_boundary(cut) {
                cut += 1;
            }
            seen.drain(..cut);
        }
        let found = MARKERS.iter().any(|marker| seen.contains(marker));
        if found {
            seen.clear();
        }
        found
    }
}

impl RuntimeEventSink for TrustPromptWatch {
    fn on_event(&self, event: RuntimeEvent) {
        let asked = matches!(&event, RuntimeEvent::Terminal(bytes) if self.shows_question(bytes));
        self.inner.on_event(event);
        if asked {
            self.inner
                .on_event(RuntimeEvent::TerminalPrompt(TerminalPrompt::TrustFolder));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Recorder(Mutex<Vec<RuntimeEvent>>);

    impl RuntimeEventSink for Recorder {
        fn on_event(&self, event: RuntimeEvent) {
            self.0.lock().unwrap().push(event);
        }
    }

    fn watch() -> (TrustPromptWatch, Arc<Recorder>) {
        let recorder = Arc::new(Recorder::default());
        (TrustPromptWatch::new(recorder.clone()), recorder)
    }

    fn prompts(recorder: &Recorder) -> usize {
        recorder
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|event| matches!(event, RuntimeEvent::TerminalPrompt(_)))
            .count()
    }

    /// How Claude Code 2.1.312 draws the question: colours, cursor moves,
    /// and lines split across reads.
    const DRAWN: [&[u8]; 3] = [
        b"\x1b[2K\x1b[1G\x1b[1mAccessing workspace\x1b[22m\r\n Claude Code'll be able to read, edit, \
          and execute files here. Review what's in this folder first.\r\n\x1b[2K",
        b"\x1b[38;5;153m\xe2\x9d\xaf\x1b[39m 1. Yes, I \x1b[1mtrust\x1b[22m this ",
        b"folder\r\n  2. No, exit\r\n\x1b[2mEnter to confirm \xc2\xb7 Esc to cancel\x1b[22m\r\n",
    ];

    #[test]
    fn the_question_is_reported_after_its_bytes_once_per_drawing() {
        let (watch, recorder) = watch();

        for bytes in DRAWN {
            watch.on_event(RuntimeEvent::Terminal(bytes.to_vec()));
        }

        let events = recorder.0.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, RuntimeEvent::Terminal(_)))
                .count(),
            3,
            "every byte still reaches the Core"
        );
        assert!(matches!(
            events.last(),
            Some(RuntimeEvent::TerminalPrompt(TerminalPrompt::TrustFolder))
        ));
        drop(events);
        assert_eq!(prompts(&recorder), 1);
    }

    #[test]
    fn a_marker_split_across_reads_is_found_and_other_output_is_not_a_question() {
        let (watch, recorder) = watch();
        watch.on_event(RuntimeEvent::Terminal(b"I \x1b[1mtrust".to_vec()));
        watch.on_event(RuntimeEvent::Terminal(
            b"\x1b[22m\x1b[1C this   folder".to_vec(),
        ));
        assert_eq!(prompts(&recorder), 1);

        watch.on_event(RuntimeEvent::Terminal(
            b"> Welcome to Claude Code\r\n".to_vec(),
        ));
        watch.on_event(RuntimeEvent::Output {
            stream: cortex_domain::process::OutputStream::Stdout,
            text: "trust this folder".to_owned(),
        });
        assert_eq!(prompts(&recorder), 1, "only the terminal is watched");
    }
}
