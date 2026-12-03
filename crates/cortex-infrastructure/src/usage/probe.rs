//! Asks a CLI's status line for a snapshot at Cortex's start (ADR 0053).
//!
//! The status line is how Claude Code and Antigravity hand over their limits,
//! and they call it only while an interactive session runs. When the snapshot
//! is older than it stays fresh, the probe starts the CLI in a hidden terminal
//! session of the runtime, answers its folder-trust question, sends one minimal
//! message to a cheap model, waits until the bridge wrote a new snapshot and
//! ends the session. It spends a little of the plan's quota and runs the
//! person's hooks: the person chose that on 2026-11-21.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use cortex_domain::agent::{AgentConfig, AgentRole, InteractionMode};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ports::{ClockPort, FilesystemPort, IdPort};
use cortex_domain::redaction::strip_terminal;
use cortex_domain::runtime::{
    AgentRuntime, RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeStartRequest,
};
use cortex_domain::terminal::TerminalSize;
use serde_json::Value;

/// The CLI draws its interface and the question within this time.
const READY_TIMEOUT: Duration = Duration::from_secs(60);
/// From the start until the bridge has written a snapshot.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(120);
/// The console is quiet this long before the message is typed: the CLI
/// finished drawing and takes input.
const QUIET_BEFORE_PROMPT: Duration = Duration::from_millis(2500);
const POLL: Duration = Duration::from_millis(500);
/// Between two keys of an answer: the dialog redraws its selection first.
const KEY_PAUSE: Duration = Duration::from_millis(400);
/// The text of the folder-trust question, in the wordings seen so far, without
/// spaces: the CLIs draw words apart by cursor moves, which leave none.
const TRUST_MARKERS: [&str; 6] = [
    "trustthisfolder",
    "trustthefilesinthisfolder",
    "oneyoutrust",
    "trustthisworkspace",
    "trusttheworkspace",
    "trustthisdirectory",
];
const WINDOW_BYTES: usize = 4096;

pub struct StatusLineProbe {
    pub runtime: Arc<dyn AgentRuntime>,
    /// The file the bridge writes (`observed_at` in seconds).
    pub snapshot: PathBuf,
    /// The folder the CLI runs in; the trust question is answered for it once.
    pub work_dir: PathBuf,
    /// A cheap model; `None` keeps the CLI's own.
    pub model: Option<&'static str>,
    pub message: &'static str,
    /// What is typed to say yes to the folder-trust question: Claude Code
    /// selects "No, exit" by default, so it needs a move down first.
    pub trust_keys: &'static [&'static [u8]],
    pub fresh_for: Duration,
    /// Where the session is kept while it runs, so the Core can end it.
    pub sessions: Arc<ProbeSessions>,
}

/// The probe sessions still running. The Core ends them when it stops: a
/// probe left alone kept a closed Cortex alive, without a window, until its
/// CLI ended up to three minutes later (QA B-02).
#[derive(Default)]
pub struct ProbeSessions {
    /// Whether the Core stopped, and the sessions running now.
    running: Mutex<(bool, Vec<Arc<dyn RuntimeSession>>)>,
}

impl ProbeSessions {
    /// Ends every probe session and refuses new ones.
    pub fn stop_all(&self, correlation_id: &CorrelationId) {
        let sessions = {
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            running.0 = true;
            std::mem::take(&mut running.1)
        };
        for session in sessions {
            let _ = session.stop(correlation_id);
        }
    }

    fn stopped(&self) -> bool {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    /// Keeps `session` until `release`; `false` once the Core stopped.
    fn hold(&self, session: &Arc<dyn RuntimeSession>) -> bool {
        let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
        if running.0 {
            return false;
        }
        running.1.push(Arc::clone(session));
        true
    }

    fn release(&self, session: &Arc<dyn RuntimeSession>) {
        self.running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .retain(|held| !Arc::ptr_eq(held, session));
    }
}

/// The Core stopped while the probe ran.
pub const PROBE_CANCELLED: &str = "usage.probe_cancelled";

fn cancelled(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        PROBE_CANCELLED,
        ErrorCategory::Internal,
        "Cortex stopped before the status line wrote a snapshot",
        correlation_id,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeOutcome {
    /// The snapshot was recent: no CLI was started.
    Fresh,
    /// The bridge wrote a new snapshot.
    Updated,
}

/// What the console showed since the last answer, lowercase and without spaces,
/// and when it last drew.
struct Screen {
    seen: Mutex<(String, Instant)>,
}

impl RuntimeEventSink for Screen {
    fn on_event(&self, event: RuntimeEvent) {
        if let RuntimeEvent::Terminal(bytes) = event {
            let text = strip_terminal(&String::from_utf8_lossy(&bytes)).to_lowercase();
            let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
            seen.0.extend(text.chars().filter(|c| !c.is_whitespace()));
            if seen.0.len() > WINDOW_BYTES {
                let mut cut = seen.0.len() - WINDOW_BYTES;
                while !seen.0.is_char_boundary(cut) {
                    cut += 1;
                }
                seen.0.drain(..cut);
            }
            seen.1 = Instant::now();
        }
    }
}

impl Screen {
    /// Whether the trust question is on the screen; it is forgotten once seen.
    fn take_trust_question(&self) -> bool {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let found = TRUST_MARKERS.iter().any(|marker| seen.0.contains(marker));
        if found {
            seen.0.clear();
        }
        found
    }

    fn quiet_for(&self) -> Duration {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .1
            .elapsed()
    }
}

impl StatusLineProbe {
    pub fn run(
        &self,
        filesystem: &dyn FilesystemPort,
        clock: &dyn ClockPort,
        ids: &dyn IdPort,
        correlation_id: &CorrelationId,
    ) -> Result<ProbeOutcome, CortexError> {
        let before = filesystem.read_file(&self.snapshot, correlation_id)?;
        if let Some(observed_at) = before.as_deref().and_then(observed_at_seconds) {
            let age_ms = clock.now().as_unix_millis() - observed_at * 1000;
            if age_ms <= i64::try_from(self.fresh_for.as_millis()).unwrap_or(i64::MAX) {
                return Ok(ProbeOutcome::Fresh);
            }
        }
        if self.sessions.stopped() {
            return Err(cancelled(correlation_id));
        }
        filesystem.create_dir_all(&self.work_dir, correlation_id)?;
        let mut entries = std::collections::BTreeMap::new();
        if let Some(model) = self.model {
            entries.insert("model".to_owned(), model.to_owned());
        }
        let screen = Arc::new(Screen {
            seen: Mutex::new((String::new(), Instant::now())),
        });
        let session: Arc<dyn RuntimeSession> = Arc::from(self.runtime.start(
            RuntimeStartRequest {
                session_id: SessionId::generate(ids),
                agent_id: AgentId::generate(ids),
                working_dir: self.work_dir.clone(),
                config: AgentConfig::parse(entries, correlation_id)?,
                interaction: InteractionMode::Terminal,
                role: AgentRole::Worker,
                terminal_size: TerminalSize::default(),
                environment: Vec::new(),
                skills: Vec::new(),
            },
            screen.clone(),
            correlation_id,
        )?);
        if !self.sessions.hold(&session) {
            let _ = session.stop(correlation_id);
            return Err(cancelled(correlation_id));
        }
        let outcome = (|| {
            session.wait_ready(READY_TIMEOUT, correlation_id)?;
            let terminal = session.terminal().ok_or_else(|| {
                CortexError::new(
                    "usage.probe_no_terminal",
                    ErrorCategory::Internal,
                    "The runtime gave no terminal to the status-line probe",
                    correlation_id,
                )
            })?;
            let deadline = Instant::now() + SNAPSHOT_TIMEOUT;
            let mut sent = false;
            while Instant::now() < deadline {
                if self.sessions.stopped() {
                    return Err(cancelled(correlation_id));
                }
                let now = filesystem.read_file(&self.snapshot, correlation_id)?;
                if now.is_some() && now != before {
                    return Ok(ProbeOutcome::Updated);
                }
                if screen.take_trust_question() {
                    for keys in self.trust_keys {
                        terminal.write(keys, correlation_id)?;
                        std::thread::sleep(KEY_PAUSE);
                    }
                } else if !sent && screen.quiet_for() >= QUIET_BEFORE_PROMPT {
                    terminal.write(format!("{}\r", self.message).as_bytes(), correlation_id)?;
                    sent = true;
                }
                std::thread::sleep(POLL);
            }
            Err(CortexError::new(
                "usage.probe_timeout",
                ErrorCategory::Integration,
                format!(
                    "The status line wrote no snapshot within {} s",
                    SNAPSHOT_TIMEOUT.as_secs()
                ),
                correlation_id,
            ))
        })();
        self.sessions.release(&session);
        let _ = session.stop(correlation_id);
        outcome
    }
}

fn observed_at_seconds(bytes: &[u8]) -> Option<i64> {
    serde_json::from_slice::<Value>(bytes).ok()?["observed_at"].as_i64()
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use cortex_domain::ids::ProcessId;
    use cortex_domain::process::ProcessExit;
    use cortex_domain::testing::SequentialIds;

    use super::*;

    /// A session that only counts its stops.
    #[derive(Default)]
    struct Counted(AtomicUsize);

    impl RuntimeSession for Counted {
        fn process_id(&self) -> Option<ProcessId> {
            None
        }
        fn wait_ready(&self, _: Duration, _: &CorrelationId) -> Result<(), CortexError> {
            Ok(())
        }
        fn send(&self, _: &str, _: &CorrelationId) -> Result<(), CortexError> {
            Ok(())
        }
        fn stop(&self, _: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(None)
        }
    }

    /// QA B-02: a probe left running kept a closed Cortex alive until its CLI ended.
    #[test]
    fn the_core_stops_the_probes_that_run_and_refuses_new_ones() {
        let cid = CorrelationId::generate(&SequentialIds::new("probe"));
        let sessions = ProbeSessions::default();
        let running = Arc::new(Counted::default());
        let finished = Arc::new(Counted::default());
        let held: Arc<dyn RuntimeSession> = running.clone();
        let released: Arc<dyn RuntimeSession> = finished.clone();
        assert!(sessions.hold(&held));
        assert!(sessions.hold(&released));
        sessions.release(&released);

        sessions.stop_all(&cid);

        assert_eq!(running.0.load(Ordering::SeqCst), 1);
        assert_eq!(finished.0.load(Ordering::SeqCst), 0, "a finished probe is not stopped again");
        assert!(sessions.stopped());
        let late: Arc<dyn RuntimeSession> = Arc::new(Counted::default());
        assert!(!sessions.hold(&late), "no probe starts once the Core stopped");
    }

    #[test]
    fn the_trust_question_is_found_across_reads_and_forgotten_once_seen() {
        let screen = Screen {
            seen: Mutex::new((String::new(), Instant::now())),
        };
        screen.on_event(RuntimeEvent::Terminal(
            b"Welcome. Do you Trust this".to_vec(),
        ));
        assert!(!screen.take_trust_question());
        screen.on_event(RuntimeEvent::Terminal(b"\x1b[1mfolder\x1b[0m?".to_vec()));
        assert!(screen.take_trust_question());
        assert!(!screen.take_trust_question());
    }

    #[test]
    fn observed_at_is_read_from_the_snapshot() {
        assert_eq!(
            observed_at_seconds(br#"{"observed_at":1795287725,"rate_limits":{}}"#),
            Some(1795287725)
        );
        assert_eq!(observed_at_seconds(b"not json"), None);
    }
}
