//! The terminal session (ADR 0006) every adapter that declares
//! `interactive_terminal` uses: the CLI's own interface in a pseudoconsole, in
//! the session's single process. The adapter builds the command line and the
//! environment; the rest is here, the same for every CLI:
//!
//! - readiness is the first byte the console prints (the console host draws
//!   as soon as the CLI attaches); an exit before it fails the start with the
//!   exit code;
//! - the console's raw bytes reach the sink as `Terminal` events, from the
//!   first one, then a single `Exited`;
//! - input and resize go to the console; `send` and `interrupt` are refused:
//!   the terminal is the interface;
//! - `stop` closes the console and ends the tree after the grace, or first
//!   types the CLI's quit keys when the CLI ignores the console's close.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use super::{
    RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeTerminal, unsupported_in_terminal_mode,
};
use crate::error::{CortexError, ErrorCategory};
use crate::ids::{CorrelationId, ProcessId};
use crate::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use crate::process::{OutputStream, ProcessExit, ProcessSpec};
use crate::terminal::TerminalSize;

/// What a terminal session needs to know of its CLI.
#[derive(Debug, Clone, Copy)]
pub struct TerminalCli {
    /// The runtime's name in messages.
    pub name: &'static str,
    /// What a failed start tells the user to try.
    pub remediation: &'static str,
    /// Typed when `stop` begins, for a CLI that ignores the console's close;
    /// empty when closing the console ends it.
    pub quit: &'static [u8],
    /// How long `stop` waits for the CLI to end before ending its tree.
    pub grace: Duration,
}

/// Launches `spec`, which runs in a pseudoconsole, as a terminal session.
pub fn start_terminal(
    processes: &dyn ProcessPort,
    spec: ProcessSpec,
    cli: TerminalCli,
    events: Arc<dyn RuntimeEventSink>,
    correlation_id: &CorrelationId,
) -> Result<Box<dyn RuntimeSession>, CortexError> {
    let console = Arc::new(Console {
        events,
        state: Mutex::default(),
        changed: Condvar::new(),
    });
    let process = processes.spawn(spec, console.clone(), correlation_id)?;
    Ok(Box::new(TerminalSession {
        process,
        console,
        cli,
    }))
}

#[derive(Default)]
struct ConsoleState {
    drawn: bool,
    exit: Option<ProcessExit>,
}

/// Reads the console, on Process Manager threads.
struct Console {
    events: Arc<dyn RuntimeEventSink>,
    state: Mutex<ConsoleState>,
    changed: Condvar,
}

impl Console {
    /// The state once `waiting` is false, or after `timeout`.
    fn wait(
        &self,
        timeout: Duration,
        waiting: impl Fn(&ConsoleState) -> bool,
    ) -> MutexGuard<'_, ConsoleState> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        self.changed
            .wait_timeout_while(state, timeout, |state| waiting(state))
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    fn update(&self, change: impl FnOnce(&mut ConsoleState)) {
        change(&mut self.state.lock().unwrap_or_else(PoisonError::into_inner));
        self.changed.notify_all();
    }
}

impl ProcessObserver for Console {
    /// A console has no lines.
    fn on_output(&self, _stream: OutputStream, _line: &str) {}

    /// The bytes reach the Core before the session is ready, so what the user
    /// sees from the first moment is kept.
    fn on_terminal_output(&self, bytes: &[u8]) {
        self.events.on_event(RuntimeEvent::Terminal(bytes.to_vec()));
        self.update(|state| state.drawn = true);
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.update(|state| state.exit = Some(*exit));
        self.events.on_event(RuntimeEvent::Exited(Some(*exit)));
    }
}

struct TerminalSession {
    process: Box<dyn ProcessHandle>,
    console: Arc<Console>,
    cli: TerminalCli,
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
        let state = self
            .console
            .wait(timeout, |state| !state.drawn && state.exit.is_none());
        let message = match (state.drawn, state.exit) {
            (true, _) => return Ok(()),
            (false, None) => format!(
                "{} did not draw its terminal within {} s",
                self.cli.name,
                timeout.as_secs()
            ),
            (false, Some(exit)) => format!(
                "{} exited during startup (exit code {})",
                self.cli.name,
                exit.exit_code
                    .map_or_else(|| "unknown".to_owned(), |code| code.to_string())
            ),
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
        let mut grace = self.cli.grace;
        if !self.cli.quit.is_empty() {
            // The grace went to the quit keys: closing the console would not
            // end this CLI, so its tree is ended at once if they did not.
            if self
                .process
                .write_stdin(self.cli.quit, correlation_id)
                .is_ok()
            {
                drop(self.console.wait(grace, |state| state.exit.is_none()));
            }
            grace = Duration::ZERO;
        }
        self.process.stop(grace, correlation_id).map(Some)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{AgentId, SessionId};
    use crate::process::{
        OrphanReconciliation, ProcessIo, ProcessOwner, ProcessSnapshot, ProcessState,
    };
    use crate::testing::SequentialIds;

    const CLI: TerminalCli = TerminalCli {
        name: "Some CLI",
        remediation: "Run it yourself.",
        quit: b"",
        grace: Duration::from_secs(5),
    };

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One console process, driven by the test through its observer; it quits
    /// when it reads `quits_on`, if set.
    #[derive(Default)]
    struct Console1 {
        observer: Mutex<Option<Arc<dyn ProcessObserver>>>,
        exit: Mutex<Option<ProcessExit>>,
        typed: Mutex<Vec<u8>>,
        stops: Mutex<Vec<Duration>>,
        quits_on: Option<&'static [u8]>,
    }

    impl Console1 {
        fn observer(&self) -> Arc<dyn ProcessObserver> {
            lock(&self.observer).clone().expect("launched")
        }

        /// Ends the process once and reports it; later calls return that exit.
        fn end(&self, state: ProcessState, exit_code: i32) -> ProcessExit {
            let mut exit = lock(&self.exit);
            if let Some(exit) = *exit {
                return exit;
            }
            let ended = ProcessExit {
                state,
                exit_code: Some(exit_code),
            };
            *exit = Some(ended);
            drop(exit);
            self.observer().on_exit(&ended);
            ended
        }
    }

    struct Port(Arc<Console1>);

    impl ProcessPort for Port {
        fn spawn(
            &self,
            spec: ProcessSpec,
            observer: Arc<dyn ProcessObserver>,
            _correlation_id: &CorrelationId,
        ) -> Result<Box<dyn ProcessHandle>, CortexError> {
            assert!(matches!(spec.io, ProcessIo::PseudoConsole(_)));
            *lock(&self.0.observer) = Some(observer);
            Ok(Box::new(Handle(
                Arc::clone(&self.0),
                ProcessId::from_string("p"),
            )))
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

    struct Handle(Arc<Console1>, ProcessId);

    impl ProcessHandle for Handle {
        fn process_id(&self) -> &ProcessId {
            &self.1
        }

        fn write_stdin(
            &self,
            data: &[u8],
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            if lock(&self.0.exit).is_some() {
                return Err(CortexError::new(
                    "process.write_failed",
                    ErrorCategory::Integration,
                    "closed",
                    correlation_id,
                ));
            }
            lock(&self.0.typed).extend_from_slice(data);
            if self.0.quits_on == Some(data) {
                self.0.end(ProcessState::Exited, 0);
            }
            Ok(())
        }

        fn resize_terminal(
            &self,
            _size: TerminalSize,
            _correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            Ok(())
        }

        fn stop(
            &self,
            grace: Duration,
            _correlation_id: &CorrelationId,
        ) -> Result<ProcessExit, CortexError> {
            lock(&self.0.stops).push(grace);
            Ok(self.0.end(ProcessState::Killed, 1))
        }
    }

    #[derive(Default)]
    struct Sink(Mutex<Vec<RuntimeEvent>>);

    impl RuntimeEventSink for Sink {
        fn on_event(&self, event: RuntimeEvent) {
            lock(&self.0).push(event);
        }
    }

    fn start(
        cli: TerminalCli,
        quits_on: Option<&'static [u8]>,
    ) -> (Box<dyn RuntimeSession>, Arc<Console1>, Arc<Sink>) {
        let process = Arc::new(Console1 {
            quits_on,
            ..Console1::default()
        });
        let sink = Arc::new(Sink::default());
        let spec = ProcessSpec {
            executable: "cli.exe".into(),
            args: Vec::new(),
            working_dir: ".".into(),
            environment: Vec::new(),
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
            options: Default::default(),
            io: ProcessIo::PseudoConsole(TerminalSize::default()),
        };
        let session =
            start_terminal(&Port(Arc::clone(&process)), spec, cli, sink.clone(), &cid()).unwrap();
        (session, process, sink)
    }

    #[test]
    fn ready_on_the_first_bytes_which_reach_the_sink_and_an_early_exit_explains_itself() {
        let (session, process, sink) = start(CLI, None);
        let early = session
            .wait_ready(Duration::from_millis(10), &cid())
            .unwrap_err();
        process.observer().on_terminal_output(b"\x1b[2Jhi");
        session.wait_ready(Duration::from_secs(5), &cid()).unwrap();

        let (exited, crashed, _) = start(CLI, None);
        crashed.end(ProcessState::Crashed, 3);
        let error = exited
            .wait_ready(Duration::from_secs(5), &cid())
            .unwrap_err();

        assert_eq!(
            early.message(),
            "Some CLI did not draw its terminal within 0 s"
        );
        assert_eq!(
            *lock(&sink.0),
            [RuntimeEvent::Terminal(b"\x1b[2Jhi".to_vec())]
        );
        assert_eq!(error.code(), "runtime.start_failed");
        assert_eq!(
            error.message(),
            "Some CLI exited during startup (exit code 3)"
        );
        assert_eq!(error.remediation(), Some("Run it yourself."));
    }

    #[test]
    fn stop_closes_the_console_with_the_grace_when_the_cli_has_no_quit_keys() {
        let (session, process, sink) = start(CLI, None);

        let exit = session.stop(&cid()).unwrap();

        assert!(lock(&process.typed).is_empty());
        assert_eq!(*lock(&process.stops), [CLI.grace]);
        assert_eq!(lock(&sink.0).last(), Some(&RuntimeEvent::Exited(exit)));
    }

    #[test]
    fn stop_types_the_quit_keys_and_ends_the_tree_at_once_whether_or_not_the_cli_quit() {
        let cli = TerminalCli {
            quit: b"\x03\x03",
            grace: Duration::from_millis(50),
            ..CLI
        };
        let (quits, quitting, _) = start(cli, Some(b"\x03\x03"));
        let (ignores, ignoring, _) = start(cli, None);

        let quit = quits.stop(&cid()).unwrap().unwrap();
        let killed = ignores.stop(&cid()).unwrap().unwrap();
        let again = quits.stop(&cid()).unwrap().unwrap();

        assert_eq!(quit.state, ProcessState::Exited, "it quit on its keys");
        assert_eq!(
            killed.state,
            ProcessState::Killed,
            "it was ended after the grace"
        );
        assert_eq!(again, quit, "stop is idempotent");
        assert_eq!(*lock(&quitting.typed), b"\x03\x03", "typed once");
        assert_eq!(*lock(&ignoring.typed), b"\x03\x03");
        assert_eq!(*lock(&ignoring.stops), [Duration::ZERO]);
    }
}
