//! Runtime adapter for Claude Code (Plan §10, §11): the only place that knows
//! the `claude` executable, its flags and its stream-json protocol. The Core
//! sees an `AgentRuntime`; the process is launched and ended by the Process
//! Manager through `ProcessPort`, never by this crate.
//!
//! Protocol, verified against Claude Code 2.1.289 (ADR 0003):
//! - one long-lived process per session:
//!   `claude -p --input-format stream-json --output-format stream-json
//!   --verbose --permission-prompts none [--model <model>]`, in the Project root;
//! - readiness: an `initialize` control request, answered by a
//!   `control_response` without calling the model;
//! - input: one `{"type":"user",...}` JSON line per message;
//! - output: JSON lines; `assistant` text blocks are the output for the user,
//!   a `result` with `is_error` reports a failed turn, the rest is not needed
//!   yet;
//! - stop: closing stdin makes it exit with code 0.

use std::env;
use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::agent::AgentConfig;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProcessId, RuntimeId};
use cortex_domain::ports::{ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{OutputStream, ProcessExit, ProcessOwner, ProcessSpec};
use cortex_domain::runtime::{
    AgentRuntime, RuntimeEvent, RuntimeEventSink, RuntimeSession, RuntimeStartRequest,
};
use serde_json::{Value, json};

pub const RUNTIME_ID: &str = "claude-code";
/// The native installer's executable. An npm install only provides a `.cmd`
/// shim, which would need a shell (Plan §47.5): its path must be configured.
const EXECUTABLE: &str = "claude.exe";
const READY_REQUEST_ID: &str = "cortex-initialize";
/// Claude Code exits within a second of its stdin closing.
const STOP_GRACE: Duration = Duration::from_secs(5);
/// The only Agent config key this runtime understands.
const MODEL_KEY: &str = "model";
/// Characters of the last stderr line kept to explain a failed startup.
const MAX_STDERR_CHARS: usize = 300;

pub struct ClaudeCodeRuntime {
    runtime_id: RuntimeId,
    executable: Option<PathBuf>,
    processes: Arc<dyn ProcessPort>,
}

impl ClaudeCodeRuntime {
    /// `executable` is the configured path; `None` looks `claude.exe` up in
    /// `PATH` at every start.
    pub fn new(processes: Arc<dyn ProcessPort>, executable: Option<PathBuf>) -> Self {
        Self {
            runtime_id: RuntimeId::try_from(RUNTIME_ID.to_owned())
                .expect("the runtime id is a valid slug"),
            executable,
            processes,
        }
    }

    fn resolve_executable(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        let found = match &self.executable {
            Some(configured) => configured.is_file().then(|| configured.clone()),
            None => env::var_os("PATH").and_then(|path| find_in_path(&path)),
        };
        found.ok_or_else(|| {
            let message = match &self.executable {
                Some(configured) => format!(
                    "The configured Claude Code executable {} does not exist",
                    configured.display()
                ),
                None => format!("Claude Code ({EXECUTABLE}) was not found in PATH"),
            };
            CortexError::new(
                "runtime.not_installed",
                ErrorCategory::Integration,
                message,
                correlation_id,
            )
            .with_remediation(format!(
                "Install Claude Code with its native installer, or set \
                 `runtimes.{RUNTIME_ID}.executable` in Cortex's config.json to the full path of {EXECUTABLE}."
            ))
        })
    }
}

impl AgentRuntime for ClaudeCodeRuntime {
    fn runtime_id(&self) -> &RuntimeId {
        &self.runtime_id
    }

    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError> {
        let args = arguments(&request.config, correlation_id)?;
        let executable = self.resolve_executable(correlation_id)?;
        let protocol = Arc::new(Protocol::new(events));
        let process = self.processes.spawn(
            ProcessSpec {
                executable,
                args,
                working_dir: request.working_dir,
                owner: ProcessOwner {
                    session_id: request.session_id,
                    agent_id: request.agent_id,
                },
            },
            protocol.clone(),
            correlation_id,
        )?;
        if let Err(error) = process.write_stdin(&json_line(&initialize_request()), correlation_id) {
            // It ended before reading anything (a bad flag, for example):
            // reported like an exit during the handshake, with its reason.
            let exit = process.stop(STOP_GRACE, correlation_id)?;
            return Err(start_failed(protocol.exit_reason(&exit), correlation_id).with_cause(error));
        }
        Ok(Box::new(ClaudeCodeSession { process, protocol }))
    }
}

/// The command line for an Agent's config; only `model` is understood.
fn arguments(
    config: &AgentConfig,
    correlation_id: &CorrelationId,
) -> Result<Vec<String>, CortexError> {
    let mut args: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        // Until Cortex has its Permission System (V2), anything that would
        // ask for approval is denied instead of blocking the turn.
        "--permission-prompts",
        "none",
    ]
    .map(str::to_owned)
    .to_vec();
    for (key, value) in config.iter() {
        if key != MODEL_KEY || value.trim().is_empty() {
            return Err(CortexError::new(
                "runtime.invalid_config",
                ErrorCategory::User,
                format!("Claude Code does not accept the agent config entry {key:?} = {value:?}"),
                correlation_id,
            )
            .with_remediation(format!(
                "Claude Code agents accept only `{MODEL_KEY}` (a model name or alias, e.g. \"sonnet\"); \
                 remove the other entries."
            )));
        }
        args.extend(["--model".to_owned(), value.trim().to_owned()]);
    }
    Ok(args)
}

/// The first `claude.exe` in a `PATH` value.
fn find_in_path(path: &OsStr) -> Option<PathBuf> {
    env::split_paths(path)
        .map(|dir| dir.join(EXECUTABLE))
        .find(|candidate| candidate.is_file())
}

fn initialize_request() -> Value {
    json!({
        "type": "control_request",
        "request_id": READY_REQUEST_ID,
        "request": {"subtype": "initialize"},
    })
}

fn user_message(text: &str) -> Value {
    json!({
        "type": "user",
        "message": {"role": "user", "content": text},
    })
}

fn json_line(value: &Value) -> Vec<u8> {
    let mut line = value.to_string().into_bytes();
    line.push(b'\n');
    line
}

/// What one stdout line means to Cortex.
#[derive(Debug, PartialEq, Eq)]
enum Translated {
    /// The answer to the initialize request: ready.
    Ready,
    /// The initialize request was refused, with the reason.
    Refused(String),
    /// Text for the user.
    Output(Vec<String>),
    /// Not used by Cortex yet.
    Nothing,
    /// Not protocol JSON: kept as it is, so nothing is lost silently.
    Unparsed,
}

fn translate(line: &str) -> Translated {
    if line.trim().is_empty() {
        return Translated::Nothing;
    }
    let Ok(message) = serde_json::from_str::<Value>(line) else {
        return Translated::Unparsed;
    };
    match message["type"].as_str() {
        Some("control_response") => {
            let response = &message["response"];
            if response["request_id"] != READY_REQUEST_ID {
                Translated::Nothing
            } else if response["subtype"] == "success" {
                Translated::Ready
            } else {
                Translated::Refused(
                    response["error"]
                        .as_str()
                        .unwrap_or("no reason given")
                        .to_owned(),
                )
            }
        }
        Some("assistant") => Translated::Output(
            message["message"]["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|block| block["type"] == "text")
                .filter_map(|block| block["text"].as_str())
                .flat_map(str::lines)
                .map(str::to_owned)
                .collect(),
        ),
        Some("result") if message["is_error"] == true => {
            let reason = message["result"]
                .as_str()
                .or_else(|| message["subtype"].as_str())
                .unwrap_or("unknown error");
            Translated::Output(vec![format!("Turn failed: {reason}")])
        }
        _ => Translated::Nothing,
    }
}

/// Startup progress of a session.
#[derive(Debug, Clone)]
enum Readiness {
    Waiting,
    Ready,
    Refused(String),
    Exited(ProcessExit),
}

/// Reads the session's process output, on Process Manager threads.
struct Protocol {
    events: Arc<dyn RuntimeEventSink>,
    readiness: Mutex<Readiness>,
    changed: Condvar,
    last_stderr: Mutex<Option<String>>,
}

impl Protocol {
    fn new(events: Arc<dyn RuntimeEventSink>) -> Self {
        Self {
            events,
            readiness: Mutex::new(Readiness::Waiting),
            changed: Condvar::new(),
            last_stderr: Mutex::new(None),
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

    fn output(&self, stream: OutputStream, text: String) {
        self.events.on_event(RuntimeEvent::Output { stream, text });
    }

    /// Why the process ended before it was ready, with its last stderr line.
    fn exit_reason(&self, exit: &ProcessExit) -> String {
        let code = exit
            .exit_code
            .map_or_else(|| "unknown".to_owned(), |code| code.to_string());
        match lock(&self.last_stderr).as_deref() {
            Some(stderr) => {
                format!("Claude Code exited during startup (exit code {code}): {stderr}")
            }
            None => format!("Claude Code exited during startup (exit code {code})"),
        }
    }
}

impl ProcessObserver for Protocol {
    fn on_output(&self, stream: OutputStream, line: &str) {
        if stream == OutputStream::Stderr {
            if !line.trim().is_empty() {
                *lock(&self.last_stderr) = Some(line.chars().take(MAX_STDERR_CHARS).collect());
            }
            self.output(stream, line.to_owned());
            return;
        }
        match translate(line) {
            Translated::Ready => self.settle(Readiness::Ready),
            Translated::Refused(reason) => self.settle(Readiness::Refused(reason)),
            Translated::Output(lines) => {
                for text in lines {
                    self.output(stream, text);
                }
            }
            Translated::Nothing => {}
            Translated::Unparsed => self.output(stream, line.to_owned()),
        }
    }

    fn on_exit(&self, exit: &ProcessExit) {
        self.settle(Readiness::Exited(*exit));
        self.events.on_event(RuntimeEvent::Exited(*exit));
    }
}

struct ClaudeCodeSession {
    process: Box<dyn ProcessHandle>,
    protocol: Arc<Protocol>,
}

impl RuntimeSession for ClaudeCodeSession {
    fn process_id(&self) -> &ProcessId {
        self.process.process_id()
    }

    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let readiness = lock(&self.protocol.readiness);
        let (readiness, _) = self
            .protocol
            .changed
            .wait_timeout_while(readiness, timeout, |readiness| {
                matches!(readiness, Readiness::Waiting)
            })
            .unwrap_or_else(PoisonError::into_inner);
        let outcome = readiness.clone();
        drop(readiness);
        let message = match outcome {
            Readiness::Ready => return Ok(()),
            Readiness::Waiting => format!(
                "Claude Code did not answer its initialization within {} s",
                timeout.as_secs()
            ),
            Readiness::Refused(reason) => {
                format!("Claude Code refused its initialization: {reason}")
            }
            Readiness::Exited(exit) => self.protocol.exit_reason(&exit),
        };
        Err(start_failed(message, correlation_id))
    }

    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.process
            .write_stdin(&json_line(&user_message(input)), correlation_id)
    }

    fn stop(&self, correlation_id: &CorrelationId) -> Result<ProcessExit, CortexError> {
        self.process.stop(STOP_GRACE, correlation_id)
    }
}

fn start_failed(message: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.start_failed",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation(
        "Run `claude` in a terminal in the project directory to check that it starts and is logged in.",
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
