//! The Verifier (ADR 0020): runs a project's verification for an attempt
//! whose turn ended well, and reports how it ended on its own. Each running
//! verification has one entry here, registered when the Orchestrator records
//! it `PENDING` and removed once its process tree is gone; while it is here,
//! only the Verifier releases the attempt's Agent.
//!
//! An end asked for from outside (a cancellation, a stop or crash of the
//! Agent, the shutdown) is recorded by whoever asked; the Verifier then only
//! ends the tree, so a tree Cortex killed is never a failed verification.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};

use cortex_domain::ids::{AgentId, CorrelationId, ExecutionId, ProjectId, SessionId, TaskId};
use cortex_domain::ports::{LogLevel, LogRecord, ProcessHandle, ProcessObserver};
use cortex_domain::process::{
    OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec, SpawnOptions,
};
use cortex_domain::redaction::Redactor;
use cortex_domain::task::Cause;
use cortex_domain::verification::{
    MAX_PERSISTED_TAIL_BYTES, OutputTail, SpecSnapshot, VerificationOutcome, VerificationSpec,
    VerificationStatus,
};
use sha2::{Digest, Sha256};

use crate::CortexApi;
use crate::orchestration::release;
use crate::threads::Spawn;

const MODULE: &str = "application.verification";
/// The cooperative part of stopping a verification's tree before it is ended.
const VERIFY_STOP_GRACE: Duration = Duration::from_secs(2);
/// Bytes of one output line kept; the rest of the line is dropped.
const MAX_LINE_BYTES: usize = 8 * 1024;
/// Bytes of each stream kept in memory while it runs (oldest lines dropped).
const MAX_MEMORY_TAIL_BYTES: usize = 64 * 1024;
const TRUNCATION_MARKER: &str = " [... truncated]";

/// The fingerprint of a spec: the SHA-256 of its JSON (fields in declaration
/// order, so the same spec always gives the same text).
pub(crate) fn fingerprint(spec: &VerificationSpec) -> String {
    let canonical = serde_json::to_vec(spec).unwrap_or_default();
    let digest = Sha256::digest(&canonical);
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("sha256:{hex}")
}

/// The snapshot an attempt keeps of the spec it runs.
pub(crate) fn snapshot(spec: &VerificationSpec) -> SpecSnapshot {
    SpecSnapshot {
        command: spec.command.clone(),
        expected_exit_code: spec.expected_exit_code,
        timeout_secs: spec.timeout_secs,
        env_allow: spec.env_allow.clone(),
        fingerprint: fingerprint(spec),
    }
}

/// What one verification runs for.
pub(crate) struct Run {
    pub(crate) execution_id: ExecutionId,
    pub(crate) task_id: TaskId,
    pub(crate) agent_id: AgentId,
    pub(crate) session_id: SessionId,
    pub(crate) project_id: ProjectId,
    pub(crate) spec: VerificationSpec,
    /// The worktree the attempt ran in (ADR 0027), checked instead of the
    /// project folder; `None` for an attempt that ran in the project folder.
    pub(crate) workspace: Option<PathBuf>,
}

/// The verifications of the Core: the specs read at boot, and the ones
/// running.
pub(crate) struct Verifications {
    /// By project, read from `config.json` at boot (tests add theirs).
    specs: Mutex<HashMap<ProjectId, VerificationSpec>>,
    api: Weak<CortexApi>,
    spawn: Spawn,
    state: Mutex<Jobs>,
    /// Notified when a job leaves.
    ended: Condvar,
}

struct Jobs {
    accepting: bool,
    running: HashMap<ExecutionId, Arc<Job>>,
}

struct Job {
    task_id: TaskId,
    state: Mutex<JobState>,
    changed: Condvar,
}

#[derive(Default)]
struct JobState {
    cancelled: bool,
    exit: Option<ProcessExit>,
    stdout: Tail,
    stderr: Tail,
}

impl Verifications {
    pub(crate) fn new(
        specs: HashMap<ProjectId, VerificationSpec>,
        api: Weak<CortexApi>,
        spawn: Spawn,
    ) -> Self {
        Self {
            specs: Mutex::new(specs),
            api,
            spawn,
            state: Mutex::new(Jobs {
                accepting: true,
                running: HashMap::new(),
            }),
            ended: Condvar::new(),
        }
    }

    /// The verification of `project_id`, if it has one.
    pub(crate) fn spec_for(&self, project_id: &ProjectId) -> Option<VerificationSpec> {
        lock(&self.specs).get(project_id).cloned()
    }

    #[cfg(test)]
    pub(crate) fn set_spec(&self, project_id: ProjectId, spec: Option<VerificationSpec>) {
        let mut specs = lock(&self.specs);
        match spec {
            Some(spec) => specs.insert(project_id, spec),
            None => specs.remove(&project_id),
        };
    }

    /// Registers the verification the Orchestrator just recorded `PENDING`
    /// and runs it on a thread of its own. `false` once the Core drains: then
    /// nothing starts, and the stop of the Agent ends the attempt.
    pub(crate) fn start(self: &Arc<Self>, run: Run) -> bool {
        let job = Arc::new(Job {
            task_id: run.task_id.clone(),
            state: Mutex::default(),
            changed: Condvar::new(),
        });
        {
            let mut jobs = lock(&self.state);
            if !jobs.accepting {
                return false;
            }
            jobs.running
                .insert(run.execution_id.clone(), Arc::clone(&job));
        }
        let verifications = Arc::clone(self);
        let execution_id = run.execution_id.clone();
        let handed = Arc::new(Mutex::new(Some(run)));
        let taken = Arc::clone(&handed);
        let started = (self.spawn)(
            "cortex-verification",
            Box::new(move || {
                if let (Some(api), Some(run)) = (verifications.api.upgrade(), lock(&taken).take()) {
                    let id = run.execution_id.clone();
                    verifications.run(&api, &job, run);
                    verifications.leave(&id);
                }
            }),
        );
        if let Err(error) = started {
            // Nothing runs it: it ends now, as a command that could not run.
            if let (Some(api), Some(run)) = (self.api.upgrade(), lock(&handed).take()) {
                let cid = CorrelationId::generate(api.ids.as_ref());
                finish(
                    &api,
                    &execution_id,
                    not_run(format!(
                        "the verification thread could not be started: {error}"
                    )),
                    &cid,
                );
                self.release(&api, &run, &cid);
            }
            self.leave(&execution_id);
        }
        true
    }

    /// Asks the verification of `execution_id` to end its tree, if it runs.
    /// Whether it does: then the Verifier, not the caller, releases the
    /// Agent once the tree is gone.
    pub(crate) fn cancel(&self, execution_id: &ExecutionId) -> bool {
        let job = lock(&self.state).running.get(execution_id).cloned();
        let Some(job) = job else {
            return false;
        };
        lock(&job.state).cancelled = true;
        job.changed.notify_all();
        true
    }

    /// Whether a verification of `task_id` still runs (its tree may be
    /// ending after the attempt ended): no new attempt of it may start in the
    /// same folder meanwhile.
    pub(crate) fn runs_for(&self, task_id: &TaskId) -> bool {
        lock(&self.state)
            .running
            .values()
            .any(|job| job.task_id == *task_id)
    }

    /// The Core drains: no verification starts from now on.
    pub(crate) fn stop_accepting(&self) {
        lock(&self.state).accepting = false;
    }

    /// Waits up to `timeout` for every running verification to end.
    pub(crate) fn wait_empty(&self, timeout: Duration) -> bool {
        let jobs = lock(&self.state);
        let (_jobs, waited) = self
            .ended
            .wait_timeout_while(jobs, timeout, |jobs| !jobs.running.is_empty())
            .unwrap_or_else(PoisonError::into_inner);
        !waited.timed_out()
    }

    fn leave(&self, execution_id: &ExecutionId) {
        lock(&self.state).running.remove(execution_id);
        self.ended.notify_all();
    }

    fn run(&self, api: &Arc<CortexApi>, job: &Arc<Job>, run: Run) {
        let cid = CorrelationId::generate(api.ids.as_ref());
        let execution_id = &run.execution_id;
        match api
            .orchestrator
            .mark_verification_running(execution_id, &cid)
        {
            Ok(true) => {}
            // The attempt already ended: nothing may launch for it.
            Ok(false) => return self.release(api, &run, &cid),
            Err(error) => {
                api.log.log(
                    record(LogLevel::Error, "verification.not_recorded", &run, &cid)
                        .field("code", error.code()),
                );
                return self.release(api, &run, &cid);
            }
        }
        let outcome = self.execute(api, job, &run, &cid);
        if let Some(outcome) = outcome {
            api.log.log(
                record(LogLevel::Info, "verification.finished", &run, &cid)
                    .field("status", outcome.status.as_str()),
            );
            finish(api, execution_id, outcome, &cid);
        }
        self.release(api, &run, &cid);
    }

    /// Runs the command; the natural outcome, or `None` when it was ended
    /// from outside.
    fn execute(
        &self,
        api: &Arc<CortexApi>,
        job: &Arc<Job>,
        run: &Run,
        cid: &CorrelationId,
    ) -> Option<VerificationOutcome> {
        let root = match (api.projects.get(&run.project_id, cid), &run.workspace) {
            (Ok(Some(_)), Some(workspace)) => workspace.clone(),
            (Ok(Some(project)), None) => project.root_path().to_path_buf(),
            (Ok(None), _) => return Some(not_run("the project no longer exists".to_owned())),
            (Err(error), _) => return Some(not_run(error.message().to_owned())),
        };
        let prepared = match api.verification_commands.prepare(&run.spec, &root, cid) {
            Ok(prepared) => prepared,
            Err(error) => return Some(not_run(error.message().to_owned())),
        };
        if job.is_cancelled() {
            return None;
        }
        let observer = Arc::new(JobObserver {
            job: Arc::clone(job),
            redactor: api.redactor(),
        });
        let started = Instant::now();
        let handle = match api.processes.spawn(
            ProcessSpec {
                executable: prepared.executable,
                args: prepared.args,
                working_dir: root,
                environment: prepared.environment,
                owner: ProcessOwner {
                    session_id: run.session_id.clone(),
                    agent_id: run.agent_id.clone(),
                },
                io: ProcessIo::Pipes,
                options: SpawnOptions {
                    clear_environment: true,
                    raw_arguments: prepared.raw_arguments,
                },
            },
            observer,
            cid,
        ) {
            Ok(handle) => handle,
            Err(error) => return Some(not_run(error.message().to_owned())),
        };
        let process_id = handle.process_id().clone();
        // Only logged (ADR 0020, DA-1): the reference is traceability; the boot
        // recovery ends this process from its `processes.json` record.
        if let Err(error) =
            api.orchestrator
                .add_process_ref(&run.execution_id, process_id.clone(), cid)
        {
            api.log.log(
                record(LogLevel::Error, "verification.not_recorded", run, cid)
                    .field("code", error.code()),
            );
        }
        // EOF at once: nothing waits for input that will never come.
        let _ = handle.close_stdin(cid);
        let deadline = started + Duration::from_secs(u64::from(run.spec.timeout_secs));
        let ended = job.wait(deadline);
        if !matches!(ended, Ended::Exited(_)) {
            self.end_tree(api, handle.as_ref(), run, cid);
        }
        let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let (stdout, stderr) = job.tails();
        let status = match ended {
            Ended::Cancelled => return None,
            Ended::TimedOut => VerificationStatus::TimedOut,
            Ended::Exited(exit) if exit.exit_code == Some(run.spec.expected_exit_code) => {
                VerificationStatus::Passed
            }
            Ended::Exited(_) => VerificationStatus::Failed,
        };
        Some(VerificationOutcome {
            status,
            exit_code: match ended {
                Ended::Exited(exit) => exit.exit_code,
                _ => None,
            },
            duration_ms: Some(duration_ms),
            process_id: Some(process_id),
            stdout: Some(stdout),
            stderr: Some(stderr),
            cause: None,
        })
    }

    /// Ends the tree; if it cannot be ended, the Agent is stopped and the
    /// record stays for the next boot, which ends it by identity.
    fn end_tree(
        &self,
        api: &Arc<CortexApi>,
        handle: &dyn ProcessHandle,
        run: &Run,
        cid: &CorrelationId,
    ) {
        // shortcut: only a failed `stop` is seen; a tree `stop` left
        // non-empty (`process.tree_not_empty`) is only logged by the Process
        // Manager. Read its state here if that ever shows up in practice.
        if let Err(error) = handle.stop(VERIFY_STOP_GRACE, cid) {
            api.log.log(
                record(LogLevel::Error, "verification.stop_failed", run, cid)
                    .field("code", error.code()),
            );
            api.stop_agent_of_attempt(
                &run.agent_id,
                &run.execution_id,
                "verification could not be ended",
                cid,
            );
        }
    }

    fn release(&self, api: &Arc<CortexApi>, run: &Run, cid: &CorrelationId) {
        release(
            &api.agents,
            &api.sessions,
            api.log.as_ref(),
            &run.agent_id,
            &run.execution_id,
            "task attempt verified",
            cid,
        );
        api.wake_dispatcher();
    }
}

fn finish(
    api: &CortexApi,
    execution_id: &ExecutionId,
    outcome: VerificationOutcome,
    cid: &CorrelationId,
) {
    if let Err(error) = api
        .orchestrator
        .finish_verification(execution_id, outcome, cid)
    {
        api.log.log(
            LogRecord::new(LogLevel::Error, MODULE, "verification.not_recorded", cid)
                .field("execution_id", execution_id.as_str())
                .field("code", error.code()),
        );
    }
}

fn not_run(reason: String) -> VerificationOutcome {
    VerificationOutcome {
        status: VerificationStatus::NotRun,
        exit_code: None,
        duration_ms: None,
        process_id: None,
        stdout: None,
        stderr: None,
        cause: Some(Cause::new("verification.not_run", reason)),
    }
}

/// A record about `run`: its Task, attempt and spec fingerprint; never its
/// command line nor its output.
fn record(level: LogLevel, event: &'static str, run: &Run, cid: &CorrelationId) -> LogRecord {
    LogRecord::new(level, MODULE, event, cid)
        .field("task_id", run.task_id.as_str())
        .field("execution_id", run.execution_id.as_str())
        .field("fingerprint", fingerprint(&run.spec))
}

/// How the wait for a verification's process ended.
#[derive(Clone, Copy)]
enum Ended {
    Exited(ProcessExit),
    TimedOut,
    Cancelled,
}

impl Job {
    fn is_cancelled(&self) -> bool {
        lock(&self.state).cancelled
    }

    /// Until the process exits, the deadline passes or a cancellation comes.
    fn wait(&self, deadline: Instant) -> Ended {
        let mut state = lock(&self.state);
        loop {
            if let Some(exit) = state.exit {
                return Ended::Exited(exit);
            }
            if state.cancelled {
                return Ended::Cancelled;
            }
            let now = Instant::now();
            if now >= deadline {
                return Ended::TimedOut;
            }
            state = self
                .changed
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    fn tails(&self) -> (OutputTail, OutputTail) {
        let state = lock(&self.state);
        (state.stdout.persisted(), state.stderr.persisted())
    }
}

/// Collects a verification's output, cleaned and bounded, and its exit.
struct JobObserver {
    job: Arc<Job>,
    redactor: Redactor,
}

impl ProcessObserver for JobObserver {
    fn on_output(&self, stream: OutputStream, line: &str) {
        let mut cleaned = self.redactor.clean_line(line);
        if cleaned.len() > MAX_LINE_BYTES {
            let mut cut = MAX_LINE_BYTES;
            while !cleaned.is_char_boundary(cut) {
                cut -= 1;
            }
            cleaned.truncate(cut);
            cleaned.push_str(TRUNCATION_MARKER);
        }
        let mut state = lock(&self.job.state);
        let tail = match stream {
            // A process writes no feed line: that stream is Cortex's own.
            OutputStream::Stdout | OutputStream::Event => &mut state.stdout,
            OutputStream::Stderr => &mut state.stderr,
        };
        tail.push(line.len(), cleaned);
    }

    fn on_terminal_output(&self, _bytes: &[u8]) {}

    fn on_exit(&self, exit: &ProcessExit) {
        lock(&self.job.state).exit = Some(*exit);
        self.job.changed.notify_all();
    }
}

/// The end of one stream: whole lines, at most [`MAX_MEMORY_TAIL_BYTES`].
#[derive(Default)]
struct Tail {
    lines: std::collections::VecDeque<String>,
    bytes: usize,
    total_bytes: u64,
    dropped: bool,
}

impl Tail {
    fn push(&mut self, raw_bytes: usize, line: String) {
        self.total_bytes = self
            .total_bytes
            .saturating_add(u64::try_from(raw_bytes + 1).unwrap_or(u64::MAX));
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.bytes > MAX_MEMORY_TAIL_BYTES {
            let Some(oldest) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= oldest.len() + 1;
            self.dropped = true;
        }
    }

    /// What the attempt keeps: the last [`MAX_PERSISTED_TAIL_BYTES`].
    fn persisted(&self) -> OutputTail {
        let joined = self
            .lines
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n");
        let text = OutputTail::tail_of(&joined, MAX_PERSISTED_TAIL_BYTES).to_owned();
        OutputTail {
            truncated: self.dropped || text.len() < joined.len(),
            text,
            total_bytes: self.total_bytes,
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_names_the_spec_and_changes_with_it() {
        let spec = VerificationSpec {
            command: vec!["npm".to_owned(), "test".to_owned()],
            expected_exit_code: 0,
            timeout_secs: 600,
            env_allow: Vec::new(),
        };
        let print = fingerprint(&spec);
        assert!(
            print.starts_with("sha256:") && print.len() == 7 + 64,
            "{print}"
        );
        assert_eq!(fingerprint(&spec.clone()), print);
        let other = VerificationSpec {
            expected_exit_code: 1,
            ..spec
        };
        assert_ne!(fingerprint(&other), print);
    }

    #[test]
    fn a_tail_keeps_whole_recent_lines_and_says_what_it_dropped() {
        let mut tail = Tail::default();
        for index in 0..20_000 {
            tail.push(10, format!("line {index:05}"));
        }
        assert!(tail.bytes <= MAX_MEMORY_TAIL_BYTES);
        let persisted = tail.persisted();
        assert!(persisted.truncated);
        assert!(persisted.text.len() <= MAX_PERSISTED_TAIL_BYTES);
        assert!(
            persisted.text.ends_with("line 19999"),
            "{}",
            &persisted.text[persisted.text.len() - 20..]
        );
        assert_eq!(persisted.total_bytes, 20_000 * 11);

        let mut small = Tail::default();
        small.push(2, "ok".to_owned());
        assert_eq!(
            small.persisted(),
            OutputTail {
                text: "ok".to_owned(),
                truncated: false,
                total_bytes: 3
            }
        );
    }
}
