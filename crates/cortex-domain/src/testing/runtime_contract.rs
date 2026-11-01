//! Contract suite of [`AgentRuntime`] (TODO 5.5, 7.1), reusable by every
//! adapter: implement [`RuntimeContractHarness`] over the adapter, with its
//! `ProcessPort` replaced by a double that counts live processes, and call
//! [`run`] from the adapter's tests. The suite checks what the Core relies on,
//! not how the adapter talks to its CLI. Each group of checks runs only for the
//! adapters it concerns: the turn checks for `turn_completion`, the interrupt
//! checks for `interrupt` (and its refusal for the others), the folder check
//! for `workspace_isolation` (and its refusal for the others), the per-turn checks
//! for `ProcessStrategy::PerTurn`, the unrequested-exit checks for persistent
//! runtimes and the terminal checks (ADR 0006) for `interactive_terminal`.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use crate::agent::{AgentRole, InteractionMode};
use crate::ids::{CorrelationId, SessionId};
use crate::process::{EnvVar, ProcessExit, ProcessOwner, ProcessState};
use crate::runtime::{
    AgentRuntime, ProcessStrategy, RUNTIME_CONTRACT_VERSION, RuntimeEvent, RuntimeEventSink,
    RuntimeSession, RuntimeStartRequest, TurnFailureKind, TurnOutcome,
};
use crate::secret::Secret;
use crate::terminal::TerminalSize;
use crate::testing::SequentialIds;

const READY_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a check waits for a turn to end or for `health` to answer.
const EVENT_TIMEOUT: Duration = Duration::from_secs(10);

/// How the turns of the sessions a harness starts end, from the call on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnScript {
    /// Each turn completes by itself with a result.
    Complete,
    /// The runtime reports an error for each turn.
    Fail,
    /// Each turn keeps running until it is interrupted, crashes or the session
    /// stops.
    Hold,
}

/// What the suite needs from the adapter under test. Each check builds its
/// own harness, so an implementation may keep per-run state.
pub trait RuntimeContractHarness {
    fn runtime(&self) -> &dyn AgentRuntime;

    /// A start request in `interaction` mode the adapter accepts, with a
    /// console of [`TerminalSize::default`] for a terminal session.
    fn start_request(
        &self,
        session_id: SessionId,
        interaction: InteractionMode,
    ) -> RuntimeStartRequest;

    /// Runtime processes launched and not ended yet.
    fn live_processes(&self) -> usize;

    /// From now on a start fails: either `start` returns an error, or the
    /// session it returns never becomes ready.
    fn fail_next_start(&self);

    /// The process running the most recently started session ends by itself
    /// with a failing exit code: a persistent session's process, or the
    /// running turn's process of a per-turn session. Returns once the adapter
    /// has reported it.
    fn crash_latest_session(&self);

    /// The `(name, value)` environment the most recently launched process was
    /// launched with, as asked of the Process Manager; `None` when the harness
    /// cannot observe it, which skips that check.
    fn launched_environment(&self) -> Option<Vec<(String, String)>> {
        None
    }

    /// The owner of every process launched so far, as asked of the Process
    /// Manager; `None` skips the checks that need it.
    fn launched_owners(&self) -> Option<Vec<ProcessOwner>> {
        None
    }

    /// The size of the console of the most recently started terminal session,
    /// as its process sees it. Only a harness of an adapter that declares
    /// `interactive_terminal` implements it, and it must also have the console
    /// echo what is written to it.
    fn console_size(&self) -> TerminalSize {
        unimplemented!("the harness of a terminal-capable adapter reports its console size")
    }

    /// From now on the runtime ends turns as `script` says. Only a harness of
    /// an adapter that declares `turn_completion` implements it; turns
    /// complete by themselves until it is called.
    fn set_turns(&self, _script: TurnScript) {
        unimplemented!("the harness of an adapter with turn completion scripts its turns")
    }

    /// The same adapter, sharing this harness's processes, configured with an
    /// executable that does not exist; `None` skips that check.
    fn without_executable(&self) -> Option<Box<dyn AgentRuntime>> {
        None
    }

    /// The folder the most recently launched process was launched in, as
    /// asked of the Process Manager; `None` skips the checks that need it.
    fn launched_working_dir(&self) -> Option<PathBuf> {
        None
    }
}

/// Runs every check that concerns the adapter, against a fresh harness each.
pub fn run<H: RuntimeContractHarness>(new_harness: impl Fn() -> H) {
    declares_the_contract_version(&new_harness());
    declares_its_identity(&new_harness());
    health_answers_in_bounded_time(&new_harness());
    a_missing_executable_is_unavailable_with_a_remediation(&new_harness());
    serves_a_session_from_start_to_stop(&new_harness());
    stop_is_idempotent(&new_harness());
    send_after_stop_is_a_structured_error(&new_harness());
    forwards_the_start_environment(&new_harness());
    a_failing_start_leaves_no_process(&new_harness());
    let capabilities = new_harness().runtime().capabilities();
    match capabilities.process_strategy {
        ProcessStrategy::Persistent => {
            an_unrequested_exit_is_reported_once_and_last(&new_harness());
        }
        ProcessStrategy::PerTurn => {
            per_turn_leaves_no_process_between_turns(&new_harness());
            per_turn_a_crashing_turn_fails_only_the_turn(&new_harness());
            per_turn_stop_during_a_turn_ends_its_process(&new_harness());
        }
    }
    if capabilities.turn_completion {
        a_turn_ends_completed(&new_harness());
        a_failed_turn_keeps_the_session(&new_harness());
        an_input_during_a_turn_follows_interactive_input(&new_harness());
    }
    if capabilities.interrupt {
        interrupt_ends_the_turn_and_keeps_the_session(&new_harness());
    } else {
        interrupt_is_refused_without_the_capability(&new_harness());
    }
    if capabilities.workspace_isolation {
        a_turn_runs_in_the_folder_it_is_sent_in(&new_harness());
    } else {
        send_in_is_refused_without_the_capability(&new_harness());
    }
    if capabilities.interactive_terminal {
        serves_a_terminal_session_from_start_to_stop(&new_harness());
        a_terminal_session_that_crashes_reports_its_exit_once_and_last(&new_harness());
    }
    if capabilities.orchestrator_role {
        if capabilities.interactive_terminal {
            an_orchestrator_is_never_hosted_in_a_terminal(&new_harness());
        }
    } else {
        an_orchestrator_is_refused_without_the_capability(&new_harness());
    }
}

pub fn declares_the_contract_version(harness: &dyn RuntimeContractHarness) {
    assert_eq!(
        harness.runtime().contract_version(),
        RUNTIME_CONTRACT_VERSION,
        "the adapter implements another contract version than the Core"
    );
}

pub fn declares_its_identity(harness: &dyn RuntimeContractHarness) {
    let identity = harness.runtime().identity();

    assert_eq!(&identity.runtime_id, harness.runtime().runtime_id());
    assert!(!identity.display_name.trim().is_empty(), "a display name");
    assert!(
        !identity.adapter_version.trim().is_empty(),
        "an adapter version"
    );
}

/// `health` answers well within the Core's bound, and an unavailable runtime
/// says what to do about it.
pub fn health_answers_in_bounded_time(harness: &dyn RuntimeContractHarness) {
    let health = bounded(|| harness.runtime().health(&cid()), "health");

    if let Err(error) = health {
        assert!(
            error.remediation().is_some(),
            "an unavailable runtime has a remediation: {error:?}"
        );
    }
}

/// With its executable missing the runtime is unavailable, with a
/// remediation, and a start fails without a process.
pub fn a_missing_executable_is_unavailable_with_a_remediation(
    harness: &dyn RuntimeContractHarness,
) {
    let Some(runtime) = harness.without_executable() else {
        return;
    };

    let error = bounded(|| runtime.health(&cid()), "health")
        .expect_err("a runtime without its executable is unavailable");
    assert!(
        error.remediation().is_some(),
        "the remediation says how to fix it"
    );
    let start = runtime.start(request(harness), Arc::new(RecordingSink::default()), &cid());
    match start {
        Err(start_error) => assert_eq!(start_error.code(), error.code()),
        Ok(session) => {
            assert!(session.wait_ready(READY_TIMEOUT, &cid()).is_err());
            session.stop(&cid()).expect("stop after a failed start");
        }
    }
    assert_eq!(harness.live_processes(), 0, "a failed start leaves nothing");
}

/// `start → wait_ready → send → stop`, with no process left and the end
/// reported once, last.
pub fn serves_a_session_from_start_to_stop(harness: &dyn RuntimeContractHarness) {
    let capabilities = harness.runtime().capabilities();
    let (session, sink) = ready_session(harness);
    match capabilities.process_strategy {
        ProcessStrategy::Persistent => {
            assert_eq!(harness.live_processes(), 1, "a ready session has a process");
            assert!(session.process_id().is_some());
        }
        ProcessStrategy::PerTurn => {
            assert_eq!(harness.live_processes(), 0, "no process between turns");
            assert!(session.process_id().is_none());
        }
    }

    session
        .send("hello", &cid())
        .expect("a ready session accepts input");
    if capabilities.turn_completion {
        sink.wait_for_turn();
    }
    assert!(
        session.terminal().is_none(),
        "a structured session has no terminal"
    );
    let exit = session.stop(&cid()).expect("stop ends the session");

    assert_eq!(harness.live_processes(), 0, "stop leaves no process");
    let events = sink.events();
    assert_eq!(exited_last_once(&events), exit);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, RuntimeEvent::Terminal(_))),
        "a structured session never produces terminal bytes: {events:?}"
    );
}

/// `start → wait_ready → write → resize → stop` of a terminal session: bytes
/// come out as `Terminal` events and never as `Output`, what is written and
/// the new size reach the process, `send` (and `interrupt`) are refused, and
/// stop leaves no process and the end reported once, last.
pub fn serves_a_terminal_session_from_start_to_stop(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_terminal_session(harness);
    assert_eq!(harness.live_processes(), 1, "a ready session has a process");
    assert_eq!(harness.console_size(), TerminalSize::default());
    let terminal = session
        .terminal()
        .expect("a terminal session has its terminal");

    terminal
        .write(b"ping\r", &cid())
        .expect("a ready terminal takes input");
    let resized = TerminalSize::parse(100, 30, &cid()).expect("100x30 is a valid size");
    terminal
        .resize(resized, &cid())
        .expect("a ready terminal can be resized");
    let refused = session
        .send("structured input", &cid())
        .expect_err("a terminal session takes no structured input");
    if harness.runtime().capabilities().interrupt {
        let refused = session
            .interrupt(&cid())
            .expect_err("a terminal session is interrupted from its terminal");
        assert_eq!(refused.code(), "runtime.unsupported_in_terminal_mode");
    }
    let exit = session.stop(&cid()).expect("stop ends the session");

    assert_eq!(refused.code(), "runtime.unsupported_in_terminal_mode");
    assert_eq!(
        harness.console_size(),
        resized,
        "the resize reached the process"
    );
    assert_eq!(harness.live_processes(), 0, "stop leaves no process");
    let events = sink.events();
    assert_eq!(exited_last_once(&events), exit);
    let printed: Vec<u8> = events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Terminal(bytes) => Some(bytes.as_slice()),
            _ => None,
        })
        .flatten()
        .copied()
        .collect();
    assert!(!printed.is_empty(), "the terminal printed something");
    assert!(
        printed.windows(4).any(|window| window == b"ping"),
        "what was written reached the process: {}",
        String::from_utf8_lossy(&printed)
    );
    assert!(
        !events.iter().any(|event| matches!(
            event,
            RuntimeEvent::Output { .. } | RuntimeEvent::TurnEnded(_)
        )),
        "a terminal session never produces lines or turn ends: {events:?}"
    );
    assert!(
        terminal.write(b"late", &cid()).is_err() && terminal.resize(resized, &cid()).is_err(),
        "a terminal that ended takes nothing"
    );
}

/// A terminal session whose process ends by itself reports one `Exited`, last.
pub fn a_terminal_session_that_crashes_reports_its_exit_once_and_last(
    harness: &dyn RuntimeContractHarness,
) {
    let (session, sink) = ready_terminal_session(harness);

    harness.crash_latest_session();

    let events = sink.events();
    let exit = exited_last_once(&events).expect("the process that crashed is reported");
    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(harness.live_processes(), 0);
    session
        .stop(&cid())
        .expect("stop after the exit is harmless");
    assert_eq!(
        sink.events().len(),
        events.len(),
        "nothing follows the exit"
    );
}

/// The variables of the start request reach the session's processes,
/// unchanged: the Core uses them to hand a Session its credential (ADR 0008).
/// The adapter may add variables of its own, never under the request's names.
pub fn forwards_the_start_environment(harness: &dyn RuntimeContractHarness) {
    const NAME: &str = "CORTEX_CONTRACT_PROBE";
    const VALUE: &str = "probe value=1";
    let mut start = request(harness);
    start.environment = vec![EnvVar {
        name: NAME.to_owned(),
        value: Secret::new(VALUE),
    }];
    let sink = Arc::new(RecordingSink::default());
    let session = harness
        .runtime()
        .start(start, sink.clone(), &cid())
        .expect("a valid request opens a session");
    session
        .wait_ready(READY_TIMEOUT, &cid())
        .expect("the session becomes ready");
    if harness.runtime().capabilities().process_strategy == ProcessStrategy::PerTurn {
        // A turn's process is what gets the environment.
        session
            .send("hello", &cid())
            .expect("a ready session accepts input");
        sink.wait_for_turn();
    }

    if let Some(environment) = harness.launched_environment() {
        let probes: Vec<_> = environment
            .iter()
            .filter(|(name, _)| name == NAME)
            .collect();
        assert_eq!(
            probes,
            [&(NAME.to_owned(), VALUE.to_owned())],
            "the adapter forwards the request's environment unchanged: {environment:?}"
        );
    }
    session.stop(&cid()).expect("stop ends the session");
}

/// A second `stop` returns the same end and reports nothing more.
pub fn stop_is_idempotent(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    let first = session.stop(&cid()).expect("stop ends the session");
    let reported = sink.events().len();
    let second = session.stop(&cid()).expect("stop is idempotent");

    assert_eq!(first, second, "stop returns how the session ended, always");
    assert_eq!(sink.events().len(), reported, "nothing follows the end");
}

pub fn send_after_stop_is_a_structured_error(harness: &dyn RuntimeContractHarness) {
    let (session, _sink) = ready_session(harness);
    session.stop(&cid()).expect("stop ends the session");

    let error = session
        .send("too late", &cid())
        .expect_err("a session that ended accepts no input");

    assert!(!error.code().is_empty());
    assert!(!error.message().is_empty());
}

/// A start that fails never leaves a process: the Core only stops the session
/// it was given, if any.
pub fn a_failing_start_leaves_no_process(harness: &dyn RuntimeContractHarness) {
    harness.fail_next_start();
    let sink = Arc::new(RecordingSink::default());

    match harness
        .runtime()
        .start(request(harness), sink.clone(), &cid())
    {
        Err(_) => {}
        Ok(session) => {
            assert!(
                session.wait_ready(READY_TIMEOUT, &cid()).is_err(),
                "a start that was made to fail never becomes ready"
            );
            session
                .stop(&cid())
                .expect("the Core stops the session of a failed start");
        }
    }

    assert_eq!(harness.live_processes(), 0, "a failed start leaves nothing");
}

/// A runtime that does not declare `orchestrator_role` never hosts an
/// Orchestrator (ADR 0035): it refuses with `runtime.capability_missing` and
/// launches nothing, instead of running it as a Worker with every tool.
pub fn an_orchestrator_is_refused_without_the_capability(harness: &dyn RuntimeContractHarness) {
    let sink = Arc::new(RecordingSink::default());
    let orchestrator = RuntimeStartRequest {
        role: AgentRole::Orchestrator,
        ..request(harness)
    };

    let refused = match harness.runtime().start(orchestrator, sink, &cid()) {
        Err(error) => error,
        Ok(session) => {
            let _ = session.stop(&cid());
            panic!("a runtime without `orchestrator_role` started an Orchestrator");
        }
    };

    assert_eq!(refused.code(), "runtime.capability_missing");
    assert!(
        refused.message().contains("orchestrator_role"),
        "{}",
        refused.message()
    );
    assert_eq!(harness.live_processes(), 0, "nothing was launched");
}

/// A terminal session is the CLI's own interface, which the Core cannot
/// restrict: even a runtime that hosts Orchestrators does not host one there.
pub fn an_orchestrator_is_never_hosted_in_a_terminal(harness: &dyn RuntimeContractHarness) {
    let sink = Arc::new(RecordingSink::default());
    let orchestrator = RuntimeStartRequest {
        role: AgentRole::Orchestrator,
        ..harness.start_request(
            SessionId::from_string("contract-session"),
            InteractionMode::Terminal,
        )
    };

    let outcome = harness.runtime().start(orchestrator, sink, &cid());

    assert!(outcome.is_err(), "an Orchestrator never runs in a terminal");
    assert_eq!(harness.live_processes(), 0, "nothing was launched");
}

/// The process of a persistent session ending unasked is `CRASHED`, reported
/// exactly once and last, and nothing follows it.
pub fn an_unrequested_exit_is_reported_once_and_last(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    harness.crash_latest_session();

    let events = sink.events();
    let exit = exited_last_once(&events).expect("the process that crashed is reported");
    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(harness.live_processes(), 0);
    assert_eq!(
        session
            .stop(&cid())
            .expect("stop after the exit is harmless"),
        Some(exit)
    );
    assert_eq!(
        sink.events().len(),
        events.len(),
        "nothing follows the exit"
    );
}

/// A turn ends with `TurnEnded(Completed)`, after its output, and the session
/// goes on.
pub fn a_turn_ends_completed(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    harness.set_turns(TurnScript::Complete);

    session.send("hello", &cid()).expect("input is accepted");

    assert!(
        matches!(sink.wait_for_turn(), TurnOutcome::Completed { .. }),
        "the turn completed"
    );
    assert_no_exit(&sink);
    session.stop(&cid()).expect("stop ends the session");
}

/// A turn the runtime reports as failed ends with `TurnEnded(Failed)` and a
/// message; the session takes the next input.
pub fn a_failed_turn_keeps_the_session(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    harness.set_turns(TurnScript::Fail);

    session.send("hello", &cid()).expect("input is accepted");
    match sink.wait_for_turn() {
        TurnOutcome::Failed { cause } => {
            assert_ne!(cause.kind, TurnFailureKind::Interrupted);
            assert!(!cause.message.trim().is_empty(), "the failure says why");
        }
        completed => panic!("the turn was made to fail: {completed:?}"),
    }
    harness.set_turns(TurnScript::Complete);
    session
        .send("again", &cid())
        .expect("the session takes the next input");

    assert!(matches!(
        sink.wait_for_turn(),
        TurnOutcome::Completed { .. }
    ));
    assert_no_exit(&sink);
    session.stop(&cid()).expect("stop ends the session");
}

/// An input while a turn runs is refused with `runtime.turn_in_progress`
/// unless the runtime declares `interactive_input`.
pub fn an_input_during_a_turn_follows_interactive_input(harness: &dyn RuntimeContractHarness) {
    let (session, _sink) = ready_session(harness);
    harness.set_turns(TurnScript::Hold);
    session.send("first", &cid()).expect("input is accepted");

    let second = session.send("second", &cid());

    if harness.runtime().capabilities().interactive_input {
        second.expect("an interactive runtime takes input during a turn");
    } else {
        assert_eq!(
            second
                .expect_err("one turn at a time without interactive input")
                .code(),
            "runtime.turn_in_progress"
        );
    }
    session.stop(&cid()).expect("stop ends the session");
    assert_eq!(harness.live_processes(), 0, "stop leaves no process");
}

/// `interrupt` ends the running turn as interrupted, keeps the session, and
/// does nothing when no turn runs.
pub fn interrupt_ends_the_turn_and_keeps_the_session(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    session
        .interrupt(&cid())
        .expect("interrupting an idle session does nothing");
    harness.set_turns(TurnScript::Hold);
    session
        .send("long work", &cid())
        .expect("input is accepted");

    session.interrupt(&cid()).expect("the turn is interrupted");

    match sink.wait_for_turn() {
        TurnOutcome::Failed { cause } => assert_eq!(cause.kind, TurnFailureKind::Interrupted),
        completed => panic!("an interrupted turn fails as interrupted: {completed:?}"),
    }
    harness.set_turns(TurnScript::Complete);
    session
        .send("next", &cid())
        .expect("the session survives the interrupt");
    assert!(matches!(
        sink.wait_for_turn(),
        TurnOutcome::Completed { .. }
    ));
    assert_no_exit(&sink);
    session.stop(&cid()).expect("stop ends the session");
    assert_eq!(harness.live_processes(), 0);
}

/// A runtime that does not declare `interrupt` refuses it explicitly.
pub fn interrupt_is_refused_without_the_capability(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    let refused = session
        .interrupt(&cid())
        .expect_err("interrupt is never simulated");

    assert_eq!(refused.code(), "runtime.capability_missing");
    assert_no_exit(&sink);
    session.stop(&cid()).expect("stop ends the session");
}

/// A runtime that declares `workspace_isolation` runs a turn sent with
/// `send_in` in that folder (ADR 0027), and the next plain turn in the
/// session's own again.
pub fn a_turn_runs_in_the_folder_it_is_sent_in(harness: &dyn RuntimeContractHarness) {
    assert!(
        harness.runtime().capabilities().turn_completion,
        "a runtime that runs a turn elsewhere reports the turn's end"
    );
    let session_folder = request(harness).working_dir;
    let (session, sink) = ready_session(harness);
    let folder = session_folder.join("worktrees").join("task-1");

    session
        .send_in("isolated work", &folder, &cid())
        .expect("the turn is sent in the folder");
    assert!(matches!(
        sink.wait_for_turn(),
        TurnOutcome::Completed { .. }
    ));
    if let Some(launched) = harness.launched_working_dir() {
        assert_eq!(launched, folder, "the turn's process starts in the folder");
    }
    session
        .send("plain work", &cid())
        .expect("input is accepted");
    assert!(matches!(
        sink.wait_for_turn(),
        TurnOutcome::Completed { .. }
    ));
    if let Some(launched) = harness.launched_working_dir() {
        assert_eq!(
            launched, session_folder,
            "a plain turn stays in the session's folder"
        );
    }
    session.stop(&cid()).expect("stop ends the session");
}

/// A runtime that does not declare `workspace_isolation` never runs a turn
/// in another folder: `send_in` is refused and nothing starts.
pub fn send_in_is_refused_without_the_capability(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    let refused = session
        .send_in("work", Path::new("elsewhere"), &cid())
        .expect_err("another folder is never simulated");

    assert_eq!(refused.code(), "runtime.capability_missing");
    assert_no_exit(&sink);
    session.stop(&cid()).expect("stop ends the session");
}

/// A per-turn session runs each turn in its own process, owned by the
/// session, and none is left between turns; stopping it then ends nothing.
pub fn per_turn_leaves_no_process_between_turns(harness: &dyn RuntimeContractHarness) {
    let start = request(harness);
    let owner = ProcessOwner {
        session_id: start.session_id.clone(),
        agent_id: start.agent_id.clone(),
    };
    let sink = Arc::new(RecordingSink::default());
    let session = harness
        .runtime()
        .start(start, sink.clone(), &cid())
        .expect("a valid request opens a session");
    session
        .wait_ready(READY_TIMEOUT, &cid())
        .expect("the session becomes ready");
    let launched_before = harness.launched_owners().map_or(0, |owners| owners.len());

    for input in ["first turn", "second turn"] {
        session.send(input, &cid()).expect("input is accepted");
        assert!(matches!(
            sink.wait_for_turn(),
            TurnOutcome::Completed { .. }
        ));
        assert_eq!(harness.live_processes(), 0, "no process between turns");
        assert!(session.process_id().is_none(), "no process between turns");
    }

    if let Some(owners) = harness.launched_owners() {
        assert!(
            owners.len() >= launched_before + 2,
            "each turn ran in a process of its own: {owners:?}"
        );
        assert!(
            owners.iter().all(|launched| *launched == owner),
            "every process is owned by the session: {owners:?}"
        );
    }
    assert_eq!(
        session.stop(&cid()).expect("stop ends the session"),
        None,
        "between turns there is no process to end"
    );
    assert_eq!(exited_last_once(&sink.events()), None);
}

/// The process of a per-turn session's turn ending unasked fails that turn,
/// not the session.
pub fn per_turn_a_crashing_turn_fails_only_the_turn(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    harness.set_turns(TurnScript::Hold);
    session.send("work", &cid()).expect("input is accepted");

    harness.crash_latest_session();

    match sink.wait_for_turn() {
        TurnOutcome::Failed { cause } => assert_ne!(cause.kind, TurnFailureKind::Interrupted),
        completed => panic!("a turn whose process crashed failed: {completed:?}"),
    }
    assert_no_exit(&sink);
    assert_eq!(harness.live_processes(), 0);
    harness.set_turns(TurnScript::Complete);
    session.send("again", &cid()).expect("the session goes on");
    assert!(matches!(
        sink.wait_for_turn(),
        TurnOutcome::Completed { .. }
    ));
    session.stop(&cid()).expect("stop ends the session");
}

/// Stopping a per-turn session during a turn ends that turn's process, and
/// the end is reported once, last, with how that process ended.
pub fn per_turn_stop_during_a_turn_ends_its_process(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    harness.set_turns(TurnScript::Hold);
    session.send("work", &cid()).expect("input is accepted");

    let exit = session.stop(&cid()).expect("stop ends the session");

    assert!(exit.is_some(), "the running turn's process was ended");
    assert_eq!(harness.live_processes(), 0, "stop leaves no process");
    assert_eq!(exited_last_once(&sink.events()), exit);
}

/// The one `Exited` of `events`, which must be the last of them.
fn exited_last_once(events: &[RuntimeEvent]) -> Option<ProcessExit> {
    let exits: Vec<Option<ProcessExit>> = events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Exited(exit) => Some(*exit),
            _ => None,
        })
        .collect();
    assert_eq!(exits.len(), 1, "exactly one Exited event: {events:?}");
    assert!(
        matches!(events.last(), Some(RuntimeEvent::Exited(_))),
        "Exited is the last event: {events:?}"
    );
    exits[0]
}

fn assert_no_exit(sink: &RecordingSink) {
    let events = sink.events();
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, RuntimeEvent::Exited(_))),
        "the session goes on: {events:?}"
    );
}

/// Runs `call` and fails the check if it took longer than `EVENT_TIMEOUT`.
fn bounded<T>(call: impl FnOnce() -> T, what: &str) -> T {
    let started = Instant::now();
    let answer = call();
    assert!(
        started.elapsed() < EVENT_TIMEOUT,
        "{what} did not answer within {EVENT_TIMEOUT:?}"
    );
    answer
}

fn ready_session(
    harness: &dyn RuntimeContractHarness,
) -> (Box<dyn RuntimeSession>, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let session = harness
        .runtime()
        .start(request(harness), sink.clone(), &cid())
        .expect("a valid request opens a session");
    session
        .wait_ready(READY_TIMEOUT, &cid())
        .expect("the runtime becomes ready");
    (session, sink)
}

fn ready_terminal_session(
    harness: &dyn RuntimeContractHarness,
) -> (Box<dyn RuntimeSession>, Arc<RecordingSink>) {
    let sink = Arc::new(RecordingSink::default());
    let session = harness
        .runtime()
        .start(
            harness.start_request(
                SessionId::from_string("contract-session"),
                InteractionMode::Terminal,
            ),
            sink.clone(),
            &cid(),
        )
        .expect("a valid terminal request opens a session");
    session
        .wait_ready(READY_TIMEOUT, &cid())
        .expect("the terminal becomes ready");
    (session, sink)
}

fn request(harness: &dyn RuntimeContractHarness) -> RuntimeStartRequest {
    harness.start_request(
        SessionId::from_string("contract-session"),
        InteractionMode::Structured,
    )
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("contract"))
}

/// Records a session's events; a check waits on it for the next turn end.
#[derive(Default)]
struct RecordingSink {
    events: Mutex<Vec<RuntimeEvent>>,
    changed: Condvar,
    /// Turn ends already handed to a check.
    turns_seen: Mutex<usize>,
}

impl RecordingSink {
    fn events(&self) -> Vec<RuntimeEvent> {
        lock(&self.events).clone()
    }

    /// The outcome of the next turn that ended, waiting up to `EVENT_TIMEOUT`.
    fn wait_for_turn(&self) -> TurnOutcome {
        let mut seen = lock(&self.turns_seen);
        let events = lock(&self.events);
        let turns = |events: &[RuntimeEvent]| -> Vec<TurnOutcome> {
            events
                .iter()
                .filter_map(|event| match event {
                    RuntimeEvent::TurnEnded(outcome) => Some(outcome.clone()),
                    _ => None,
                })
                .collect()
        };
        let (events, waited) = self
            .changed
            .wait_timeout_while(events, EVENT_TIMEOUT, |events| turns(events).len() <= *seen)
            .unwrap_or_else(PoisonError::into_inner);
        assert!(
            !waited.timed_out() || turns(&events).len() > *seen,
            "no turn ended within {EVENT_TIMEOUT:?}: {:?}",
            *events
        );
        let outcome = turns(&events)[*seen].clone();
        *seen += 1;
        outcome
    }
}

impl RuntimeEventSink for RecordingSink {
    fn on_event(&self, event: RuntimeEvent) {
        lock(&self.events).push(event);
        self.changed.notify_all();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use crate::agent::AgentConfig;
    use crate::error::CortexError;
    use crate::ids::{AgentId, RuntimeId};
    use crate::runtime::{HealthReport, ModelSupport, RuntimeCapabilities, RuntimeIdentity};
    use crate::testing::{FakeRuntime, FakeStart, FakeTurns};

    use super::*;

    /// The fake runtime, declaring the version it is given.
    struct FakeHarness {
        runtime: Arc<FakeRuntime>,
        version: u32,
    }

    impl FakeHarness {
        fn new(version: u32) -> Self {
            Self::around(FakeRuntime::new("fake"), version)
        }

        fn terminal_capable() -> Self {
            Self::around(
                FakeRuntime::terminal_capable("fake"),
                RUNTIME_CONTRACT_VERSION,
            )
        }

        fn with_turns() -> Self {
            Self::around(FakeRuntime::with_turns("fake"), RUNTIME_CONTRACT_VERSION)
        }

        fn per_turn() -> Self {
            Self::around(FakeRuntime::per_turn("fake"), RUNTIME_CONTRACT_VERSION)
        }

        fn around(runtime: FakeRuntime, version: u32) -> Self {
            Self {
                runtime: Arc::new(runtime),
                version,
            }
        }
    }

    impl AgentRuntime for FakeHarness {
        fn runtime_id(&self) -> &RuntimeId {
            self.runtime.runtime_id()
        }

        fn contract_version(&self) -> u32 {
            self.version
        }

        fn identity(&self) -> RuntimeIdentity {
            self.runtime.identity()
        }

        fn capabilities(&self) -> RuntimeCapabilities {
            self.runtime.capabilities()
        }

        fn models(&self) -> ModelSupport {
            self.runtime.models()
        }

        fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
            self.runtime.health(correlation_id)
        }

        fn start(
            &self,
            request: RuntimeStartRequest,
            events: Arc<dyn RuntimeEventSink>,
            correlation_id: &CorrelationId,
        ) -> Result<Box<dyn RuntimeSession>, CortexError> {
            self.runtime.start(request, events, correlation_id)
        }
    }

    impl RuntimeContractHarness for FakeHarness {
        fn runtime(&self) -> &dyn AgentRuntime {
            self
        }

        fn start_request(
            &self,
            session_id: SessionId,
            interaction: InteractionMode,
        ) -> RuntimeStartRequest {
            RuntimeStartRequest {
                session_id,
                agent_id: AgentId::from_string("contract-agent"),
                working_dir: std::env::temp_dir(),
                config: AgentConfig::default(),
                interaction,
                terminal_size: TerminalSize::default(),
                environment: Vec::new(),
                skills: Vec::new(),
                role: Default::default(),
            }
        }

        fn launched_environment(&self) -> Option<Vec<(String, String)>> {
            self.runtime.environments().last().cloned()
        }

        fn console_size(&self) -> TerminalSize {
            self.runtime
                .sessions()
                .last()
                .expect("a session was started")
                .terminal_size()
                .0
        }

        fn live_processes(&self) -> usize {
            self.runtime.running()
        }

        fn fail_next_start(&self) {
            self.runtime.set_start(FakeStart::ExitDuringStartup);
        }

        fn crash_latest_session(&self) {
            self.runtime
                .sessions()
                .last()
                .expect("a session was started")
                .exit_by_itself(1);
        }

        fn set_turns(&self, script: TurnScript) {
            let turns = match script {
                TurnScript::Complete => FakeTurns::Complete,
                TurnScript::Fail => FakeTurns::Fail("the fake turn failed".to_owned()),
                TurnScript::Hold => FakeTurns::Hold,
            };
            self.runtime.set_turns(turns.clone());
            // The sessions already started keep their script: change theirs too.
            for session in self.runtime.sessions() {
                session.set_turns(turns.clone());
            }
        }
    }

    #[test]
    fn the_fake_runtime_satisfies_the_contract() {
        run(|| FakeHarness::new(RUNTIME_CONTRACT_VERSION));
    }

    #[test]
    fn the_terminal_capable_fake_satisfies_the_terminal_checks_too() {
        run(FakeHarness::terminal_capable);
    }

    #[test]
    fn the_fake_with_turns_satisfies_the_turn_and_interrupt_checks() {
        run(FakeHarness::with_turns);
    }

    #[test]
    fn the_per_turn_fake_satisfies_the_per_turn_checks() {
        run(FakeHarness::per_turn);
    }

    /// The terminal checks are not vacuous: an adapter whose console never takes
    /// the size it is given fails them.
    #[test]
    #[should_panic(expected = "the resize reached the process")]
    fn an_adapter_that_ignores_a_resize_fails_the_suite() {
        struct Stubborn(FakeHarness);

        impl RuntimeContractHarness for Stubborn {
            fn runtime(&self) -> &dyn AgentRuntime {
                self.0.runtime()
            }

            fn start_request(
                &self,
                session_id: SessionId,
                interaction: InteractionMode,
            ) -> RuntimeStartRequest {
                self.0.start_request(session_id, interaction)
            }

            fn live_processes(&self) -> usize {
                self.0.live_processes()
            }

            fn fail_next_start(&self) {
                self.0.fail_next_start();
            }

            fn crash_latest_session(&self) {
                self.0.crash_latest_session();
            }

            fn console_size(&self) -> TerminalSize {
                TerminalSize::default()
            }
        }

        serves_a_terminal_session_from_start_to_stop(&Stubborn(FakeHarness::terminal_capable()));
    }

    /// The environment check is not vacuous: an adapter whose process does not
    /// get the request's variables fails it.
    #[test]
    #[should_panic(expected = "the adapter forwards the request's environment")]
    fn an_adapter_that_drops_the_environment_fails_the_suite() {
        struct Dropping(FakeHarness);

        impl RuntimeContractHarness for Dropping {
            fn runtime(&self) -> &dyn AgentRuntime {
                self.0.runtime()
            }

            fn start_request(
                &self,
                session_id: SessionId,
                interaction: InteractionMode,
            ) -> RuntimeStartRequest {
                self.0.start_request(session_id, interaction)
            }

            fn live_processes(&self) -> usize {
                self.0.live_processes()
            }

            fn fail_next_start(&self) {
                self.0.fail_next_start();
            }

            fn crash_latest_session(&self) {
                self.0.crash_latest_session();
            }

            fn launched_environment(&self) -> Option<Vec<(String, String)>> {
                Some(Vec::new())
            }
        }

        forwards_the_start_environment(&Dropping(FakeHarness::new(RUNTIME_CONTRACT_VERSION)));
    }

    /// The interrupt check is not vacuous: an adapter that declares `interrupt`
    /// but lets the turn run on fails it.
    #[test]
    #[should_panic(expected = "no turn ended")]
    fn an_adapter_whose_interrupt_does_nothing_fails_the_suite() {
        struct Deaf(FakeHarness);

        impl RuntimeContractHarness for Deaf {
            fn runtime(&self) -> &dyn AgentRuntime {
                self
            }

            fn start_request(
                &self,
                session_id: SessionId,
                interaction: InteractionMode,
            ) -> RuntimeStartRequest {
                self.0.start_request(session_id, interaction)
            }

            fn live_processes(&self) -> usize {
                self.0.live_processes()
            }

            fn fail_next_start(&self) {
                self.0.fail_next_start();
            }

            fn crash_latest_session(&self) {
                self.0.crash_latest_session();
            }

            fn set_turns(&self, script: TurnScript) {
                self.0.set_turns(script);
            }
        }

        impl AgentRuntime for Deaf {
            fn runtime_id(&self) -> &RuntimeId {
                self.0.runtime_id()
            }

            fn contract_version(&self) -> u32 {
                RUNTIME_CONTRACT_VERSION
            }

            fn identity(&self) -> RuntimeIdentity {
                self.0.identity()
            }

            fn capabilities(&self) -> RuntimeCapabilities {
                self.0.capabilities()
            }

            fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError> {
                self.0.health(correlation_id)
            }

            fn start(
                &self,
                request: RuntimeStartRequest,
                events: Arc<dyn RuntimeEventSink>,
                correlation_id: &CorrelationId,
            ) -> Result<Box<dyn RuntimeSession>, CortexError> {
                struct Ignoring(Box<dyn RuntimeSession>);
                impl RuntimeSession for Ignoring {
                    fn process_id(&self) -> Option<crate::ids::ProcessId> {
                        self.0.process_id()
                    }
                    fn wait_ready(
                        &self,
                        timeout: Duration,
                        correlation_id: &CorrelationId,
                    ) -> Result<(), CortexError> {
                        self.0.wait_ready(timeout, correlation_id)
                    }
                    fn send(
                        &self,
                        input: &str,
                        correlation_id: &CorrelationId,
                    ) -> Result<(), CortexError> {
                        self.0.send(input, correlation_id)
                    }
                    fn interrupt(
                        &self,
                        _correlation_id: &CorrelationId,
                    ) -> Result<(), CortexError> {
                        Ok(())
                    }
                    fn stop(
                        &self,
                        correlation_id: &CorrelationId,
                    ) -> Result<Option<ProcessExit>, CortexError> {
                        self.0.stop(correlation_id)
                    }
                }
                Ok(Box::new(Ignoring(self.0.start(
                    request,
                    events,
                    correlation_id,
                )?)))
            }
        }

        interrupt_ends_the_turn_and_keeps_the_session(&Deaf(FakeHarness::with_turns()));
    }

    /// The suite is not vacuous: an adapter of another version fails it.
    #[test]
    #[should_panic(expected = "another contract version")]
    fn an_adapter_of_another_version_fails_the_suite() {
        run(|| FakeHarness::new(RUNTIME_CONTRACT_VERSION + 1));
    }
}
