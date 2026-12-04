//! Process Manager (Plan §12, §47): the `ProcessPort` over local OS processes.
//!
//! On Windows every process is created suspended, put in a Job Object of its
//! own and only then resumed, so its whole tree belongs to the job from its
//! first instruction. Ending the job ends the tree; the job is created with
//! kill-on-close, so if Cortex dies the OS ends the tree too (Plan §47.1).
//! Each process has three threads: one reader per output stream, read
//! continuously so a full pipe never blocks the child (§47.7), and a waiter
//! that observes the exit, ends what is left of the tree, and reports.
//!
//! A process is connected either by pipes (`ProcessIo::Pipes`: stdin, stdout
//! and stderr, read by lines) or to a Windows pseudoconsole
//! (`ProcessIo::PseudoConsole`, ADR 0006): then it sees a real terminal, one
//! reader thread forwards the console's raw output in chunks, and the
//! cooperative stop is closing the console. Both are created suspended, put in
//! their job, recorded and resumed the same way, and share the waiter, so the
//! guarantees above hold for both.
//!
//! Between joining its job and running, every process gets a record in
//! `processes.json` (identity: PID, OS creation time, executable), removed by
//! its waiter once the tree is gone. After a crash of Cortex the records are
//! what boot recovery uses to end the survivors safely (`orphans.rs`).

use std::any::Any;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::process::{Child, ChildStderr, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, event_types};
use cortex_domain::ids::{CorrelationId, EventId, ProcessId};
use cortex_domain::ports::{
    ClockPort, EventBusPort, IdPort, LogLevel, LogPort, LogRecord, ProcessHandle, ProcessObserver,
    ProcessPort, StoragePort,
};
use cortex_domain::process::{
    OrphanReconciliation, OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSnapshot,
    ProcessSpec, ProcessState, SpawnOptions,
};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::time::Timestamp;
use serde_json::{Value, json};

use crate::orphans::{self, PROCESSES_RECORD, ProcessRecord, Survivor};
use crate::pty;
use crate::repositories::Collection;
use crate::storage::CORRUPT_RECORD;

const MODULE: &str = "infrastructure.processes";
const SOURCE: &str = "ProcessManager";
/// Bytes kept of one output line; the rest of the line is discarded.
const MAX_LINE_BYTES: usize = 1024 * 1024;
/// The most bytes of terminal output delivered to the observer at once.
const TERMINAL_CHUNK_BYTES: usize = 16 * 1024;
/// Characters kept of the command line a process is listed with.
const MAX_COMMAND_CHARS: usize = 200;
/// Exit code given to the processes of a tree ended by Cortex.
const KILLED_EXIT_CODE: u32 = 1;
/// How long ending a tree may take before it is reported as failed.
const KILL_TIMEOUT: Duration = Duration::from_secs(10);
/// How long the remains of a tree may take to vanish once ended.
const TREE_EMPTY_TIMEOUT: Duration = Duration::from_secs(2);
/// A teardown slower than this, after the main process ended, is logged with
/// its timings (`process.teardown_slow`, QA B-03).
const SLOW_TEARDOWN: Duration = Duration::from_secs(2);
/// How often `stop` tries again to close a stdin that a writer is using.
const STDIN_RETRY_INTERVAL: Duration = Duration::from_millis(10);
/// How long `close_stdin` waits for a writer that is using the pipe.
const CLOSE_STDIN_TIMEOUT: Duration = Duration::from_secs(5);

pub struct LocalProcesses {
    events: Arc<dyn EventBusPort>,
    ids: Arc<dyn IdPort>,
    clock: Arc<dyn ClockPort>,
    log: Arc<dyn LogPort>,
    /// One record per process whose tree has not ended; see `orphans.rs`.
    records: Arc<Collection<ProcessRecord>>,
    /// The processes that are alive, for `processes()`; each one is removed
    /// by its waiter when it is done.
    live: Arc<Mutex<HashMap<ProcessId, Arc<Shared>>>>,
}

impl LocalProcesses {
    pub fn new(
        events: Arc<dyn EventBusPort>,
        ids: Arc<dyn IdPort>,
        clock: Arc<dyn ClockPort>,
        log: Arc<dyn LogPort>,
        storage: Arc<dyn StoragePort>,
    ) -> Self {
        Self {
            events,
            ids,
            clock,
            log,
            records: Arc::new(Collection::new(storage, PROCESSES_RECORD, |record| {
                record.process_id.as_str()
            })),
            live: Arc::default(),
        }
    }

    fn publish(
        &self,
        event_type: &'static str,
        process: &Shared,
        exit: Option<&ProcessExit>,
        correlation_id: &CorrelationId,
    ) {
        let mut payload = json!({
            "process_id": process.process_id.as_str(),
            "session_id": process.owner.session_id.as_str(),
            "agent_id": process.owner.agent_id.as_str(),
            "pid": process.pid,
        });
        if let Some(code) = exit.and_then(|exit| exit.exit_code) {
            payload["exit_code"] = json!(code);
        }
        self.emit(event_type, payload, correlation_id);
    }

    fn emit(&self, event_type: &'static str, payload: Value, correlation_id: &CorrelationId) {
        self.events.publish(Event {
            event_id: EventId::generate(self.ids.as_ref()),
            event_type,
            timestamp: self.clock.now(),
            source: SOURCE,
            correlation_id: correlation_id.clone(),
            payload,
        });
    }

    /// Removes the record of a process whose tree is gone. One left behind is
    /// harmless, because recovery validates identity before touching anything.
    fn forget_record(&self, process: &Shared, correlation_id: &CorrelationId) {
        let removed = self.records.modify(correlation_id, |records| {
            records.retain(|record| record.process_id != process.process_id);
            Ok(())
        });
        if let Err(error) = removed {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    MODULE,
                    "process.record_not_removed",
                    correlation_id,
                )
                .field("process_id", process.process_id.as_str())
                .field("pid", process.pid)
                .field("reason", error.message().to_owned()),
            );
        }
    }
}

/// Puts this process in a Job Object that ends every process in it when its
/// last handle closes, which the OS does when this process ends, however it
/// ends. A process created suspended belongs to no job of its own until
/// `assign` runs, and a Cortex killed in between would leave it behind,
/// suspended and unrecorded; created inside this job it cannot outlive Cortex.
/// The jobs of the individual trees nest inside it. Once per process: later
/// calls repeat the first outcome. A failure is the reason in words; the
/// processes are then covered by their own jobs only.
pub fn contain_this_process() -> Result<(), String> {
    static CONTAINMENT: OnceLock<Result<job::Job, String>> = OnceLock::new();
    CONTAINMENT
        .get_or_init(|| {
            let job = job::Job::new().map_err(|error| error.to_string())?;
            job.assign_current_process()
                .map_err(|error| error.to_string())?;
            Ok(job)
        })
        .as_ref()
        .map(|_| ())
        .map_err(Clone::clone)
}

impl ProcessPort for LocalProcesses {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        validate_environment(&spec, correlation_id)?;
        let job = job::Job::new().map_err(|error| job_failed(&spec, error, correlation_id))?;
        let launched = match spec.io {
            ProcessIo::Pipes => launch_piped(&spec, &job, correlation_id)?,
            ProcessIo::PseudoConsole(size) => launch_in_console(&spec, size, &job, correlation_id)?,
        };
        self.run(&spec, launched, job, observer, correlation_id)
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        let mut snapshots: Vec<_> = lock(&self.live)
            .values()
            .map(|process| process.snapshot())
            .collect();
        snapshots.sort_by_key(|snapshot| (snapshot.started_at, snapshot.pid));
        snapshots
    }

    fn reconcile_orphans(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<OrphanReconciliation, CortexError> {
        let records = self
            .records
            .load(correlation_id)
            .map_err(|error| unreadable_records(error, correlation_id))?;
        let mut outcome = OrphanReconciliation::default();
        let mut unresolved = Vec::new();
        // Side by side: one after another, each survivor that took its whole
        // wait held the start back once more (QA R-03: 8-15 s before READY).
        let ended: Vec<io::Result<Survivor>> = thread::scope(|scope| {
            let waits: Vec<_> = records
                .iter()
                .map(|record| scope.spawn(move || orphans::end_survivor(record, KILL_TIMEOUT)))
                .collect();
            waits
                .into_iter()
                .map(|wait| {
                    wait.join()
                        .unwrap_or_else(|_| Err(io::Error::other("ending the process panicked")))
                })
                .collect()
        });
        for (record, ended) in records.into_iter().zip(ended) {
            let report = |event: &'static str, level: LogLevel| {
                LogRecord::new(level, MODULE, event, correlation_id)
                    .field("process_id", record.process_id.as_str())
                    .field("agent_id", record.agent_id.as_str())
                    .field("pid", record.pid)
            };
            match ended {
                Ok(Survivor::Terminated) => {
                    outcome.terminated += 1;
                    self.emit(
                        event_types::PROCESS_ORPHAN_DETECTED,
                        json!({
                            "process_id": record.process_id.as_str(),
                            "pid": record.pid,
                            "agent_id": record.agent_id.as_str(),
                            "session_id": record.session_id.as_str(),
                        }),
                        correlation_id,
                    );
                    self.log
                        .log(report("process.orphan_terminated", LogLevel::Warn));
                }
                Ok(reason @ (Survivor::Gone | Survivor::Reused)) => {
                    outcome.dropped += 1;
                    self.log
                        .log(report("process.record_dropped", LogLevel::Info).field(
                            "reason",
                            if reason == Survivor::Gone {
                                "the process is gone"
                            } else {
                                "the pid belongs to another program"
                            },
                        ));
                }
                // Kept, and Cortex still starts. The next boot tries again while
                // the root is alive (the tree could not be found). Once the root
                // is ended, a member that would not end is reported here and
                // then forgotten, because the record names only the root.
                Err(error) => {
                    self.log.log(
                        report("process.orphan_not_ended", LogLevel::Error)
                            .field("reason", error.to_string()),
                    );
                    unresolved.push(record);
                }
            }
        }
        self.records.modify(correlation_id, |records| {
            *records = unresolved;
            Ok(())
        })?;
        Ok(outcome)
    }
}

impl LocalProcesses {
    /// What follows the creation of a process, suspended and in its job, the
    /// same for both kinds of I/O: records it, lets it run, starts the threads
    /// that read and watch it and announces it. A failure ends the process.
    fn run(
        &self,
        spec: &ProcessSpec,
        launched: Launched,
        job: job::Job,
        observer: Arc<dyn ProcessObserver>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let Launched {
            mut main,
            identity,
            input,
            streams,
            console,
        } = launched;
        let process = Arc::new(Shared {
            process_id: ProcessId::generate(self.ids.as_ref()),
            pid: main.pid(),
            owner: spec.owner.clone(),
            command: command_line(spec),
            started_at: self.clock.now(),
            job,
            stdin: Mutex::new(Some(input)),
            console,
            tracking: Mutex::new(Tracking {
                state: advance(
                    advance(ProcessState::Created, ProcessState::Starting),
                    ProcessState::Running,
                ),
                stop: None,
                forced: false,
                main_exited: false,
                ended: None,
                exit: None,
            }),
            exited: Condvar::new(),
            waiter: OnceLock::new(),
        });
        let observer = Observer {
            inner: observer,
            log: Arc::clone(&self.log),
            process_id: process.process_id.clone(),
            pid: process.pid,
            correlation_id: correlation_id.clone(),
            reported: Arc::default(),
        };
        // Intent before effect: the record exists before the process runs, so
        // a crash of Cortex from here on leaves what recovery needs. The
        // suspended process is alone in its job: ending it leaves nothing.
        let record = ProcessRecord {
            process_id: process.process_id.clone(),
            session_id: process.owner.session_id.clone(),
            agent_id: process.owner.agent_id.clone(),
            pid: process.pid,
            os_created: identity.os_created,
            executable: identity.executable,
            started_at: process.started_at,
        };
        // On the failures below the output pipes are closed before `process`
        // (and so its pseudoconsole) is dropped: closing a console whose output
        // nobody drains may wait for it on some Windows builds.
        if let Err(error) = self.records.modify(correlation_id, |records| {
            records.push(record);
            Ok(())
        }) {
            main.discard();
            drop(streams);
            return Err(record_failed(spec, error, correlation_id));
        }
        if let Err(error) = main.resume() {
            main.discard();
            drop(streams);
            self.forget_record(&process, correlation_id);
            return Err(job_failed(spec, error, correlation_id));
        }
        lock(&self.live).insert(process.process_id.clone(), Arc::clone(&process));
        let readers = match streams {
            Streams::Pipes { stdout, stderr } => [
                spawn_reader(&process, stdout, OutputStream::Stdout, &observer),
                spawn_reader(&process, stderr, OutputStream::Stderr, &observer),
            ]
            .into_iter()
            .collect::<io::Result<Vec<_>>>(),
            Streams::Console(output) => {
                spawn_terminal_reader(&process, output, &observer).map(|reader| vec![reader])
            }
        };
        let waiter = Waiter {
            manager: self.clone_parts(),
            process: Arc::clone(&process),
            observer,
            spawned_by: correlation_id.clone(),
        };
        // The waiter reports the exit only after `process.started` is out.
        let (announced, started) = mpsc::channel();
        let waiter_started = match readers {
            Ok(readers) => thread::Builder::new()
                .name(format!("process-wait-{}", process.pid))
                .spawn(move || waiter.run(main, readers, &started))
                .map(drop),
            Err(error) => {
                // Without its readers the process could block on a full pipe.
                main.discard();
                Err(io::Error::other(format!(
                    "an output reader thread could not start: {error}"
                )))
            }
        };
        if let Err(error) = waiter_started {
            let _ = process.job.terminate(KILLED_EXIT_CODE);
            lock(&self.live).remove(&process.process_id);
            self.forget_record(&process, correlation_id);
            return Err(job_failed(spec, error, correlation_id));
        }
        self.publish(event_types::PROCESS_STARTED, &process, None, correlation_id);
        let _ = announced.send(());
        Ok(Box::new(LocalProcess(process)))
    }

    fn clone_parts(&self) -> Self {
        Self {
            events: Arc::clone(&self.events),
            ids: Arc::clone(&self.ids),
            clock: Arc::clone(&self.clock),
            log: Arc::clone(&self.log),
            records: Arc::clone(&self.records),
            live: Arc::clone(&self.live),
        }
    }
}

/// State shared by the owner's handle and the process threads.
struct Shared {
    process_id: ProcessId,
    pid: u32,
    owner: ProcessOwner,
    /// Executable file name and arguments, bounded.
    command: String,
    started_at: Timestamp,
    job: job::Job,
    /// What the process reads: its stdin, or the input of its pseudoconsole.
    /// Taken (closed) by the cooperative stop of a pipes process.
    stdin: Mutex<Option<Box<dyn Write + Send>>>,
    /// The pseudoconsole of a terminal process.
    console: Option<pty::Console>,
    tracking: Mutex<Tracking>,
    /// Notified once `tracking.main_exited` and once `tracking.exit` is set.
    exited: Condvar,
    /// The thread that reports the exit.
    waiter: OnceLock<ThreadId>,
}

struct Tracking {
    state: ProcessState,
    /// Correlation id of the stop that was requested, if any.
    stop: Option<CorrelationId>,
    /// Whether Cortex ended the tree itself.
    forced: bool,
    /// Set when the main process is gone; the waiter ends what is left.
    main_exited: bool,
    /// The exit while it is being reported.
    ended: Option<ProcessExit>,
    /// Set after the exit was reported to the observer.
    exit: Option<ProcessExit>,
}

impl Shared {
    fn tracking(&self) -> MutexGuard<'_, Tracking> {
        lock(&self.tracking)
    }

    fn snapshot(&self) -> ProcessSnapshot {
        ProcessSnapshot {
            process_id: self.process_id.clone(),
            pid: self.pid,
            parent_pid: std::process::id(),
            command: self.command.clone(),
            owner: self.owner.clone(),
            state: self.tracking().state,
            started_at: self.started_at,
            memory_bytes: job::working_set(self.pid),
        }
    }

    /// Waits until the main process ended (or its exit was reported); whether
    /// it did within `timeout`.
    fn wait_main_exit(&self, timeout: Duration) -> bool {
        let tracking = self.tracking();
        let (tracking, _) = self
            .exited
            .wait_timeout_while(tracking, timeout, |tracking| {
                tracking.exit.is_none() && !tracking.main_exited
            })
            .unwrap_or_else(PoisonError::into_inner);
        tracking.exit.is_some() || tracking.main_exited
    }

    fn wait_exit(&self, timeout: Duration) -> Option<ProcessExit> {
        let tracking = self.tracking();
        let (tracking, _) = self
            .exited
            .wait_timeout_while(tracking, timeout, |tracking| tracking.exit.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        tracking.exit
    }

    /// Ends the whole tree, marking the end as Cortex's, unless the main
    /// process already ended by itself: the waiter ends what is left.
    fn force_end(&self) -> io::Result<()> {
        {
            let mut tracking = self.tracking();
            if tracking.main_exited {
                return Ok(());
            }
            tracking.forced = true;
        }
        self.job.terminate(KILLED_EXIT_CODE)
    }

    /// Closing stdin is the cooperative stop request. A writer may hold the
    /// pipe for a moment, or for good if the process stopped reading; then
    /// only the forced end applies. `false` when the pipe could not be closed
    /// before `deadline`; a process that ended meanwhile has nothing left to
    /// close.
    fn close_stdin(&self, deadline: Instant) -> bool {
        loop {
            if let Some(mut stdin) = try_lock(&self.stdin) {
                stdin.take();
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            if self.wait_exit(left.min(STDIN_RETRY_INTERVAL)).is_some() {
                return true;
            }
        }
    }

    /// The cooperative stop request: closing stdin for pipes; for a terminal,
    /// closing its pseudoconsole, which tells the process that its console is
    /// closing. That close may block until the output is drained, and the
    /// process may ignore it, so it runs on a thread of its own and the grace
    /// period still bounds the stop. The output keeps being read meanwhile.
    fn request_exit(self: &Arc<Self>, deadline: Instant) {
        if self.console.is_none() {
            self.close_stdin(deadline);
            return;
        }
        let process = Arc::clone(self);
        // A thread that cannot start leaves the forced end to the stop.
        let _ = thread::Builder::new()
            .name(format!("process-close-{}", self.pid))
            .spawn(move || process.close_console());
    }

    fn close_console(&self) {
        if let Some(console) = &self.console {
            console.close();
        }
    }
}

/// The owner's handle.
struct LocalProcess(Arc<Shared>);

impl ProcessHandle for LocalProcess {
    fn process_id(&self) -> &ProcessId {
        &self.0.process_id
    }

    fn write_stdin(&self, data: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let mut stdin = lock(&self.0.stdin);
        let written = match stdin.as_mut() {
            Some(pipe) => pipe.write_all(data).and_then(|()| pipe.flush()),
            None => Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "stdin was closed",
            )),
        };
        written.map_err(|error| {
            CortexError::new(
                "process.write_failed",
                ErrorCategory::Integration,
                format!(
                    "Could not write to process {} (pid {})",
                    self.0.process_id, self.0.pid
                ),
                correlation_id,
            )
            .with_remediation("The process has probably ended; check the agent's state.")
            .with_cause(error)
        })
    }

    fn close_stdin(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let process = &self.0;
        if process.console.is_some() {
            return Err(CortexError::new(
                "process.stdin_not_closable",
                ErrorCategory::Internal,
                format!(
                    "Process {} (pid {}) runs in a pseudoconsole: it has no stdin to close",
                    process.process_id, process.pid
                ),
                correlation_id,
            ));
        }
        if process.close_stdin(Instant::now() + CLOSE_STDIN_TIMEOUT) {
            return Ok(());
        }
        Err(CortexError::new(
            "process.stdin_not_closable",
            ErrorCategory::Integration,
            format!(
                "Could not close the stdin of process {} (pid {}): a write to it is stuck",
                process.process_id, process.pid
            ),
            correlation_id,
        )
        .with_remediation("The process stopped reading its input; stop it instead."))
    }

    fn resize_terminal(
        &self,
        size: TerminalSize,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let Some(console) = &self.0.console else {
            return Err(CortexError::new(
                "process.not_a_terminal",
                ErrorCategory::Internal,
                format!(
                    "Process {} (pid {}) was not launched in a pseudoconsole",
                    self.0.process_id, self.0.pid
                ),
                correlation_id,
            ));
        };
        console.resize(size).map_err(|error| {
            CortexError::new(
                "process.resize_failed",
                ErrorCategory::Integration,
                format!(
                    "Could not resize the terminal of process {} (pid {})",
                    self.0.process_id, self.0.pid
                ),
                correlation_id,
            )
            .with_remediation("The process has probably ended; check the agent's state.")
            .with_cause(error)
        })
    }

    fn stop(
        &self,
        grace: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<ProcessExit, CortexError> {
        let process = &self.0;
        {
            let mut tracking = process.tracking();
            if let Some(exit) = tracking.exit {
                return Ok(exit);
            }
            // Called from the report of this very exit (its observer or a
            // subscriber of its event): waiting would wait for the caller.
            if process.waiter.get() == Some(&thread::current().id())
                && let Some(exit) = tracking.ended
            {
                return Ok(exit);
            }
            if tracking.state == ProcessState::Running {
                tracking.state = advance(tracking.state, ProcessState::Stopping);
                tracking.stop = Some(correlation_id.clone());
            }
        }
        // INVARIANT: `grace` is a fixed period of seconds (`STOP_GRACE`,
        // `END_GRACE` of the adapters), never input, so the sum cannot overflow
        // `Instant`. A caller that takes it from configuration bounds it first.
        let deadline = Instant::now() + grace;
        process.request_exit(deadline);
        if let Some(exit) = process.wait_exit(deadline.saturating_duration_since(Instant::now())) {
            return Ok(exit);
        }
        process
            .force_end()
            .map_err(|error| kill_failed(process, correlation_id).with_cause(error))?;
        let main_ended = process.wait_main_exit(KILL_TIMEOUT);
        let teardown = if main_ended { SLOW_TEARDOWN } else { Duration::ZERO };
        if let Some(exit) = process.wait_exit(teardown) {
            return Ok(exit);
        }
        // The main process is gone and only its console or output readers are
        // still closing: the stop did end it, and the waiter reports the rest.
        // Once this was a user's stop turned into a crash (QA B-03).
        if main_ended {
            return Ok(ProcessExit {
                state: ProcessState::Killed,
                exit_code: None,
            });
        }
        Err(kill_failed(process, correlation_id))
    }
}

impl Drop for LocalProcess {
    /// An owner that lets go of a running process ends its tree.
    fn drop(&mut self) {
        if self.0.tracking().exit.is_none() {
            let _ = self.0.force_end();
        }
    }
}

/// The observer of one process, called on the threads that read and watch it.
/// A panic in one of its callbacks is logged and ends only that call (I23): a
/// reader that died would leave its pipe undrained, which blocks the child
/// (Plan §47.7), and a waiter that died would never report the exit, so every
/// later `stop` would wait out its timeout on a tree that is already gone.
#[derive(Clone)]
struct Observer {
    inner: Arc<dyn ProcessObserver>,
    log: Arc<dyn LogPort>,
    process_id: ProcessId,
    pid: u32,
    correlation_id: CorrelationId,
    /// The callbacks (`CALLBACK_*`) whose panic was already logged.
    reported: Arc<AtomicU8>,
}

const CALLBACK_OUTPUT: (&str, u8) = ("on_output", 1);
const CALLBACK_TERMINAL_OUTPUT: (&str, u8) = ("on_terminal_output", 2);
const CALLBACK_EXIT: (&str, u8) = ("on_exit", 4);

impl Observer {
    fn on_output(&self, stream: OutputStream, line: &str) {
        self.guard(CALLBACK_OUTPUT, || self.inner.on_output(stream, line));
    }

    fn on_terminal_output(&self, bytes: &[u8]) {
        self.guard(CALLBACK_TERMINAL_OUTPUT, || {
            self.inner.on_terminal_output(bytes);
        });
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.guard(CALLBACK_EXIT, || self.inner.on_exit(exit));
    }

    /// Runs `call`. A panic is logged once per callback and process: a
    /// callback that panics on every line must not fill the log.
    fn guard(&self, (callback, bit): (&'static str, u8), call: impl FnOnce()) {
        let Err(panic) = catch_unwind(AssertUnwindSafe(call)) else {
            return;
        };
        if self.reported.fetch_or(bit, Ordering::Relaxed) & bit != 0 {
            return;
        }
        self.log.log(
            LogRecord::new(
                LogLevel::Error,
                MODULE,
                "process.observer_panicked",
                &self.correlation_id,
            )
            .field("process_id", self.process_id.as_str())
            .field("pid", self.pid)
            .field("callback", callback)
            .field("reason", panic_reason(panic.as_ref())),
        );
    }
}

/// Why a callback panicked, for the log. Only a literal message is kept: one
/// built with `format!` (a failed `assert_eq!`, an `unwrap` on an error) can
/// carry the output the callback was given, and the log holds no agent output
/// (I19).
fn panic_reason(panic: &(dyn Any + Send)) -> String {
    match panic.downcast_ref::<&'static str>() {
        Some(literal) => (*literal).to_owned(),
        None => "the panic message is built from data, so it is not logged".to_owned(),
    }
}

struct Waiter {
    manager: LocalProcesses,
    process: Arc<Shared>,
    observer: Observer,
    spawned_by: CorrelationId,
}

impl Waiter {
    fn run(self, mut main: Main, readers: Vec<JoinHandle<()>>, started: &Receiver<()>) {
        let process = &self.process;
        let _ = process.waiter.set(thread::current().id());
        let exit_code = main.wait();
        let forced = {
            let mut tracking = process.tracking();
            tracking.main_exited = true;
            tracking.forced
        };
        // A forced stop waits for this, not for the whole teardown.
        process.exited.notify_all();
        // The main process is gone: whatever it left behind is ended, so the
        // readers see the end of their pipes and no orphan remains (I-L2). A
        // terminal's console goes with it, which ends its output; closing it
        // may wait for that output to be drained, which the reader does.
        if let Err(error) = process.job.terminate(KILLED_EXIT_CODE) {
            self.warn("process.tree_end_failed", error.to_string());
        }
        let teardown = Instant::now();
        process.close_console();
        for reader in readers {
            let _ = reader.join();
        }
        let readers_done = teardown.elapsed();
        let tree_empty = process.job.wait_empty(TREE_EMPTY_TIMEOUT);
        if teardown.elapsed() > SLOW_TEARDOWN {
            self.warn(
                "process.teardown_slow",
                format!(
                    "the console and output readers closed {} ms after the main process ended,                      the tree was {} after {} ms",
                    readers_done.as_millis(),
                    if tree_empty { "empty" } else { "not empty" },
                    teardown.elapsed().as_millis()
                ),
            );
        }
        if tree_empty {
            self.manager.forget_record(process, &self.spawned_by);
        } else {
            self.warn(
                "process.tree_not_empty",
                "processes of the tree are still alive".to_owned(),
            );
        }
        lock(&self.manager.live).remove(&process.process_id);
        let (exit, correlation_id) = {
            let mut tracking = process.tracking();
            let state = if forced {
                ProcessState::Killed
            } else if tracking.stop.is_some() || exit_code == Some(0) {
                ProcessState::Exited
            } else {
                ProcessState::Crashed
            };
            tracking.state = advance(tracking.state, state);
            let exit = ProcessExit { state, exit_code };
            tracking.ended = Some(exit);
            let correlation_id = tracking
                .stop
                .clone()
                .unwrap_or_else(|| self.spawned_by.clone());
            (exit, correlation_id)
        };
        // An error means `spawn` failed after this thread started: no
        // `process.started` will come.
        let _ = started.recv();
        let event_type = match exit.state {
            ProcessState::Killed => event_types::PROCESS_KILLED,
            ProcessState::Crashed => event_types::PROCESS_CRASHED,
            _ => event_types::PROCESS_EXITED,
        };
        self.manager
            .publish(event_type, process, Some(&exit), &correlation_id);
        self.observer.on_exit(&exit);
        process.tracking().exit = Some(exit);
        process.exited.notify_all();
    }

    fn warn(&self, event: &'static str, reason: String) {
        self.manager.log.log(
            LogRecord::new(LogLevel::Warn, MODULE, event, &self.spawned_by)
                .field("process_id", self.process.process_id.as_str())
                .field("pid", self.process.pid)
                .field("reason", reason),
        );
    }
}

/// A process created suspended and already in its job, before it runs.
struct Launched {
    main: Main,
    identity: orphans::Identity,
    /// What the process reads.
    input: Box<dyn Write + Send>,
    streams: Streams,
    /// Only for a process in a pseudoconsole.
    console: Option<pty::Console>,
}

/// What the readers read.
enum Streams {
    Pipes {
        stdout: ChildStdout,
        stderr: ChildStderr,
    },
    /// The output of a pseudoconsole.
    Console(File),
}

/// The main process of a tree, which the waiter waits for.
enum Main {
    Piped(Child),
    Console(pty::Process),
}

impl Main {
    fn pid(&self) -> u32 {
        match self {
            Self::Piped(child) => child.id(),
            Self::Console(process) => process.pid(),
        }
    }

    /// Lets the process created suspended, which was put in its job, run.
    fn resume(&self) -> io::Result<()> {
        match self {
            Self::Piped(child) => job::resume(child),
            Self::Console(process) => process.resume(),
        }
    }

    /// Blocks until the process ends; its exit code, if the OS gave one.
    fn wait(&mut self) -> Option<i32> {
        match self {
            Self::Piped(child) => child.wait().ok().and_then(|status| status.code()),
            Self::Console(process) => process.wait(),
        }
    }

    /// Ends a process that never became a managed one.
    fn discard(&mut self) {
        match self {
            Self::Piped(child) => discard(child),
            Self::Console(process) => process.discard(),
        }
    }
}

/// Creates the process of a `Pipes` spec, suspended, and puts it in `job`.
fn launch_piped(
    spec: &ProcessSpec,
    job: &job::Job,
    correlation_id: &CorrelationId,
) -> Result<Launched, CortexError> {
    let mut command = Command::new(&spec.executable);
    match &spec.options.raw_arguments {
        // The batch-file layer of a verification built this line from
        // arguments it validated (ADR 0020); `args` is empty then.
        Some(line) => job::raw_arguments(&mut command, line),
        None => {
            command.args(&spec.args);
        }
    }
    if spec.options.clear_environment {
        command.env_clear();
    }
    command
        .current_dir(&spec.working_dir)
        .envs(
            spec.environment
                .iter()
                .map(|var| (&var.name, var.value.expose())),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    job::create_suspended(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| spawn_failed(spec, error, correlation_id))?;
    if let Err(error) = job.assign(&child) {
        discard(&mut child);
        return Err(job_failed(spec, error, correlation_id));
    }
    let identity = match orphans::identity_of(&child) {
        Ok(identity) => identity,
        Err(error) => {
            discard(&mut child);
            return Err(record_failed(spec, error, correlation_id));
        }
    };
    let (Some(stdin), Some(stdout), Some(stderr)) =
        (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        discard(&mut child);
        return Err(job_failed(
            spec,
            io::Error::other("stdio was not piped"),
            correlation_id,
        ));
    };
    Ok(Launched {
        main: Main::Piped(child),
        identity,
        input: Box::new(stdin),
        streams: Streams::Pipes { stdout, stderr },
        console: None,
    })
}

/// Creates the process of a `PseudoConsole` spec in a new console of `size`,
/// suspended, and puts it in `job`. Whatever fails leaves no process and no
/// console: the output pipe is closed before the console, so closing the
/// console never waits for output nobody reads.
fn launch_in_console(
    spec: &ProcessSpec,
    size: TerminalSize,
    job: &job::Job,
    correlation_id: &CorrelationId,
) -> Result<Launched, CortexError> {
    if spec.options != SpawnOptions::default() {
        return Err(spawn_failed(
            spec,
            io::Error::new(
                io::ErrorKind::Unsupported,
                "a pseudoconsole process always inherits the environment and takes its arguments as a list",
            ),
            correlation_id,
        ));
    }
    let (console, input, output) =
        pty::Console::create(size).map_err(|error| spawn_failed(spec, error, correlation_id))?;
    let environment: Vec<(&str, &str)> = spec
        .environment
        .iter()
        .map(|var| (var.name.as_str(), var.value.expose()))
        .collect();
    let process = console
        .spawn_suspended(
            &spec.executable,
            &spec.args,
            &spec.working_dir,
            &environment,
        )
        .map_err(|error| spawn_failed(spec, error, correlation_id))?;
    if let Err(error) = job.assign_handle(process.handle()) {
        process.discard();
        return Err(job_failed(spec, error, correlation_id));
    }
    let identity = match orphans::identity_of_handle(process.handle()) {
        Ok(identity) => identity,
        Err(error) => {
            process.discard();
            return Err(record_failed(spec, error, correlation_id));
        }
    };
    Ok(Launched {
        main: Main::Console(process),
        identity,
        input: Box::new(input),
        streams: Streams::Console(output),
        console: Some(console),
    })
}

fn spawn_reader(
    process: &Shared,
    source: impl Read + Send + 'static,
    stream: OutputStream,
    observer: &Observer,
) -> io::Result<JoinHandle<()>> {
    let observer = observer.clone();
    thread::Builder::new()
        .name(format!("process-{}-{}", stream.as_str(), process.pid))
        .spawn(move || {
            let mut reader = BufReader::new(source);
            let mut line = Vec::new();
            while let Ok(true) = read_line(&mut reader, &mut line) {
                let text = String::from_utf8_lossy(&line);
                observer.on_output(stream, text.trim_end_matches(['\r', '\n']));
            }
        })
}

/// The one reader of a pseudoconsole's output: its raw bytes, in chunks of at
/// most `TERMINAL_CHUNK_BYTES`, in order, never split into lines. It ends when
/// the console is closed, which the waiter does once the tree is gone.
fn spawn_terminal_reader(
    process: &Shared,
    mut output: File,
    observer: &Observer,
) -> io::Result<JoinHandle<()>> {
    let observer = observer.clone();
    thread::Builder::new()
        .name(format!("process-terminal-{}", process.pid))
        .spawn(move || {
            let mut chunk = vec![0_u8; TERMINAL_CHUNK_BYTES];
            loop {
                match output.read(&mut chunk) {
                    Ok(0) => return,
                    Ok(read) => observer.on_terminal_output(&chunk[..read]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => return,
                }
            }
        })
}

/// Reads the next line into `line`, keeping at most `MAX_LINE_BYTES` of it.
/// `Ok(false)` at the end of the stream.
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>) -> io::Result<bool> {
    line.clear();
    let mut read_any = false;
    loop {
        let available = match reader.fill_buf() {
            Ok(available) => available,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if available.is_empty() {
            return Ok(read_any);
        }
        read_any = true;
        let (chunk, used, complete) = match available.iter().position(|&byte| byte == b'\n') {
            Some(end) => (&available[..end], end + 1, true),
            None => (available, available.len(), false),
        };
        let room = MAX_LINE_BYTES.saturating_sub(line.len());
        line.extend_from_slice(&chunk[..chunk.len().min(room)]);
        reader.consume(used);
        if complete {
            return Ok(true);
        }
    }
}

/// Moves a process to its next state.
///
/// INVARIANT: every call is a transition `ProcessState::transition_to` allows,
/// so it cannot fail. The calls are: `Created -> Starting -> Running` on a new
/// process; `Running -> Stopping` in `stop`, after checking the state is
/// `Running` under the same `tracking` lock; and, once per process, the waiter
/// thread's move from `Running` or `Stopping` (nothing else writes the state)
/// to `Exited`, `Crashed` or `Killed`. A refusal is a defect, not a runtime
/// condition, and no OS or runtime output reaches it; the test
/// `the_transitions_the_manager_makes_are_valid` pins these calls against the
/// state machine.
fn advance(from: ProcessState, to: ProcessState) -> ProcessState {
    from.transition_to(to)
        .expect("the Process Manager only makes valid process transitions")
}

/// Ends a child that never became a managed process.
fn discard(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `lock` without waiting: `None` only while another thread holds the lock. A
/// poisoned lock is taken, as `lock` does, instead of read as contention.
fn try_lock<T>(mutex: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match mutex.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// The executable's file name and its arguments, as the Processes view shows.
fn command_line(spec: &ProcessSpec) -> String {
    let name = spec
        .executable
        .file_name()
        .unwrap_or(spec.executable.as_os_str())
        .to_string_lossy()
        .into_owned();
    std::iter::once(name)
        .chain(spec.args.iter().cloned())
        .chain(spec.options.raw_arguments.iter().cloned())
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(MAX_COMMAND_CHARS)
        .collect()
}

/// A record that cannot be read stops the boot: nothing is guessed about what
/// an earlier run left alive.
fn unreadable_records(error: CortexError, correlation_id: &CorrelationId) -> CortexError {
    if error.code() != CORRUPT_RECORD {
        return error;
    }
    CortexError::new(
        CORRUPT_RECORD,
        ErrorCategory::Integration,
        error.message().to_owned(),
        correlation_id,
    )
    .with_remediation(
        "Restore processes.json in the data directory from a backup, or delete it after \
         checking in the Task Manager that no runtime process of an earlier Cortex run is \
         still alive.",
    )
    .with_cause(error)
}

/// Refuses, before anything is created, a variable the OS cannot represent:
/// an empty name, or one with `=` or NUL, or a value with NUL. The Core builds
/// the environment, so this is a defect; neither the value nor the name of a
/// refused variable is part of the error.
fn validate_environment(
    spec: &ProcessSpec,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let invalid = spec.environment.iter().any(|var| {
        var.name.is_empty() || var.name.contains(['=', '\0']) || var.value.expose().contains('\0')
    });
    if invalid {
        return Err(CortexError::new(
            "process.invalid_environment",
            ErrorCategory::Internal,
            format!(
                "An environment variable for {} has an empty name, a name with '=' or NUL, or \
                 a value with NUL",
                spec.executable.display()
            ),
            correlation_id,
        ));
    }
    Ok(())
}

fn spawn_failed(
    spec: &ProcessSpec,
    error: io::Error,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "process.spawn_failed",
        ErrorCategory::Integration,
        format!(
            "Could not launch {} in {}",
            spec.executable.display(),
            spec.working_dir.display()
        ),
        correlation_id,
    )
    .with_remediation(
        "Check that the executable and the working directory exist and that you may access them.",
    )
    .with_cause(error)
}

fn job_failed(spec: &ProcessSpec, error: io::Error, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "process.job_failed",
        ErrorCategory::Integration,
        format!(
            "Could not put {} under Cortex's process control",
            spec.executable.display()
        ),
        correlation_id,
    )
    .with_cause(error)
}

fn record_failed(
    spec: &ProcessSpec,
    cause: impl Into<Box<dyn std::error::Error + Send + Sync>>,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "process.record_failed",
        ErrorCategory::Integration,
        format!(
            "Could not record {} before it ran; it was not started",
            spec.executable.display()
        ),
        correlation_id,
    )
    .with_remediation(
        "Check that Cortex can write to its data directory (processes.json) and has free disk space.",
    )
    .with_cause(cause)
}

fn kill_failed(process: &Shared, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "process.kill_failed",
        ErrorCategory::Integration,
        format!(
            "Process {} (pid {}) did not end when its tree was terminated",
            process.process_id, process.pid
        ),
        correlation_id,
    )
    .with_remediation("End the process in the Task Manager and report the problem.")
}

#[cfg(windows)]
pub(crate) mod job {
    //! Job Object of one process tree.

    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::ptr;
    use std::thread;
    use std::time::{Duration, Instant};

    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, GetCurrentProcess, OpenThread, ResumeThread,
        THREAD_SUSPEND_RESUME,
    };

    /// How often `wait_empty` looks again; it only runs while a tree ends.
    const EMPTY_CHECK_INTERVAL: Duration = Duration::from_millis(10);

    /// The working set of the process `pid`, in bytes; `None` when it cannot
    /// be read (it ended, or the system refused).
    pub(crate) fn working_set(pid: u32) -> Option<u64> {
        use windows_sys::Win32::System::ProcessStatus::{
            K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        // SAFETY: a plain query; the handle is owned and closed on drop.
        let raw = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if raw.is_null() {
            return None;
        }
        // SAFETY: `raw` is a process handle this function opened.
        let process = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut counters = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..unsafe { std::mem::zeroed() }
        };
        // SAFETY: `counters` is a valid buffer of the size given in `cb`.
        let read =
            unsafe { K32GetProcessMemoryInfo(process.as_raw_handle(), &mut counters, counters.cb) };
        (read != 0).then_some(counters.WorkingSetSize as u64)
    }

    pub(crate) struct Job(OwnedHandle);

    impl Job {
        pub(crate) fn new() -> io::Result<Self> {
            // SAFETY: no security attributes and no name are valid arguments;
            // the returned handle is owned here and closed on drop.
            let handle = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if handle.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: `handle` is a valid handle nobody else owns.
            let job = Self(unsafe { OwnedHandle::from_raw_handle(handle) });
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the buffer is the structure this information class
            // expects, with its exact size.
            let set = unsafe {
                SetInformationJobObject(
                    job.raw(),
                    JobObjectExtendedLimitInformation,
                    ptr::from_ref(&limits).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        /// Puts the suspended `child` in the job.
        pub(crate) fn assign(&self, child: &Child) -> io::Result<()> {
            self.assign_handle(child.as_handle())
        }

        /// Puts the running process itself in the job.
        pub(crate) fn assign_current_process(&self) -> io::Result<()> {
            // SAFETY: `GetCurrentProcess` returns the pseudo handle of this
            // process, `(HANDLE)-1`, which is valid in every thread for as long
            // as the process runs, and `BorrowedHandle` accepts that value.
            let current = unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess()) };
            self.assign_handle(current)
        }

        /// Puts the suspended process `process`, given by its handle, in the job.
        pub(crate) fn assign_handle(&self, process: BorrowedHandle<'_>) -> io::Result<()> {
            // SAFETY: the job handle is owned by `self`, and `process` is open
            // for the call because it is borrowed.
            if unsafe { AssignProcessToJobObject(self.raw(), process.as_raw_handle()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Ends every process of the job. Ending an empty job succeeds.
        pub(crate) fn terminate(&self, exit_code: u32) -> io::Result<()> {
            // SAFETY: the job handle is valid.
            if unsafe { TerminateJobObject(self.raw(), exit_code) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Whether the job became empty within `timeout`.
        pub(crate) fn wait_empty(&self, timeout: Duration) -> bool {
            let deadline = Instant::now() + timeout;
            loop {
                match self.active_processes() {
                    Ok(0) => return true,
                    Ok(_) if Instant::now() < deadline => thread::sleep(EMPTY_CHECK_INTERVAL),
                    _ => return false,
                }
            }
        }

        fn active_processes(&self) -> io::Result<u32> {
            let mut accounting = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: the buffer is the structure this information class
            // expects, with its exact size.
            let queried = unsafe {
                QueryInformationJobObject(
                    self.raw(),
                    JobObjectBasicAccountingInformation,
                    ptr::from_mut(&mut accounting).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    ptr::null_mut(),
                )
            };
            if queried == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(accounting.ActiveProcesses)
        }

        fn raw(&self) -> HANDLE {
            self.0.as_raw_handle()
        }
    }

    /// No console window for console programs; created suspended so that
    /// `assign` puts the process in its job before it runs.
    pub(crate) fn create_suspended(command: &mut Command) {
        command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
    }

    /// Appends `line` to the command line exactly as it is, without the
    /// quoting of `args` (which follows the C runtime, not `cmd.exe`).
    pub(crate) fn raw_arguments(command: &mut Command, line: &str) {
        command.raw_arg(line);
    }

    /// Lets the process created suspended, which `assign` put in its job, run.
    /// It has one thread to resume.
    pub(crate) fn resume(child: &Child) -> io::Result<()> {
        let pid = child.id();
        // SAFETY: no pointer is passed. A failure is `INVALID_HANDLE_VALUE`,
        // returned as an error below; any other value is a handle that
        // `OwnedHandle` takes over.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `snapshot` is a valid handle nobody else owns.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(snapshot) };
        let mut entry = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..THREADENTRY32::default()
        };
        let mut resumed = 0;
        // SAFETY: `snapshot` is an open snapshot handle, owned until the end of
        // the function, and `entry` is valid for writes with `dwSize` set as
        // the API requires.
        let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;
        while found {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: no pointer is passed. A failure is a null handle,
                // returned as an error below; any other value is a handle that
                // `OwnedHandle` takes over.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    return Err(io::Error::last_os_error());
                }
                // SAFETY: `thread` is a valid handle nobody else owns.
                let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                // SAFETY: the handle has THREAD_SUSPEND_RESUME access.
                if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                resumed += 1;
            }
            // SAFETY: `snapshot` is still open and `entry` is valid for writes,
            // with `dwSize` set above.
            found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
        }
        if resumed == 0 {
            return Err(io::Error::other(
                "the suspended process has no thread to resume",
            ));
        }
        Ok(())
    }
}

#[cfg(not(windows))]
pub(crate) mod job {
    //! Process trees are only controlled on Windows for now (Plan §47).
    //!
    //! INVARIANT: no `Job` exists here. `Job::new` always fails and nothing
    //! else builds one, so the `unreachable!` in the other methods can never
    //! run: the Process Manager gets the error from `new` and refuses the
    //! launch before it holds a job.

    use std::io;
    use std::process::{Child, Command};
    use std::time::Duration;

    use crate::pty::Handle;

    pub(crate) struct Job;

    impl Job {
        pub(crate) fn new() -> io::Result<Self> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "process trees are only controlled on Windows",
            ))
        }

        pub(crate) fn assign(&self, _child: &Child) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(crate) fn assign_current_process(&self) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(crate) fn assign_handle(&self, _process: Handle<'_>) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(crate) fn terminate(&self, _exit_code: u32) -> io::Result<()> {
            unreachable!("no job exists outside Windows")
        }

        pub(crate) fn wait_empty(&self, _timeout: Duration) -> bool {
            unreachable!("no job exists outside Windows")
        }
    }

    pub(crate) fn create_suspended(_command: &mut Command) {}

    /// Outside Windows a raw line has no meaning; nothing launches anyway,
    /// since `Job::new` refuses first.
    pub(crate) fn raw_arguments(command: &mut Command, line: &str) {
        command.arg(line);
    }

    pub(crate) fn resume(_child: &Child) -> io::Result<()> {
        unreachable!("no job exists outside Windows")
    }

    pub(crate) fn working_set(_pid: u32) -> Option<u64> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_line_is_cut_and_the_next_one_is_read_whole() {
        let long = vec![b'x'; MAX_LINE_BYTES + 10];
        let mut input = long.clone();
        input.extend_from_slice(b"\r\nnext\nlast");
        let mut reader = BufReader::with_capacity(4096, input.as_slice());
        let mut line = Vec::new();

        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line.len(), MAX_LINE_BYTES);
        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line, b"next");
        assert!(read_line(&mut reader, &mut line).unwrap());
        assert_eq!(line, b"last");
        assert!(!read_line(&mut reader, &mut line).unwrap());
    }

    #[test]
    fn try_lock_takes_a_free_or_poisoned_lock_and_leaves_a_held_one() {
        let free = Mutex::new(1);
        assert_eq!(try_lock(&free).as_deref(), Some(&1));

        let held = Mutex::new(2);
        let guard = lock(&held);
        assert!(try_lock(&held).is_none());
        drop(guard);

        let poisoned = Arc::new(Mutex::new(3));
        let other = Arc::clone(&poisoned);
        let panicked = thread::spawn(move || {
            let _guard = lock(&other);
            panic!("poisons the lock on purpose");
        })
        .join();
        assert!(panicked.is_err());
        assert!(poisoned.is_poisoned());
        assert_eq!(try_lock(&poisoned).as_deref(), Some(&3));
    }

    #[test]
    fn the_transitions_the_manager_makes_are_valid() {
        // `advance` panics on a refusal, and these are all its call sites.
        let running = advance(
            advance(ProcessState::Created, ProcessState::Starting),
            ProcessState::Running,
        );
        assert_eq!(running, ProcessState::Running);
        let stopping = advance(running, ProcessState::Stopping);
        assert_eq!(stopping, ProcessState::Stopping);
        for from in [running, stopping] {
            for to in [
                ProcessState::Exited,
                ProcessState::Crashed,
                ProcessState::Killed,
            ] {
                assert_eq!(advance(from, to), to);
            }
        }
    }
}
