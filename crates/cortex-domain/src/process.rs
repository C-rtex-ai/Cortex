//! The OS process as the Core sees it (Plan §4.1, §9.5, §12): its lifecycle
//! and what is needed to launch one. Processes are launched and ended only by
//! the Process Manager, behind [`crate::ports::ProcessPort`].

use std::path::PathBuf;

use crate::error::InvalidStateTransition;
use crate::ids::{AgentId, ProcessId, SessionId};
use crate::secret::Secret;
use crate::terminal::TerminalSize;
use crate::time::Timestamp;

/// Lifecycle of an OS process (Plan §9.5), owned by the Process Manager. The
/// states are OS facts, not business intent.
///
/// ```text
/// CREATED → STARTING → RUNNING → STOPPING → EXITED | KILLED | CRASHED
/// CREATED → KILLED     STARTING → CRASHED
///                      RUNNING → EXITED | CRASHED | KILLED | LOST
///                      LOST → EXITED | KILLED | CRASHED  (Recovery, S5)
/// ```
///
/// `EXITED` is an exit that was requested or normal (code 0), `CRASHED` one
/// that was neither, `KILLED` the forced end of the tree by Cortex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessState {
    Created,
    Starting,
    Running,
    Stopping,
    Exited,
    Crashed,
    Killed,
    Lost,
}

impl ProcessState {
    pub const MACHINE: &'static str = "process_lifecycle";

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "CREATED",
            Self::Starting => "STARTING",
            Self::Running => "RUNNING",
            Self::Stopping => "STOPPING",
            Self::Exited => "EXITED",
            Self::Crashed => "CRASHED",
            Self::Killed => "KILLED",
            Self::Lost => "LOST",
        }
    }

    /// Validates `self → next`; anything not drawn above, including leaving a
    /// terminal state, is invalid.
    pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition> {
        match (self, next) {
            (Self::Created, Self::Starting | Self::Killed)
            | (Self::Starting, Self::Running | Self::Crashed)
            | (
                Self::Running,
                Self::Stopping | Self::Exited | Self::Crashed | Self::Killed | Self::Lost,
            )
            | (Self::Stopping, Self::Exited | Self::Killed | Self::Crashed)
            | (Self::Lost, Self::Exited | Self::Killed | Self::Crashed) => Ok(next),
            _ => Err(InvalidStateTransition {
                machine: Self::MACHINE,
                from: self.as_str(),
                to: next.as_str(),
            }),
        }
    }
}

/// How a process ended, as observed by the Process Manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessExit {
    /// `EXITED`, `CRASHED` or `KILLED`.
    pub state: ProcessState,
    /// `None` when the OS reported none.
    pub exit_code: Option<i32>,
}

/// Standard stream a line of output was read from; they are never merged.
/// `Event` is no stream of a process: it is a line of the Console feed that
/// Cortex itself wrote (a JSON object, see `feed`) in the same ordered log.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputStream {
    Stdout,
    Stderr,
    Event,
}

impl OutputStream {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::Event => "event",
        }
    }
}

/// The logical owner of a process (Plan §12.4): exactly one Session, and so
/// one Agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessOwner {
    pub session_id: SessionId,
    pub agent_id: AgentId,
}

/// How a process is connected to Cortex.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessIo {
    /// stdin, stdout and stderr are pipes; output is read as lines, per stream.
    Pipes,
    /// The process runs in a pseudoconsole of this size, so it sees a real
    /// terminal: its output is the console's raw VT byte stream and its input
    /// is what Cortex writes to the console. stderr is not separate.
    PseudoConsole(TerminalSize),
}

/// An environment variable added to a process (ADR 0008). The value is a
/// [`Secret`] because it may carry a credential: it is shown by neither `Debug`
/// nor a log. Two variables are equal when the names are and the values match
/// (compared in constant time).
#[derive(Debug, Clone)]
pub struct EnvVar {
    pub name: String,
    pub value: Secret,
}

impl PartialEq for EnvVar {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.value.matches(other.value.expose())
    }
}

impl Eq for EnvVar {}

/// What to launch. The executable is already resolved; it is started
/// directly, never through a shell (Plan §47.5). The one exception is the
/// Windows compatibility layer of a verification (ADR 0020), which names the
/// system's `cmd.exe` with a line it built itself (`options.raw_arguments`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSpec {
    pub executable: PathBuf,
    pub args: Vec<String>,
    pub working_dir: PathBuf,
    /// Variables added to the environment the process inherits from Cortex,
    /// replacing an inherited one of the same name (names are
    /// case-insensitive on Windows). Never part of a log, of
    /// [`ProcessSnapshot::command`] or of a persisted record. With
    /// `options.clear_environment`, these are the whole environment.
    pub environment: Vec<EnvVar>,
    pub owner: ProcessOwner,
    pub io: ProcessIo,
    pub options: SpawnOptions,
}

/// How a process differs from a runtime's (ADR 0020). The default is what
/// every runtime gets: the inherited environment and `args` quoted for the
/// executable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpawnOptions {
    /// Inherit nothing from the Cortex environment: `environment` is all the
    /// process gets (I19's allow-list).
    pub clear_environment: bool,
    /// The command line after the executable, passed to the OS exactly as it
    /// is instead of `args` (which must then be empty). Only the batch-file
    /// layer of a verification builds one, from arguments it validated; the
    /// Processes view shows it as the arguments.
    pub raw_arguments: Option<String>,
}

/// A live process as the Process Manager reports it, for the Processes view.
/// CPU is not measured (Plan §60.3 I-R5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub process_id: ProcessId,
    pub pid: u32,
    /// The Cortex process that launched it.
    pub parent_pid: u32,
    /// Executable file name and arguments, bounded.
    pub command: String,
    pub owner: ProcessOwner,
    pub state: ProcessState,
    pub started_at: Timestamp,
    /// The working set of the main process when it was listed (QUAL-007),
    /// not of its children; `None` when the system did not say.
    pub memory_bytes: Option<u64>,
}

/// What the Process Manager did at boot with the processes an earlier Cortex
/// run left recorded (Plan §31.2 step 8).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OrphanReconciliation {
    /// Live processes of an earlier run whose tree was ended.
    pub terminated: usize,
    /// Records dropped without touching anything: the process was gone, or
    /// its PID belongs to another program now.
    pub dropped: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [ProcessState; 8] = [
        ProcessState::Created,
        ProcessState::Starting,
        ProcessState::Running,
        ProcessState::Stopping,
        ProcessState::Exited,
        ProcessState::Crashed,
        ProcessState::Killed,
        ProcessState::Lost,
    ];

    const VALID: [(ProcessState, ProcessState); 15] = [
        (ProcessState::Created, ProcessState::Starting),
        (ProcessState::Created, ProcessState::Killed),
        (ProcessState::Starting, ProcessState::Running),
        (ProcessState::Starting, ProcessState::Crashed),
        (ProcessState::Running, ProcessState::Stopping),
        (ProcessState::Running, ProcessState::Exited),
        (ProcessState::Running, ProcessState::Crashed),
        (ProcessState::Running, ProcessState::Killed),
        (ProcessState::Running, ProcessState::Lost),
        (ProcessState::Stopping, ProcessState::Exited),
        (ProcessState::Stopping, ProcessState::Killed),
        (ProcessState::Stopping, ProcessState::Crashed),
        (ProcessState::Lost, ProcessState::Exited),
        (ProcessState::Lost, ProcessState::Killed),
        (ProcessState::Lost, ProcessState::Crashed),
    ];

    #[test]
    fn accepts_exactly_the_documented_transitions() {
        for from in ALL {
            for to in ALL {
                let result = from.transition_to(to);
                if VALID.contains(&(from, to)) {
                    assert_eq!(result, Ok(to), "{from:?} -> {to:?} must be valid");
                } else {
                    assert_eq!(
                        result,
                        Err(InvalidStateTransition {
                            machine: ProcessState::MACHINE,
                            from: from.as_str(),
                            to: to.as_str(),
                        }),
                        "{from:?} -> {to:?} must be rejected"
                    );
                }
            }
        }
    }

    #[test]
    fn an_environment_variable_never_shows_its_value() {
        let var = EnvVar {
            name: "CORTEX_TOKEN".to_owned(),
            value: Secret::new("sk-live-123"),
        };

        let shown = format!("{var:?}");

        assert!(shown.contains("CORTEX_TOKEN"));
        assert!(!shown.contains("sk-live-123"), "{shown}");
        assert_eq!(var, var.clone());
        assert_ne!(
            var,
            EnvVar {
                name: "CORTEX_TOKEN".to_owned(),
                value: Secret::new("other"),
            }
        );
    }

    #[test]
    fn an_ended_process_never_runs_again() {
        for ended in [
            ProcessState::Exited,
            ProcessState::Crashed,
            ProcessState::Killed,
        ] {
            for next in ALL {
                assert!(ended.transition_to(next).is_err(), "{ended:?} -> {next:?}");
            }
        }
    }
}
