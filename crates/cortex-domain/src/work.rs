//! Work phase and progress of an Agent (ADR 0018): what the Agent is doing in
//! its current turn and how far its own plan got, derived only from what its
//! runtime reported. Nothing here guesses: a turn whose runtime reported
//! nothing classifiable is `Unclassified`, and a runtime that never wrote a
//! plan has no progress.
//!
//! Ownership: the adapters normalize what their CLI reports into
//! [`RuntimeActivity`] (provider-neutral); the [`WorkTracker`] of each Agent,
//! held by the `SessionRegistry` next to its turns, is the only place that
//! turns those facts into a phase and a progress. The phase is never stored on
//! the Agent (Plan §9.2: the Agent Lifecycle is the executor's availability)
//! and never persisted: it describes a live turn, so a restart starts with
//! none.

use std::collections::HashSet;

use crate::ids::{ExecutionId, SessionId, TaskId};
use crate::runtime::{TurnFailureKind, TurnOutcome};
use crate::time::Timestamp;

/// What a runtime reports while a turn runs, normalized by its adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeActivity {
    /// The runtime started a tool call. `call_id` is the runtime's own id of
    /// the call, used only to match its end.
    ToolStarted {
        call_id: String,
        tool: ToolKind,
        detail: ToolDetail,
    },
    /// A tool call ended; `succeeded` is false when the runtime reported it
    /// failed (an error result, a non-zero exit code). `output` is the text
    /// the runtime gave as its result, when it gave one.
    ToolFinished {
        call_id: String,
        succeeded: bool,
        output: Option<String>,
    },
    /// The runtime wrote its plan (Claude Code `TodoWrite`, Codex `todo_list`,
    /// ACP `plan`): every step, as the runtime last wrote it.
    PlanUpdated { steps: Vec<PlanStepStatus> },
    /// The runtime asked for a permission and the adapter denied it: the step
    /// that needed it did not run (until the Permission System, V2, every
    /// request is denied). `call_id` names the tool call that needed it, when
    /// the runtime says: its failed end is the denial, not a result.
    PermissionDenied { call_id: Option<String> },
    /// Text the runtime gave as its reasoning, only when it supplied some:
    /// the Console feed shows it and the tracker ignores it.
    Reasoning { text: String },
}

/// What a runtime said about the tool call it started, as its CLI reported
/// it; a field is `None` when the CLI did not say. Shown in the Console feed,
/// never read to classify the call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolDetail {
    /// The CLI's own name of the tool (what tells apart the `Other` ones:
    /// subagents, MCP tools).
    pub name: Option<String>,
    /// The file path, the pattern or query, the URL or the command it acts on.
    pub target: Option<String>,
}

/// The kind of a tool call, as the adapter recognized it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolKind {
    /// Reads files or folders.
    Read,
    /// Searches files or their content.
    Search,
    /// Reads the web.
    Fetch,
    /// Creates, changes, moves or deletes files.
    Edit,
    /// Runs a shell command; `command` when the runtime gave its text: the
    /// classifier reads it, and the Console feed shows it unless the call's
    /// `ToolDetail` already has a target.
    Execute { command: Option<String> },
    /// A tool whose only purpose is planning (Claude Code `ExitPlanMode`).
    Plan,
    /// Anything else (subagents, MCP tools, unknown tools).
    Other,
}

impl ToolKind {
    /// The `reason` of a phase this kind of call set.
    fn reason(&self) -> &'static str {
        match self {
            Self::Read => "tool_read",
            Self::Search => "tool_search",
            Self::Fetch => "tool_fetch",
            Self::Edit => "tool_edit",
            Self::Execute { .. } => "tool_execute",
            Self::Plan => "tool_plan",
            Self::Other => "tool_other",
        }
    }
}

/// The state of one step of a runtime's plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlanStepStatus {
    Pending,
    InProgress,
    Completed,
}

/// The standardized work phases (ADR 0018). The stable ids (`as_str`) are the
/// contract with every surface; the labels people read are the surfaces' own
/// single mapping. The canonical names, in the order of the session's prompt,
/// are in the ADR.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkPhase {
    /// A turn runs and nothing it reported says which phase it is in.
    Unclassified,
    /// "Definindo escopo". No runtime reports it yet: it has no producer.
    Scoping,
    Planning,
    Researching,
    WritingCode,
    RunningCommands,
    RunningTests,
    /// "Revisando". No runtime reports it yet: it has no producer.
    Reviewing,
    /// Changing code after a test run failed in the same turn.
    Fixing,
    /// "Aguardando aprovação". No producer until the Permission System (V2):
    /// the adapters deny every request instead of waiting.
    AwaitingApproval,
    /// The turn completed (the runtime's own completion contract).
    Finished,
    /// A permission the runtime needed was denied.
    Blocked,
}

impl WorkPhase {
    pub const ALL: [Self; 12] = [
        Self::Unclassified,
        Self::Scoping,
        Self::Planning,
        Self::Researching,
        Self::WritingCode,
        Self::RunningCommands,
        Self::RunningTests,
        Self::Reviewing,
        Self::Fixing,
        Self::AwaitingApproval,
        Self::Finished,
        Self::Blocked,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unclassified => "unclassified",
            Self::Scoping => "scoping",
            Self::Planning => "planning",
            Self::Researching => "researching",
            Self::WritingCode => "writing_code",
            Self::RunningCommands => "running_commands",
            Self::RunningTests => "running_tests",
            Self::Reviewing => "reviewing",
            Self::Fixing => "fixing",
            Self::AwaitingApproval => "awaiting_approval",
            Self::Finished => "finished",
            Self::Blocked => "blocked",
        }
    }
}

/// Where the Agent's latest turn stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkTurn {
    /// No turn since the session opened (or no session).
    Idle,
    Running,
    Completed,
    /// `interrupt` ended it.
    Interrupted,
    /// The runtime reported an error, or the turn's process ended without a
    /// result.
    Failed,
}

impl WorkTurn {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
        }
    }
}

/// The steps of the runtime's latest plan that it marked completed, out of
/// all its steps. It measures the runtime's own plan, never the Task: a plan
/// with every step completed is not a completed Task, which only the turn's
/// end and the Orchestrator decide. `total` is at least 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepProgress {
    pub completed: u32,
    pub total: u32,
}

impl StepProgress {
    /// Plans longer than this are not shown as progress: no runtime writes
    /// one, so such a list is not a plan.
    pub const MAX_STEPS: usize = 200;

    /// `None` for an empty plan or one over [`Self::MAX_STEPS`].
    pub fn of(steps: &[PlanStepStatus]) -> Option<Self> {
        if steps.is_empty() || steps.len() > Self::MAX_STEPS {
            return None;
        }
        let completed = steps
            .iter()
            .filter(|step| **step == PlanStepStatus::Completed)
            .count();
        Some(Self {
            completed: u32::try_from(completed).ok()?,
            total: u32::try_from(steps.len()).ok()?,
        })
    }
}

/// What the tracker says now. `revision` grows by one with every change and
/// never goes back while the Core runs, across the Agent's sessions, so a
/// reader keeps the snapshot with the greatest one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkSnapshot {
    pub revision: u64,
    pub turn: WorkTurn,
    /// `None` without a turn, after a failed or interrupted one, and in
    /// terminal mode (which reports no activity).
    pub phase: Option<WorkPhase>,
    /// `None` while the runtime wrote no plan in the current turn.
    pub progress: Option<StepProgress>,
    /// When the latest change happened; `None` before the first.
    pub updated_at: Option<Timestamp>,
}

impl Default for WorkSnapshot {
    fn default() -> Self {
        WorkTracker::default().snapshot()
    }
}

/// An Agent's work state with the ids of the turn it describes: the session,
/// and the attempt and Task when the turn was a Task's. They stay those of
/// that turn after it ends, so `Finished` names the Task it finished.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentWork {
    pub snapshot: WorkSnapshot,
    pub session_id: Option<SessionId>,
    pub execution_id: Option<ExecutionId>,
    pub task_id: Option<TaskId>,
}

/// Why the snapshot changed: the `reason` of the events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkReason {
    TurnStarted,
    /// The input of a started turn could not be sent: the turn never ran.
    TurnNotStarted,
    TurnCompleted,
    TurnInterrupted,
    TurnFailed,
    SessionEnded,
    /// A tool call of the kind the text names (`tool_read`, ...).
    Tool(&'static str),
    /// An edit after a test run of the same turn failed.
    EditAfterFailedTests,
    /// A shell command that runs a known test runner.
    TestCommand,
    PlanUpdated,
    PermissionDenied,
}

impl WorkReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TurnStarted => "turn_started",
            Self::TurnNotStarted => "turn_not_started",
            Self::TurnCompleted => "turn_completed",
            Self::TurnInterrupted => "turn_interrupted",
            Self::TurnFailed => "turn_failed",
            Self::SessionEnded => "session_ended",
            Self::Tool(reason) => reason,
            Self::EditAfterFailedTests => "tool_edit_after_failed_tests",
            Self::TestCommand => "tool_execute_tests",
            Self::PlanUpdated => "plan_updated",
            Self::PermissionDenied => "permission_denied",
        }
    }
}

/// One change of a tracker, before and after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkChange {
    pub before: WorkSnapshot,
    pub after: WorkSnapshot,
    pub reason: WorkReason,
}

impl WorkChange {
    pub fn phase_changed(&self) -> bool {
        self.before.phase != self.after.phase
    }

    pub fn progress_changed(&self) -> bool {
        self.before.progress != self.after.progress
    }
}

/// Test runs whose end is still awaited, per turn; more are not tracked (an
/// untracked test run simply cannot turn a later edit into `Fixing`).
const MAX_OPEN_TESTS: usize = 64;

/// The work state of one Agent. Every method returns the change it made, or
/// `None` when nothing a reader sees changed (a repeated phase, an activity
/// outside a running turn): duplicates and stale facts publish nothing.
///
/// Rules (ADR 0018): a turn starts `Unclassified` with no progress; while it
/// runs, the latest activity sets the phase (read/search/fetch → Researching,
/// edit → Writing code, or Fixing after a failed test run, shell → Running
/// commands, or Running tests for a known test runner, a plan tool →
/// Planning, a denied permission → Blocked, any other tool → Unclassified);
/// a written plan sets the progress, and the phase to Planning only before
/// any other tool of the turn. The turn's end is final for that turn: it
/// completes `Finished` (progress kept as the runtime left it), or ends with
/// no phase when it failed or was interrupted. The session's end clears all.
#[derive(Debug, Clone)]
pub struct WorkTracker {
    revision: u64,
    turn: WorkTurn,
    phase: Option<WorkPhase>,
    progress: Option<StepProgress>,
    updated_at: Option<Timestamp>,
    /// A tool other than a plan ran in this turn.
    worked: bool,
    open_tests: HashSet<String>,
    /// The latest test run of this turn failed and none passed since.
    tests_failing: bool,
    /// What the turn left before it started, to give back if it never ran.
    before_turn: Option<(WorkTurn, Option<WorkPhase>, Option<StepProgress>)>,
}

impl Default for WorkTracker {
    fn default() -> Self {
        Self {
            revision: 0,
            turn: WorkTurn::Idle,
            phase: None,
            progress: None,
            updated_at: None,
            worked: false,
            open_tests: HashSet::new(),
            tests_failing: false,
            before_turn: None,
        }
    }
}

impl WorkTracker {
    pub fn snapshot(&self) -> WorkSnapshot {
        WorkSnapshot {
            revision: self.revision,
            turn: self.turn,
            phase: self.phase,
            progress: self.progress,
            updated_at: self.updated_at,
        }
    }

    /// A turn was handed to the runtime. A turn that starts while another
    /// runs (an input the runtime queues) changes nothing: the running one
    /// goes on.
    pub fn turn_started(&mut self, now: Timestamp) -> Option<WorkChange> {
        if self.turn == WorkTurn::Running {
            return None;
        }
        self.before_turn = Some((self.turn, self.phase, self.progress));
        self.reset_turn_facts();
        self.apply(
            WorkTurn::Running,
            Some(WorkPhase::Unclassified),
            None,
            WorkReason::TurnStarted,
            now,
        )
    }

    /// The input of the turn [`Self::turn_started`] began could not be sent:
    /// what the previous turn left is shown again.
    pub fn turn_not_started(&mut self, now: Timestamp) -> Option<WorkChange> {
        if self.turn != WorkTurn::Running {
            return None;
        }
        let (turn, phase, progress) = self.before_turn.take()?;
        self.reset_turn_facts();
        self.apply(turn, phase, progress, WorkReason::TurnNotStarted, now)
    }

    /// The running turn ended. An end without a running turn is stale.
    pub fn turn_ended(&mut self, outcome: &TurnOutcome, now: Timestamp) -> Option<WorkChange> {
        if self.turn != WorkTurn::Running {
            return None;
        }
        self.before_turn = None;
        let progress = self.progress;
        match outcome {
            TurnOutcome::Completed { .. } => self.apply(
                WorkTurn::Completed,
                Some(WorkPhase::Finished),
                progress,
                WorkReason::TurnCompleted,
                now,
            ),
            TurnOutcome::Failed { cause } if cause.kind == TurnFailureKind::Interrupted => self
                .apply(
                    WorkTurn::Interrupted,
                    None,
                    progress,
                    WorkReason::TurnInterrupted,
                    now,
                ),
            TurnOutcome::Failed { .. } => self.apply(
                WorkTurn::Failed,
                None,
                progress,
                WorkReason::TurnFailed,
                now,
            ),
        }
    }

    /// Something the runtime reported. Outside a running turn it is stale (a
    /// late line of an ended turn) and changes nothing.
    pub fn activity(&mut self, activity: &RuntimeActivity, now: Timestamp) -> Option<WorkChange> {
        if self.turn != WorkTurn::Running {
            return None;
        }
        let progress = self.progress;
        match activity {
            RuntimeActivity::ToolStarted { call_id, tool, .. } => {
                let (phase, reason) = match tool {
                    ToolKind::Plan => (WorkPhase::Planning, WorkReason::Tool(tool.reason())),
                    ToolKind::Read | ToolKind::Search | ToolKind::Fetch => {
                        (WorkPhase::Researching, WorkReason::Tool(tool.reason()))
                    }
                    ToolKind::Edit if self.tests_failing => {
                        (WorkPhase::Fixing, WorkReason::EditAfterFailedTests)
                    }
                    ToolKind::Edit => (WorkPhase::WritingCode, WorkReason::Tool(tool.reason())),
                    ToolKind::Execute { command } => {
                        if command.as_deref().is_some_and(is_test_command) {
                            if self.open_tests.len() < MAX_OPEN_TESTS {
                                self.open_tests.insert(call_id.clone());
                            }
                            (WorkPhase::RunningTests, WorkReason::TestCommand)
                        } else {
                            (WorkPhase::RunningCommands, WorkReason::Tool(tool.reason()))
                        }
                    }
                    ToolKind::Other => (WorkPhase::Unclassified, WorkReason::Tool(tool.reason())),
                };
                if *tool != ToolKind::Plan {
                    self.worked = true;
                }
                self.apply(WorkTurn::Running, Some(phase), progress, reason, now)
            }
            RuntimeActivity::ToolFinished {
                call_id, succeeded, ..
            } => {
                if self.open_tests.remove(call_id) {
                    self.tests_failing = !succeeded;
                }
                None
            }
            RuntimeActivity::Reasoning { .. } => None,
            RuntimeActivity::PlanUpdated { steps } => {
                let phase = if self.worked {
                    self.phase
                } else {
                    Some(WorkPhase::Planning)
                };
                self.apply(
                    WorkTurn::Running,
                    phase,
                    StepProgress::of(steps),
                    WorkReason::PlanUpdated,
                    now,
                )
            }
            RuntimeActivity::PermissionDenied { call_id } => {
                // A denied test run never ran: its failed end says nothing
                // about the tests. Without the call's id, no open test run
                // can be trusted to have run.
                match call_id {
                    Some(call_id) => {
                        self.open_tests.remove(call_id);
                    }
                    None => self.open_tests.clear(),
                }
                self.worked = true;
                self.apply(
                    WorkTurn::Running,
                    Some(WorkPhase::Blocked),
                    progress,
                    WorkReason::PermissionDenied,
                    now,
                )
            }
        }
    }

    /// The session ended (stop, crash, release): nothing it reported is
    /// current any more.
    pub fn session_ended(&mut self, now: Timestamp) -> Option<WorkChange> {
        self.before_turn = None;
        self.reset_turn_facts();
        self.apply(WorkTurn::Idle, None, None, WorkReason::SessionEnded, now)
    }

    fn reset_turn_facts(&mut self) {
        self.worked = false;
        self.open_tests.clear();
        self.tests_failing = false;
    }

    fn apply(
        &mut self,
        turn: WorkTurn,
        phase: Option<WorkPhase>,
        progress: Option<StepProgress>,
        reason: WorkReason,
        now: Timestamp,
    ) -> Option<WorkChange> {
        if (turn, phase, progress) == (self.turn, self.phase, self.progress) {
            return None;
        }
        let before = self.snapshot();
        self.turn = turn;
        self.phase = phase;
        self.progress = progress;
        self.revision += 1;
        self.updated_at = Some(now);
        Some(WorkChange {
            before,
            after: self.snapshot(),
            reason,
        })
    }
}

/// Whether a shell command runs a known test runner (ADR 0018 lists them).
/// Every part of a compound command counts (`cd app && npm test`), and the
/// command string a shell is asked to run is read too (`powershell.exe
/// -Command 'cargo test'`, how Codex runs commands on Windows).
pub fn is_test_command(command: &str) -> bool {
    runs_tests(command, 0)
}

/// Shells nested deeper than this are not read.
const MAX_SHELL_DEPTH: u8 = 3;

fn runs_tests(command: &str, depth: u8) -> bool {
    segments(command)
        .iter()
        .any(|segment| segment_runs_tests(tokens(segment), depth))
}

/// Words that run the word after them as the program.
const WRAPPERS: &[&str] = &["npx", "bunx", "pnpx", "time", "dotenv", "cross-env"];
/// Two-word wrappers: `uv run pytest`, `poetry run python -m pytest`.
const WRAPPER_PAIRS: &[(&str, &str)] = &[
    ("uv", "run"),
    ("poetry", "run"),
    ("pipenv", "run"),
    ("hatch", "run"),
];
/// Package tools whose subcommand runs a program: a test run when that
/// program only runs tests (`bundle exec rspec`, `pnpm dlx vitest`).
const PACKAGE_RUNNERS: &[&str] = &["bundle", "pnpm", "yarn", "bun"];
/// Shells whose command string (after one of `SHELL_COMMAND_FLAGS`) is read.
const SHELLS: &[&str] = &["powershell", "pwsh", "cmd", "bash", "sh", "zsh", "dash"];
const SHELL_COMMAND_FLAGS: &[&str] = &["-command", "-c", "/c", "/k", "-lc", "-ic", "-ec"];
/// Programs that only run tests.
const TEST_PROGRAMS: &[&str] = &[
    "pytest",
    "py.test",
    "vitest",
    "jest",
    "mocha",
    "ava",
    "rspec",
    "phpunit",
    "ctest",
    "tox",
    "nox",
    "cargo-nextest",
    "invoke-pester",
];
/// Programs whose subcommand says whether they run tests.
const TEST_SUBCOMMANDS: &[(&str, &[&str])] = &[
    ("cargo", &["test", "t", "nextest"]),
    ("npm", &["test", "t"]),
    ("pnpm", &["test", "t"]),
    ("yarn", &["test"]),
    ("bun", &["test"]),
    ("deno", &["test"]),
    ("go", &["test"]),
    ("dotnet", &["test"]),
    ("swift", &["test"]),
    ("mix", &["test"]),
    ("mvn", &["test", "verify"]),
    ("mvnw", &["test", "verify"]),
    ("gradle", &["test", "check"]),
    ("gradlew", &["test", "check"]),
    ("make", &["test", "check"]),
    ("playwright", &["test"]),
];
/// Package managers whose `run <script>` runs a test script when the script's
/// name starts with `test` (`npm run test:unit`).
const SCRIPT_RUNNERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

/// The parts of a command line, split at `;`, `&`, `|` and line ends outside
/// quotes.
fn segments(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    for c in command.chars() {
        match quote {
            Some(open) if c == open => {
                quote = None;
                current.push(c);
            }
            Some(_) => current.push(c),
            None if matches!(c, '"' | '\'') => {
                quote = Some(c);
                current.push(c);
            }
            None if matches!(c, '\n' | ';' | '&' | '|') => {
                segments.push(std::mem::take(&mut current))
            }
            None => current.push(c),
        }
    }
    segments.push(current);
    segments
}

/// The words of one part, a quoted run being one word without its quotes.
fn tokens(segment: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote = None;
    for c in segment.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => current.push(c),
            None if matches!(c, '"' | '\'') => {
                quote = Some(c);
                in_token = true;
            }
            None if c.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            None => {
                current.push(c);
                in_token = true;
            }
        }
    }
    if in_token {
        tokens.push(current);
    }
    tokens
        .into_iter()
        .map(|token| token.trim_matches(['(', ')', '`']).to_owned())
        .filter(|token| !token.is_empty())
        .collect()
}

fn segment_runs_tests(tokens: Vec<String>, depth: u8) -> bool {
    let mut words = tokens
        .into_iter()
        .skip_while(|word| is_env_assignment(word))
        .peekable();
    let mut program = match words.next() {
        Some(word) => program_name(&word),
        None => return false,
    };
    loop {
        if WRAPPERS.contains(&program.as_str()) {
            match words.find(|word| !is_env_assignment(word) && !word.starts_with('-')) {
                Some(next) => program = program_name(&next),
                None => return false,
            }
            continue;
        }
        if let Some(&(_, second)) = WRAPPER_PAIRS
            .iter()
            .find(|(first, _)| *first == program.as_str())
            && words
                .peek()
                .is_some_and(|word| word.eq_ignore_ascii_case(second))
        {
            words.next();
            match words.next() {
                Some(next) => program = program_name(&next),
                None => return false,
            }
            continue;
        }
        if SHELLS.contains(&program.as_str()) {
            // Options until the one that takes the command; a script file
            // instead of a command string is not read.
            while let Some(word) = words.next() {
                let flag = word.to_ascii_lowercase();
                if SHELL_COMMAND_FLAGS.contains(&flag.as_str()) {
                    let rest: Vec<String> = words.collect();
                    return depth < MAX_SHELL_DEPTH && runs_tests(&rest.join(" "), depth + 1);
                }
                if !flag.starts_with('-') && !flag.starts_with('/') {
                    return false;
                }
            }
            return false;
        }
        if matches!(program.as_str(), "python" | "python3" | "py")
            && words.peek().is_some_and(|word| word == "-m")
        {
            words.next();
            return words
                .next()
                .is_some_and(|module| matches!(module.as_str(), "pytest" | "unittest"));
        }
        break;
    }
    if TEST_PROGRAMS.contains(&program.as_str()) {
        return true;
    }
    let mut arguments = words
        .filter(|word| !word.starts_with('-') && !word.starts_with('+'))
        .map(|word| word.to_ascii_lowercase());
    let Some(subcommand) = arguments.next() else {
        return false;
    };
    if SCRIPT_RUNNERS.contains(&program.as_str()) && subcommand == "run" {
        return arguments
            .next()
            .is_some_and(|script| script.starts_with("test"));
    }
    if program == "yarn" && subcommand.starts_with("test") {
        return true;
    }
    if PACKAGE_RUNNERS.contains(&program.as_str())
        && arguments
            .next()
            .is_some_and(|runs| TEST_PROGRAMS.contains(&runs.as_str()))
    {
        return true;
    }
    TEST_SUBCOMMANDS
        .iter()
        .find(|(name, _)| *name == program.as_str())
        .is_some_and(|(_, subcommands)| subcommands.contains(&subcommand.as_str()))
}

/// `NAME=value` before a program.
fn is_env_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The program a word names: its file name, lowercased, without a Windows
/// executable extension (`C:\tools\Cargo.EXE` → `cargo`).
fn program_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let lower = name.to_ascii_lowercase();
    [".exe", ".cmd", ".bat", ".ps1"]
        .iter()
        .find_map(|extension| lower.strip_suffix(extension))
        .map_or_else(|| lower.clone(), str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::TurnFailure;

    fn at(millis: i64) -> Timestamp {
        Timestamp::from_unix_millis(millis)
    }

    fn tool(call_id: &str, tool: ToolKind) -> RuntimeActivity {
        RuntimeActivity::ToolStarted {
            call_id: call_id.to_owned(),
            tool,
            detail: ToolDetail::default(),
        }
    }

    fn execute(call_id: &str, command: &str) -> RuntimeActivity {
        tool(
            call_id,
            ToolKind::Execute {
                command: Some(command.to_owned()),
            },
        )
    }

    fn finished(call_id: &str, succeeded: bool) -> RuntimeActivity {
        RuntimeActivity::ToolFinished {
            call_id: call_id.to_owned(),
            succeeded,
            output: None,
        }
    }

    fn plan(steps: &[PlanStepStatus]) -> RuntimeActivity {
        RuntimeActivity::PlanUpdated {
            steps: steps.to_vec(),
        }
    }

    fn failed(kind: TurnFailureKind) -> TurnOutcome {
        TurnOutcome::Failed {
            cause: TurnFailure {
                kind,
                message: "x".to_owned(),
            },
        }
    }

    fn completed() -> TurnOutcome {
        TurnOutcome::Completed { result: None }
    }

    fn running() -> WorkTracker {
        let mut tracker = WorkTracker::default();
        tracker.turn_started(at(1)).unwrap();
        tracker
    }

    fn phase(tracker: &WorkTracker) -> Option<WorkPhase> {
        tracker.snapshot().phase
    }

    use PlanStepStatus::{Completed, InProgress, Pending};

    #[test]
    fn every_phase_has_a_distinct_stable_id() {
        let ids: HashSet<&str> = WorkPhase::ALL.iter().map(|phase| phase.as_str()).collect();
        assert_eq!(ids.len(), WorkPhase::ALL.len());
        assert_eq!(WorkPhase::RunningTests.as_str(), "running_tests");
        assert_eq!(WorkPhase::AwaitingApproval.as_str(), "awaiting_approval");
        assert_eq!(WorkPhase::Finished.as_str(), "finished");
    }

    #[test]
    fn a_new_tracker_has_no_turn_phase_progress_or_revision() {
        let snapshot = WorkTracker::default().snapshot();
        assert_eq!(snapshot.turn, WorkTurn::Idle);
        assert_eq!(snapshot.phase, None);
        assert_eq!(snapshot.progress, None);
        assert_eq!(snapshot.revision, 0);
        assert_eq!(snapshot.updated_at, None);
    }

    #[test]
    fn a_turn_starts_unclassified_until_the_runtime_reports_something() {
        let mut tracker = WorkTracker::default();
        let change = tracker.turn_started(at(5)).unwrap();

        assert_eq!(change.before.phase, None);
        assert_eq!(change.after.phase, Some(WorkPhase::Unclassified));
        assert_eq!(change.after.turn, WorkTurn::Running);
        assert_eq!(change.after.revision, 1);
        assert_eq!(change.after.updated_at, Some(at(5)));
        assert_eq!(change.reason, WorkReason::TurnStarted);
        assert!(change.phase_changed() && !change.progress_changed());
    }

    #[test]
    fn each_tool_kind_maps_to_its_phase() {
        let cases = [
            (ToolKind::Read, WorkPhase::Researching),
            (ToolKind::Search, WorkPhase::Researching),
            (ToolKind::Fetch, WorkPhase::Researching),
            (ToolKind::Edit, WorkPhase::WritingCode),
            (
                ToolKind::Execute { command: None },
                WorkPhase::RunningCommands,
            ),
            (ToolKind::Plan, WorkPhase::Planning),
            (ToolKind::Other, WorkPhase::Unclassified),
        ];
        for (kind, expected) in cases {
            let mut tracker = running();
            tracker.activity(&tool("c1", ToolKind::Read), at(2));
            tracker.activity(&tool("c2", kind.clone()), at(3));
            assert_eq!(phase(&tracker), Some(expected), "{kind:?}");
        }
    }

    #[test]
    fn a_known_test_runner_is_running_tests_and_anything_else_a_command() {
        let mut tracker = running();
        tracker.activity(&execute("c1", "cargo test -p cortex-domain"), at(2));
        assert_eq!(phase(&tracker), Some(WorkPhase::RunningTests));
        tracker.activity(&execute("c2", "cargo build"), at(3));
        assert_eq!(phase(&tracker), Some(WorkPhase::RunningCommands));
    }

    #[test]
    fn an_edit_after_a_failed_test_run_is_fixing_until_a_test_run_passes() {
        let mut tracker = running();
        tracker.activity(&execute("t1", "npm test"), at(2));
        tracker.activity(&finished("t1", false), at(3));
        let change = tracker
            .activity(&tool("e1", ToolKind::Edit), at(4))
            .unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::Fixing));
        assert_eq!(change.reason, WorkReason::EditAfterFailedTests);

        tracker.activity(&execute("t2", "npm test"), at(5));
        tracker.activity(&finished("t2", true), at(6));
        tracker.activity(&tool("e2", ToolKind::Edit), at(7));
        assert_eq!(phase(&tracker), Some(WorkPhase::WritingCode));
    }

    #[test]
    fn a_failed_command_that_is_not_a_test_run_does_not_make_an_edit_fixing() {
        let mut tracker = running();
        tracker.activity(&execute("c1", "cargo build"), at(2));
        tracker.activity(&finished("c1", false), at(3));
        tracker.activity(&tool("e1", ToolKind::Edit), at(4));
        assert_eq!(phase(&tracker), Some(WorkPhase::WritingCode));
    }

    #[test]
    fn a_failed_test_run_of_a_previous_turn_does_not_carry_over() {
        let mut tracker = running();
        tracker.activity(&execute("t1", "pytest"), at(2));
        tracker.activity(&finished("t1", false), at(3));
        tracker.turn_ended(&completed(), at(4));
        tracker.turn_started(at(5));
        tracker.activity(&tool("e1", ToolKind::Edit), at(6));
        assert_eq!(phase(&tracker), Some(WorkPhase::WritingCode));
    }

    #[test]
    fn a_plan_sets_the_progress_and_is_planning_only_before_other_tools() {
        let mut tracker = running();
        let change = tracker
            .activity(&plan(&[Completed, InProgress, Pending]), at(2))
            .unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::Planning));
        assert_eq!(
            change.after.progress,
            Some(StepProgress {
                completed: 1,
                total: 3
            })
        );
        assert!(change.phase_changed() && change.progress_changed());

        tracker.activity(&tool("c1", ToolKind::Edit), at(3));
        let change = tracker
            .activity(&plan(&[Completed, Completed, InProgress]), at(4))
            .unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::WritingCode));
        assert!(!change.phase_changed() && change.progress_changed());
    }

    #[test]
    fn an_empty_or_absurd_plan_is_unknown_progress() {
        assert_eq!(StepProgress::of(&[]), None);
        assert_eq!(
            StepProgress::of(&vec![Pending; StepProgress::MAX_STEPS + 1]),
            None
        );
        assert_eq!(
            StepProgress::of(&[Completed, Completed]),
            Some(StepProgress {
                completed: 2,
                total: 2
            })
        );
    }

    #[test]
    fn a_denied_permission_is_blocked_until_the_next_activity() {
        let mut tracker = running();
        let change = tracker
            .activity(&RuntimeActivity::PermissionDenied { call_id: None }, at(2))
            .unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::Blocked));
        assert_eq!(change.reason, WorkReason::PermissionDenied);
        tracker.activity(&tool("c1", ToolKind::Read), at(3));
        assert_eq!(phase(&tracker), Some(WorkPhase::Researching));
    }

    #[test]
    fn a_denied_test_run_is_no_failed_test_run() {
        for call_id in [Some("t1".to_owned()), None] {
            let mut tracker = running();
            tracker.activity(&execute("t1", "cargo test"), at(2));
            tracker.activity(
                &RuntimeActivity::PermissionDenied {
                    call_id: call_id.clone(),
                },
                at(3),
            );
            tracker.activity(&finished("t1", false), at(4));
            tracker.activity(&tool("e1", ToolKind::Edit), at(5));
            assert_eq!(phase(&tracker), Some(WorkPhase::WritingCode), "{call_id:?}");
        }
    }

    #[test]
    fn repeating_the_same_phase_or_plan_changes_nothing() {
        let mut tracker = running();
        assert!(
            tracker
                .activity(&tool("c1", ToolKind::Read), at(2))
                .is_some()
        );
        let revision = tracker.snapshot().revision;
        assert!(
            tracker
                .activity(&tool("c2", ToolKind::Search), at(3))
                .is_none()
        );
        assert!(tracker.activity(&finished("c2", true), at(4)).is_none());
        assert!(tracker.activity(&plan(&[Pending]), at(5)).is_some());
        assert!(tracker.activity(&plan(&[Pending]), at(6)).is_none());
        assert_eq!(tracker.snapshot().revision, revision + 1);
        assert_eq!(tracker.snapshot().updated_at, Some(at(5)));
    }

    #[test]
    fn a_completed_turn_is_finished_and_keeps_the_progress_the_runtime_left() {
        let mut tracker = running();
        tracker.activity(&plan(&[Completed, Pending]), at(2));
        let change = tracker.turn_ended(&completed(), at(3)).unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::Finished));
        assert_eq!(change.after.turn, WorkTurn::Completed);
        assert_eq!(
            change.after.progress,
            Some(StepProgress {
                completed: 1,
                total: 2
            }),
            "the turn's end never completes the plan by itself"
        );
    }

    #[test]
    fn a_failed_or_interrupted_turn_ends_with_no_phase() {
        for (kind, turn, reason) in [
            (
                TurnFailureKind::Interrupted,
                WorkTurn::Interrupted,
                WorkReason::TurnInterrupted,
            ),
            (
                TurnFailureKind::RuntimeError,
                WorkTurn::Failed,
                WorkReason::TurnFailed,
            ),
            (
                TurnFailureKind::ProcessExited,
                WorkTurn::Failed,
                WorkReason::TurnFailed,
            ),
        ] {
            let mut tracker = running();
            tracker.activity(&tool("c1", ToolKind::Edit), at(2));
            let change = tracker.turn_ended(&failed(kind), at(3)).unwrap();
            assert_eq!(change.after.phase, None, "{kind:?}");
            assert_eq!(change.after.turn, turn);
            assert_eq!(change.reason, reason);
        }
    }

    #[test]
    fn nothing_reported_outside_a_running_turn_changes_the_state() {
        let mut idle = WorkTracker::default();
        assert!(idle.activity(&tool("c1", ToolKind::Edit), at(1)).is_none());
        assert!(idle.turn_ended(&completed(), at(1)).is_none());
        assert!(idle.turn_not_started(at(1)).is_none());

        let mut done = running();
        done.turn_ended(&completed(), at(2));
        let snapshot = done.snapshot();
        assert!(
            done.activity(&tool("late", ToolKind::Edit), at(3))
                .is_none()
        );
        assert!(done.activity(&plan(&[Completed]), at(3)).is_none());
        assert!(
            done.turn_ended(&failed(TurnFailureKind::RuntimeError), at(3))
                .is_none()
        );
        assert_eq!(
            done.snapshot(),
            snapshot,
            "a late fact never overwrites the end"
        );
    }

    #[test]
    fn a_queued_turn_does_not_restart_the_running_one() {
        let mut tracker = running();
        tracker.activity(&tool("c1", ToolKind::Edit), at(2));
        assert!(tracker.turn_started(at(3)).is_none());
        assert_eq!(phase(&tracker), Some(WorkPhase::WritingCode));
    }

    #[test]
    fn a_new_turn_starts_over_without_the_previous_progress() {
        let mut tracker = running();
        tracker.activity(&plan(&[Completed, Completed]), at(2));
        tracker.turn_ended(&completed(), at(3));
        let change = tracker.turn_started(at(4)).unwrap();
        assert_eq!(change.after.phase, Some(WorkPhase::Unclassified));
        assert_eq!(change.after.progress, None);
        assert!(change.progress_changed());
    }

    #[test]
    fn a_turn_that_never_ran_gives_back_what_the_previous_turn_left() {
        let mut tracker = running();
        tracker.activity(&plan(&[Completed]), at(2));
        tracker.turn_ended(&completed(), at(3));
        let left = tracker.snapshot();
        tracker.turn_started(at(4));
        let change = tracker.turn_not_started(at(5)).unwrap();
        assert_eq!(change.reason, WorkReason::TurnNotStarted);
        assert_eq!(change.after.phase, left.phase);
        assert_eq!(change.after.progress, left.progress);
        assert_eq!(change.after.turn, WorkTurn::Completed);
        assert!(
            change.after.revision > left.revision,
            "the revision never goes back"
        );
    }

    #[test]
    fn the_session_end_clears_everything_once_and_keeps_the_revision_growing() {
        let mut tracker = running();
        tracker.activity(&plan(&[Pending]), at(2));
        let revision = tracker.snapshot().revision;
        let change = tracker.session_ended(at(3)).unwrap();
        assert_eq!(change.after.phase, None);
        assert_eq!(change.after.progress, None);
        assert_eq!(change.after.turn, WorkTurn::Idle);
        assert_eq!(change.after.revision, revision + 1);
        assert!(tracker.session_ended(at(4)).is_none());
        let next = tracker.turn_started(at(5)).unwrap();
        assert!(next.after.revision > change.after.revision);
    }

    #[test]
    fn test_runners_are_recognized_in_their_usual_forms() {
        for command in [
            "cargo test",
            "cargo +nightly test -p x",
            "cargo nextest run",
            "C:\\Users\\me\\.cargo\\bin\\cargo.exe test",
            "npm test",
            "npm run test:unit",
            "pnpm test",
            "yarn test:e2e",
            "bun test",
            "npx vitest run",
            "npx --yes jest",
            "vitest",
            "pytest -q tests/",
            "python -m pytest",
            "python3 -m unittest discover",
            "uv run pytest",
            "go test ./...",
            "dotnet test",
            "mvn verify",
            "./gradlew test",
            "make check",
            "bundle exec rspec",
            "pnpm exec vitest run",
            "CI=1 npm test",
            "cd apps/desktop/ui && npm test",
            "cargo fmt --check; cargo test",
            "Invoke-Pester",
            "\"C:\\WINDOWS\\System32\\WindowsPowerShell\\v1.0\\powershell.exe\" -Command 'cargo test'",
            "\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoProfile -Command \"npm test\"",
            "powershell -Command 'cd app; cargo test --workspace'",
            "bash -lc 'cd app && npm run test:unit'",
            "cmd /c npm test",
        ] {
            assert!(is_test_command(command), "{command}");
        }
    }

    #[test]
    fn other_commands_are_not_test_runs() {
        for command in [
            "",
            "ls -la",
            "cargo build",
            "cargo clippy --all-targets",
            "npm install",
            "npm run build",
            "npm run lint -- --fix",
            "git status",
            "cat test.txt",
            "echo test",
            "grep -rn test src",
            "python script.py test",
            "make",
            "npx prettier --check .",
            "TEST=1",
            "powershell -Command 'Get-ChildItem'",
            "powershell -File test.ps1",
            "bash scripts/test.sh",
            "echo 'cargo test'",
            "git commit -m 'npm test'",
        ] {
            assert!(!is_test_command(command), "{command}");
        }
    }
}
