//! Contract suite of [`AgentRuntime`] version 1 (TODO 5.5), reusable by every
//! adapter: implement [`RuntimeContractHarness`] over the adapter, with its
//! `ProcessPort` replaced by a double that counts live processes, and call
//! [`run`] from the adapter's tests. The suite checks what the Core relies on,
//! not how the adapter talks to its CLI. The checks of the interactive terminal
//! (ADR 0006) run only for an adapter that declares that capability.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crate::agent::InteractionMode;
use crate::ids::{CorrelationId, SessionId};
use crate::process::{EnvVar, ProcessExit, ProcessState};
use crate::runtime::{
    AgentRuntime, RUNTIME_CONTRACT_VERSION, RuntimeEvent, RuntimeEventSink, RuntimeSession,
    RuntimeStartRequest,
};
use crate::secret::Secret;
use crate::terminal::TerminalSize;
use crate::testing::SequentialIds;

const READY_TIMEOUT: Duration = Duration::from_secs(5);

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

    /// The process of the most recently started session ends by itself with a
    /// failing exit code; returns once the adapter has reported it.
    fn crash_latest_session(&self);

    /// The `(name, value)` environment the process of the most recently
    /// started session was launched with, as asked of the Process Manager;
    /// `None` when the harness cannot observe it, which skips that check.
    fn launched_environment(&self) -> Option<Vec<(String, String)>> {
        None
    }

    /// The size of the console of the most recently started terminal session,
    /// as its process sees it. Only a harness of an adapter that declares
    /// `interactive_terminal` implements it, and it must also have the console
    /// echo what is written to it.
    fn console_size(&self) -> TerminalSize {
        unimplemented!("the harness of a terminal-capable adapter reports its console size")
    }
}

/// Runs every check against a fresh harness each.
pub fn run<H: RuntimeContractHarness>(new_harness: impl Fn() -> H) {
    declares_the_contract_version(&new_harness());
    serves_a_session_from_start_to_stop(&new_harness());
    stop_is_idempotent(&new_harness());
    send_after_stop_is_a_structured_error(&new_harness());
    forwards_the_start_environment(&new_harness());
    a_failing_start_leaves_no_process(&new_harness());
    an_unrequested_exit_is_reported_once_and_last(&new_harness());
    if new_harness().runtime().capabilities().interactive_terminal {
        serves_a_terminal_session_from_start_to_stop(&new_harness());
        a_terminal_session_that_crashes_reports_its_exit_once_and_last(&new_harness());
    }
}

pub fn declares_the_contract_version(harness: &dyn RuntimeContractHarness) {
    assert_eq!(
        harness.runtime().contract_version(),
        RUNTIME_CONTRACT_VERSION,
        "the adapter implements another contract version than the Core"
    );
}

/// `start → wait_ready → send → stop`, with no process left and the exit
/// reported once, last.
pub fn serves_a_session_from_start_to_stop(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);
    assert_eq!(harness.live_processes(), 1, "a ready session has a process");

    session
        .send("hello", &cid())
        .expect("a ready session accepts input");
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
/// the new size reach the process, `send` is refused, and stop leaves no
/// process and the exit reported once, last.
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
        !events
            .iter()
            .any(|event| matches!(event, RuntimeEvent::Output { .. })),
        "a terminal session never produces lines: {events:?}"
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
    assert_eq!(exited_last_once(&events).state, ProcessState::Crashed);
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

/// The variables of the start request reach the process, unchanged: the Core
/// uses them to hand a Session its credential (ADR 0008).
pub fn forwards_the_start_environment(harness: &dyn RuntimeContractHarness) {
    const NAME: &str = "CORTEX_CONTRACT_PROBE";
    const VALUE: &str = "probe value=1";
    let mut start = request(harness);
    start.environment = vec![EnvVar {
        name: NAME.to_owned(),
        value: Secret::new(VALUE),
    }];
    let session = harness
        .runtime()
        .start(start, Arc::new(RecordingSink::default()), &cid())
        .expect("a valid request opens a session");
    session
        .wait_ready(READY_TIMEOUT, &cid())
        .expect("the session becomes ready");

    if let Some(environment) = harness.launched_environment() {
        assert_eq!(
            environment,
            [(NAME.to_owned(), VALUE.to_owned())],
            "the adapter forwards the request's environment, and adds none of its own"
        );
    }
    session.stop(&cid()).expect("stop ends the session");
}

/// A second `stop` returns the same exit and reports nothing more.
pub fn stop_is_idempotent(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    let first = session.stop(&cid()).expect("stop ends the session");
    let reported = sink.events().len();
    let second = session.stop(&cid()).expect("stop is idempotent");

    assert_eq!(first, second, "stop returns how the process ended, always");
    assert_eq!(sink.events().len(), reported, "nothing follows the exit");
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

/// An exit nobody asked for is `CRASHED`, reported exactly once and last, and
/// nothing follows it.
pub fn an_unrequested_exit_is_reported_once_and_last(harness: &dyn RuntimeContractHarness) {
    let (session, sink) = ready_session(harness);

    harness.crash_latest_session();

    let events = sink.events();
    let exit = exited_last_once(&events);
    assert_eq!(exit.state, ProcessState::Crashed);
    assert_eq!(harness.live_processes(), 0);
    assert_eq!(
        session
            .stop(&cid())
            .expect("stop after the exit is harmless"),
        exit
    );
    assert_eq!(
        sink.events().len(),
        events.len(),
        "nothing follows the exit"
    );
}

/// The one `Exited` of `events`, which must be the last of them.
fn exited_last_once(events: &[RuntimeEvent]) -> ProcessExit {
    let exits: Vec<ProcessExit> = events
        .iter()
        .filter_map(|event| match event {
            RuntimeEvent::Exited(exit) => Some(*exit),
            RuntimeEvent::Output { .. } | RuntimeEvent::Terminal(_) => None,
        })
        .collect();
    assert_eq!(exits.len(), 1, "exactly one Exited event: {events:?}");
    assert!(
        matches!(events.last(), Some(RuntimeEvent::Exited(_))),
        "Exited is the last event: {events:?}"
    );
    exits[0]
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

#[derive(Default)]
struct RecordingSink(Mutex<Vec<RuntimeEvent>>);

impl RecordingSink {
    fn events(&self) -> Vec<RuntimeEvent> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl RuntimeEventSink for RecordingSink {
    fn on_event(&self, event: RuntimeEvent) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(event);
    }
}

#[cfg(test)]
mod tests {
    use crate::agent::AgentConfig;
    use crate::error::CortexError;
    use crate::ids::{AgentId, RuntimeId};
    use crate::runtime::RuntimeCapabilities;
    use crate::testing::{FakeRuntime, FakeStart};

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

        fn capabilities(&self) -> RuntimeCapabilities {
            self.runtime.capabilities()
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
    }

    #[test]
    fn the_fake_runtime_satisfies_the_contract() {
        run(|| FakeHarness::new(RUNTIME_CONTRACT_VERSION));
    }

    #[test]
    fn the_terminal_capable_fake_satisfies_the_terminal_checks_too() {
        run(FakeHarness::terminal_capable);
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

    /// The suite is not vacuous: an adapter of another version fails it.
    #[test]
    #[should_panic(expected = "another contract version")]
    fn an_adapter_of_another_version_fails_the_suite() {
        run(|| FakeHarness::new(RUNTIME_CONTRACT_VERSION + 1));
    }
}
