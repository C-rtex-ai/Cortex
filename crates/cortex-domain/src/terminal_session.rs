//! The session of a runtime in terminal mode (ADR 0006), shared by every
//! adapter that declares `interactive_terminal`: the CLI's own interface in a
//! pseudoconsole, in the session's single process.
//!
//! An adapter decides what is specific to its CLI (the executable, its
//! command line and environment) and hands the [`ProcessSpec`] to
//! [`start_terminal_session`]; everything else is here, so no adapter keeps a
//! copy of it:
//!
//! - readiness is the first byte the console prints, not a protocol answer; a
//!   process that ends first fails the start with its exit code, and one that
//!   prints nothing within the timeout fails it too;
//! - the console's raw bytes are `RuntimeEvent::Terminal`, in order, never
//!   split into lines or interpreted; the exit is reported once, last;
//! - `terminal()` writes to and resizes the console through the
//!   [`ProcessHandle`]; `stop` is the Process Manager's two-phase stop;
//! - `send` and `interrupt` are refused with `runtime.unsupported_in_terminal_mode`:
//!   the terminal is the interface.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::error::{CortexError, ErrorCategory};
use crate::ids::{CorrelationId, ProcessId};
use crate::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use crate::process::{OutputStream, ProcessExit, ProcessIo, ProcessSpec};
use crate::runtime::{
    ABORT_GRACE, RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeTerminal,
    unsupported_in_terminal_mode,
};
use crate::terminal::TerminalSize;

/// How long the cooperative stop (closing the console) gets before the
/// process tree is ended.
const STOP_GRACE: Duration = Duration::from_secs(5);

/// What the session says about its CLI when it fails.
#[derive(Debug, Clone, Copy)]
pub struct TerminalCli {
    /// The CLI's name for people, e.g. "Codex".
    pub name: &'static str,
    /// What the person does when the CLI does not start: how to run it by hand.
    pub remediation: &'static str,
}

/// Launches `spec` in a pseudoconsole of `size` (whatever `spec.io` said) and
/// returns the terminal session over it. The process is launched, not yet
/// ready: `wait_ready` says when it draws.
pub fn start_terminal_session(
    processes: &dyn ProcessPort,
    cli: TerminalCli,
    mut spec: ProcessSpec,
    size: TerminalSize,
    events: Arc<dyn RuntimeEventSink>,
    correlation_id: &CorrelationId,
) -> Result<Box<dyn RuntimeSession>, CortexError> {
    spec.io = ProcessIo::PseudoConsole(size);
    let observer = Arc::new(Console::new(events));
    let process = processes.spawn(spec, observer.clone(), correlation_id)?;
    Ok(Box::new(TerminalSession {
        cli,
        process,
        console: observer,
    }))
}

/// Startup progress of a terminal session.
#[derive(Debug, Clone, Copy)]
enum Readiness {
    Waiting,
    Ready,
    Exited(ProcessExit),
}

/// Reads the session's console, on Process Manager threads.
struct Console {
    events: Arc<dyn RuntimeEventSink>,
    readiness: Mutex<Readiness>,
    changed: Condvar,
}

impl Console {
    fn new(events: Arc<dyn RuntimeEventSink>) -> Self {
        Self {
            events,
            readiness: Mutex::new(Readiness::Waiting),
            changed: Condvar::new(),
        }
    }

    /// Records the outcome of the startup unless one is already known.
    fn settle(&self, outcome: Readiness) {
        let mut readiness = lock(&self.readiness);
        if matches!(*readiness, Readiness::Waiting) {
            *readiness = outcome;
            self.changed.notify_all();
        }
    }
}

impl ProcessObserver for Console {
    /// A console has no lines: its output is `on_terminal_output`.
    fn on_output(&self, _stream: OutputStream, _line: &str) {}

    /// The console printed something: the CLI is up and drawing its
    /// interface. The bytes reach the Core before the session is ready, so
    /// what the user sees from the first moment is already kept.
    fn on_terminal_output(&self, bytes: &[u8]) {
        self.events.on_event(RuntimeEvent::Terminal(bytes.to_vec()));
        self.settle(Readiness::Ready);
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.settle(Readiness::Exited(*exit));
        self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
    }
}

struct TerminalSession {
    cli: TerminalCli,
    process: Box<dyn ProcessHandle>,
    console: Arc<Console>,
}

impl RuntimeSession for TerminalSession {
    fn process_id(&self) -> Option<ProcessId> {
        Some(self.process.process_id().clone())
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let readiness = lock(&self.console.readiness);
        let (readiness, _) = self
            .console
            .changed
            .wait_timeout_while(readiness, timeout, |readiness| {
                matches!(readiness, Readiness::Waiting)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let outcome = *readiness;
        drop(readiness);
        let name = self.cli.name;
        let message = match outcome {
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => format!(
                "{name} did not draw its terminal within {} s",
                timeout.as_secs()
            ),
            Readiness::Exited(exit) => {
                let code = exit
                    .exit_code
                    .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
                format!("{name} exited during startup (exit code {code})")
            }
        };
        Err(CortexError::new(
            "runtime.start_failed",
            ErrorCategory::Integration,
            message,
            correlation_id,
        )
        .with_remediation(self.cli.remediation))
    }

    fn send(&self, _input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Err(unsupported_in_terminal_mode(correlation_id))
    }

    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Err(unsupported_in_terminal_mode(correlation_id))
    }

    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        Some(self)
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(STOP_GRACE, correlation_id).map(Some)
    }

    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.process.stop(ABORT_GRACE, correlation_id).map(Some)
    }
}

impl RuntimeTerminal for TerminalSession {
    fn write(&self, bytes: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.process.write_stdin(bytes, correlation_id)
    }

    fn resize(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.process.resize_terminal(size, correlation_id)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::ids::{AgentId, SessionId};
    use crate::process::{OrphanReconciliation, ProcessOwner, ProcessSnapshot, ProcessState};
    use crate::testing::{FakeExit, FakeProcessPort, SequentialIds};

    const CLI: TerminalCli = TerminalCli {
        name: "Fakecli",
        remediation: "Run `fakecli` in a terminal.",
    };

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    #[derive(Default)]
    struct RecordingSink(Mutex<Vec<RuntimeEvent>>);

    impl RecordingSink {
        fn events(&self) -> Vec<RuntimeEvent> {
            lock(&self.0).clone()
        }
    }

    impl RuntimeEventSink for RecordingSink {
        fn on_event(&self, event: RuntimeEvent) {
            lock(&self.0).push(event);
        }
    }

    type Spawn = dyn Fn(
            ProcessSpec,
            Arc<dyn ProcessObserver>,
            &CorrelationId,
        ) -> Result<Box<dyn ProcessHandle>, CortexError>
        + Send
        + Sync;

    /// A Process Manager whose launches the test decides.
    struct ScriptedPort(Box<Spawn>);

    impl ProcessPort for ScriptedPort {
        fn spawn(
            &self,
            spec: ProcessSpec,
            observer: Arc<dyn ProcessObserver>,
            correlation_id: &CorrelationId,
        ) -> Result<Box<dyn ProcessHandle>, CortexError> {
            (self.0)(spec, observer, correlation_id)
        }

        fn processes(&self) -> Vec<ProcessSnapshot> {
            Vec::new()
        }

        fn reconcile_orphans(
            &self,
            _correlation_id: &CorrelationId,
        ) -> Result<OrphanReconciliation, CortexError> {
            Ok(OrphanReconciliation::default())
        }
    }

    fn spec() -> ProcessSpec {
        ProcessSpec {
            executable: PathBuf::from("fakecli.exe"),
            args: vec!["--flag".to_owned()],
            working_dir: PathBuf::from("project"),
            environment: Vec::new(),
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
            options: Default::default(),
            io: ProcessIo::Pipes,
        }
    }

    fn start(
        processes: &FakeProcessPort,
        size: TerminalSize,
    ) -> (Box<dyn RuntimeSession>, Arc<RecordingSink>) {
        let sink = Arc::new(RecordingSink::default());
        let session =
            start_terminal_session(processes, CLI, spec(), size, sink.clone(), &cid()).unwrap();
        (session, sink)
    }

    fn running() -> FakeProcessPort {
        let processes = FakeProcessPort::new();
        processes.set_exit(FakeExit::Hang);
        processes
    }

    #[test]
    fn the_cli_runs_in_a_console_of_the_requested_size_whatever_the_spec_said() {
        let processes = running();
        let size = TerminalSize::parse(132, 43, &cid()).unwrap();

        let (session, _) = start(&processes, size);

        let launched = processes.launches();
        assert_eq!(launched[0].io, ProcessIo::PseudoConsole(size));
        assert_eq!(launched[0].args, ["--flag"], "the adapter's command line");
        assert_eq!(processes.console_size(), Some(size));
        assert!(session.terminal().is_some());
        assert!(session.process_id().is_some());
    }

    #[test]
    fn a_failed_launch_is_the_process_managers_error() {
        let refusing = ScriptedPort(Box::new(|_, _, correlation_id| {
            Err(CortexError::new(
                "process.spawn_failed",
                ErrorCategory::Integration,
                "no console",
                correlation_id,
            ))
        }));

        let error = start_terminal_session(
            &refusing,
            CLI,
            spec(),
            TerminalSize::default(),
            Arc::new(RecordingSink::default()),
            &cid(),
        )
        .err()
        .unwrap();

        assert_eq!(error.code(), "process.spawn_failed");
    }

    #[test]
    fn it_is_ready_on_the_first_bytes_and_they_reach_the_core_in_order_as_raw_bytes() {
        let processes = running();
        let (session, sink) = start(&processes, TerminalSize::default());

        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
        session
            .terminal()
            .unwrap()
            .write(b" and more", &cid())
            .unwrap();

        assert_eq!(
            sink.events(),
            [
                RuntimeEvent::Terminal(b"\x1b[2J> ".to_vec()),
                RuntimeEvent::Terminal(b" and more".to_vec()),
            ],
            "raw bytes, in order, and no lines"
        );
    }

    #[test]
    fn a_console_that_prints_nothing_fails_the_start_after_the_timeout_with_how_to_run_the_cli() {
        // The fake port draws a screen for a console; a pipe process draws nothing.
        let fake = FakeProcessPort::new();
        fake.set_exit(FakeExit::Hang);
        let silent = ScriptedPort(Box::new(move |mut spec, observer, correlation_id| {
            spec.io = ProcessIo::Pipes;
            fake.spawn(spec, observer, correlation_id)
        }));
        let sink = Arc::new(RecordingSink::default());
        let session = start_terminal_session(
            &silent,
            CLI,
            spec(),
            TerminalSize::default(),
            sink.clone(),
            &cid(),
        )
        .unwrap();

        let error = session
            .wait_ready(Duration::from_millis(10), &cid())
            .unwrap_err();

        assert_eq!(error.code(), "runtime.start_failed");
        assert!(
            error
                .message()
                .contains("Fakecli did not draw its terminal")
        );
        assert_eq!(error.remediation(), Some("Run `fakecli` in a terminal."));
        assert!(sink.events().is_empty());
    }

    #[test]
    fn a_console_that_exits_before_drawing_fails_the_start_with_its_exit_code() {
        let processes = FakeProcessPort::new();
        processes.set_exit(FakeExit::Code(2));

        let (session, sink) = start(&processes, TerminalSize::default());

        let error = session
            .wait_ready(Duration::from_secs(5), &cid())
            .unwrap_err();
        assert_eq!(error.code(), "runtime.start_failed");
        assert_eq!(
            error.message(),
            "Fakecli exited during startup (exit code 2)"
        );
        assert_eq!(error.remediation(), Some("Run `fakecli` in a terminal."));
        assert_eq!(
            sink.events(),
            [RuntimeEvent::Exited(Some(ProcessExit {
                state: ProcessState::Crashed,
                exit_code: Some(2),
            }))],
            "the exit is reported, and no bytes were drawn"
        );
    }

    #[test]
    fn it_types_and_resizes_through_the_process_and_takes_no_structured_input() {
        let processes = running();
        let (session, sink) = start(&processes, TerminalSize::default());
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();
        let terminal = session.terminal().unwrap();
        let resized = TerminalSize::parse(100, 30, &cid()).unwrap();

        terminal.write(b"/help\r", &cid()).unwrap();
        terminal.resize(resized, &cid()).unwrap();
        let sent = session.send("hello", &cid()).unwrap_err();
        let interrupted = session.interrupt(&cid()).unwrap_err();

        assert_eq!(processes.console_size(), Some(resized));
        assert_eq!(sent.code(), "runtime.unsupported_in_terminal_mode");
        assert_eq!(interrupted.code(), "runtime.unsupported_in_terminal_mode");
        let printed: Vec<RuntimeEvent> = sink.events();
        assert_eq!(
            printed.last(),
            Some(&RuntimeEvent::Terminal(b"/help\r".to_vec())),
            "nothing else was typed"
        );
    }

    #[test]
    fn stop_ends_the_process_reports_the_exit_once_last_and_leaves_a_terminal_that_takes_nothing() {
        let processes = running();
        let (session, sink) = start(&processes, TerminalSize::default());
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

        let exit = session
            .stop(&cid())
            .unwrap()
            .expect("a process was stopped");
        let again = session.stop(&cid()).unwrap();

        assert_eq!(again, Some(exit), "stop is idempotent");
        assert_eq!(processes.alive(), 0);
        let events = sink.events();
        let exits = events
            .iter()
            .filter(|event| matches!(event, RuntimeEvent::Exited(_)))
            .count();
        assert_eq!(exits, 1);
        assert_eq!(events.last(), Some(&RuntimeEvent::Exited(Some(exit))));
        let terminal = session.terminal().unwrap();
        assert!(terminal.write(b"late", &cid()).is_err());
        assert!(terminal.resize(TerminalSize::default(), &cid()).is_err());
    }

    #[test]
    fn a_crash_after_drawing_is_reported_once_last_and_the_session_stays_ready() {
        let processes = running();
        let (session, sink) = start(&processes, TerminalSize::default());
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

        processes.crash_latest(1);

        session
            .wait_ready(Duration::from_secs(5), &cid())
            .expect("it was ready when it drew");
        let events = sink.events();
        assert!(matches!(
            events.last(),
            Some(RuntimeEvent::Exited(Some(ProcessExit {
                state: ProcessState::Crashed,
                exit_code: Some(1),
            })))
        ));
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(event, RuntimeEvent::Exited(_)))
                .count(),
            1
        );
    }
}
