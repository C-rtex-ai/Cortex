//! The console transcripts of the Agents (QA-002): one JSON line per output
//! line in `<data>/transcripts/<agent_id>.jsonl`, appended as lines arrive and
//! cut back to the latest [`MAX_LINES`] once the file holds twice as many.
//! The application hands over lines already redacted. A failure never stops
//! the console: it is logged, at most once per Agent and run.

use std::collections::{HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cortex_domain::ids::{AgentId, CorrelationId};
use cortex_domain::output::bounded;
use cortex_domain::ports::{IdPort, LogLevel, LogPort, LogRecord, TranscriptStore};
use cortex_domain::process::OutputStream;
use serde_json::{Value, json};

const MODULE: &str = "infrastructure.transcripts";
/// The lines kept per Agent.
pub const MAX_LINES: usize = 2_000;

pub struct FileTranscripts {
    dir: PathBuf,
    log: Arc<dyn LogPort>,
    ids: Arc<dyn IdPort>,
    /// Lines in each file this run knows of; a file is cut when it doubles.
    counts: Mutex<HashMap<AgentId, usize>>,
    /// The Agents whose failure was already logged.
    reported: Mutex<HashSet<AgentId>>,
}

impl FileTranscripts {
    pub fn new(dir: PathBuf, log: Arc<dyn LogPort>, ids: Arc<dyn IdPort>) -> Self {
        Self {
            dir,
            log,
            ids,
            counts: Mutex::default(),
            reported: Mutex::default(),
        }
    }

    fn file(&self, agent_id: &AgentId) -> Option<PathBuf> {
        // Ids are generated, but a path is never built from anything else.
        let id = agent_id.as_str();
        let plain = !id.is_empty()
            && id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
        plain.then(|| self.dir.join(format!("{id}.jsonl")))
    }

    fn write(
        &self,
        agent_id: &AgentId,
        file: &Path,
        stream: OutputStream,
        text: &str,
    ) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        let mut line = json!({"stream": stream.as_str(), "text": bounded(text)}).to_string();
        line.push('\n');
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(line.as_bytes())?;
        let mut counts = lock(&self.counts);
        let count = counts
            .entry(agent_id.clone())
            .or_insert_with(|| read_lines(file).len().saturating_sub(1));
        *count += 1;
        if *count > 2 * MAX_LINES {
            let kept = read_lines(file);
            let start = kept.len().saturating_sub(MAX_LINES);
            let mut text = String::new();
            for (stream, line) in &kept[start..] {
                text.push_str(&json!({"stream": stream.as_str(), "text": line}).to_string());
                text.push('\n');
            }
            let partial = file.with_extension("jsonl.partial");
            fs::write(&partial, text)?;
            fs::rename(&partial, file)?;
            *count = kept.len() - start;
        }
        Ok(())
    }

    fn report(&self, agent_id: &AgentId, error: &io::Error) {
        if lock(&self.reported).insert(agent_id.clone()) {
            let correlation_id = CorrelationId::generate(self.ids.as_ref());
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "transcript.not_kept",
                    &correlation_id,
                )
                .field("agent_id", agent_id.as_str())
                .field("cause", error.to_string()),
            );
        }
    }
}

impl TranscriptStore for FileTranscripts {
    fn append(&self, agent_id: &AgentId, stream: OutputStream, text: &str) {
        let Some(file) = self.file(agent_id) else {
            return;
        };
        if let Err(error) = self.write(agent_id, &file, stream, text) {
            self.report(agent_id, &error);
        }
    }

    fn load(&self, agent_id: &AgentId) -> Vec<(OutputStream, String)> {
        let Some(file) = self.file(agent_id) else {
            return Vec::new();
        };
        let mut lines = read_lines(&file);
        let start = lines.len().saturating_sub(MAX_LINES);
        lines.drain(..start);
        lock(&self.counts).insert(agent_id.clone(), lines.len());
        lines
    }

    fn remove(&self, agent_id: &AgentId) {
        lock(&self.counts).remove(agent_id);
        if let Some(file) = self.file(agent_id)
            && let Err(error) = fs::remove_file(&file)
            && error.kind() != io::ErrorKind::NotFound
        {
            self.report(agent_id, &error);
        }
    }
}

/// The lines of a transcript; a line that is not one (a write cut by a
/// crash) is skipped.
fn read_lines(file: &Path) -> Vec<(OutputStream, String)> {
    let Ok(text) = fs::read_to_string(file) else {
        return Vec::new();
    };
    text.lines()
        .filter_map(|line| {
            let value: Value = serde_json::from_str(line).ok()?;
            let stream = match value["stream"].as_str()? {
                "stdout" => OutputStream::Stdout,
                "stderr" => OutputStream::Stderr,
                "event" => OutputStream::Event,
                _ => return None,
            };
            Some((stream, value["text"].as_str()?.to_owned()))
        })
        .collect()
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use cortex_domain::testing::SequentialIds;

    use super::*;

    #[derive(Default)]
    struct Records(Mutex<Vec<LogRecord>>);

    impl LogPort for Records {
        fn log(&self, record: LogRecord) {
            lock(&self.0).push(record);
        }
    }

    fn store(dir: &Path) -> (FileTranscripts, Arc<Records>) {
        let log = Arc::new(Records::default());
        let transcripts = FileTranscripts::new(
            dir.join("transcripts"),
            log.clone(),
            Arc::new(SequentialIds::new("t")),
        );
        (transcripts, log)
    }

    fn agent() -> AgentId {
        AgentId::from_string("agent-1")
    }

    #[test]
    fn lines_survive_a_new_store_in_order_with_their_stream() {
        let dir = tempfile::tempdir().unwrap();
        let (first, _) = store(dir.path());
        first.append(&agent(), OutputStream::Stdout, "hello");
        first.append(&agent(), OutputStream::Stderr, "careful");

        let (second, _) = store(dir.path());

        assert_eq!(
            second.load(&agent()),
            [
                (OutputStream::Stdout, "hello".to_owned()),
                (OutputStream::Stderr, "careful".to_owned()),
            ]
        );
        assert!(second.load(&AgentId::from_string("agent-2")).is_empty());
    }

    #[test]
    fn a_feed_event_line_comes_back_as_an_event_with_its_json_intact() {
        let dir = tempfile::tempdir().unwrap();
        let (first, _) = store(dir.path());
        let entry = r#"{"kind":"tool","call_id":"c1","tool":"read","target":"a \"b\".rs","at":"2026-01-01T00:00:00.000Z"}"#;
        first.append(&agent(), OutputStream::Stdout, "text");
        first.append(&agent(), OutputStream::Event, entry);

        let (second, _) = store(dir.path());

        assert_eq!(
            second.load(&agent()),
            [
                (OutputStream::Stdout, "text".to_owned()),
                (OutputStream::Event, entry.to_owned()),
            ]
        );
    }

    #[test]
    fn the_file_is_cut_back_to_the_latest_lines_and_a_broken_line_is_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let (transcripts, _) = store(dir.path());
        for index in 0..=2 * MAX_LINES {
            transcripts.append(&agent(), OutputStream::Stdout, &format!("line {index}"));
        }
        let file = dir.path().join("transcripts").join("agent-1.jsonl");
        let mut text = fs::read_to_string(&file).unwrap();
        text.push_str("{\"stream\": \"stdo");
        fs::write(&file, text).unwrap();

        let kept = transcripts.load(&agent());

        assert_eq!(kept.len(), MAX_LINES);
        assert_eq!(kept.last().unwrap().1, format!("line {}", 2 * MAX_LINES));
        assert!(fs::read_to_string(&file).unwrap().lines().count() <= MAX_LINES + 1);
    }

    #[test]
    fn removing_an_agent_deletes_its_transcript_and_an_odd_id_touches_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let (transcripts, log) = store(dir.path());
        transcripts.append(&agent(), OutputStream::Stdout, "hello");

        transcripts.remove(&agent());
        transcripts.remove(&agent());
        transcripts.append(&AgentId::from_string("..\\evil"), OutputStream::Stdout, "x");

        assert!(transcripts.load(&agent()).is_empty());
        assert_eq!(
            fs::read_dir(dir.path().join("transcripts"))
                .unwrap()
                .count(),
            0
        );
        assert!(lock(&log.0).is_empty(), "nothing failed");
    }
}
