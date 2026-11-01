//! Use cases of the interactive terminal of an Agent card (TODO 5.1, ADR 0006):
//! the terminal of an Agent in `Terminal` mode is its CLI running in a
//! pseudoconsole, and these use cases are its only door. Each one names the
//! Agent and the Session it means, and the Core checks that the Session is the
//! Agent's current `ACTIVE` terminal session before touching anything: a
//! mismatch fails closed, with nothing written and nothing shown. The bytes are
//! raw and never interpreted here; they are not persisted.

use std::time::Duration;

use cortex_domain::agent::{Agent, InteractionMode};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::runtime::{AgentRuntime, RuntimeTerminal};
use cortex_domain::session::ActiveTerminal;
use cortex_domain::terminal::{TerminalInfo, TerminalSize, TerminalSlice};

use crate::{Access, CortexApi};

/// The most bytes of terminal input one write takes.
const MAX_INPUT_BYTES: usize = 16 * 1024;
/// The most bytes one read returns; a reader that is behind reads again at once.
const MAX_READ_BYTES: usize = 64 * 1024;
/// How long a read with nothing to show waits for bytes.
const READ_WAIT: Duration = Duration::from_millis(250);

impl CortexApi {
    /// The Agent's `ACTIVE` terminal session and its size: `None` for an Agent
    /// in structured mode, or one whose terminal session is not `ACTIVE`
    /// (starting, stopping or stopped).
    pub fn agent_terminal(&self, agent_id: &AgentId) -> Result<Option<TerminalInfo>, CortexError> {
        self.run_use_case("agent_terminal", Access::Read, |correlation_id| {
            self.agents.get(agent_id, correlation_id)?;
            Ok(self
                .sessions
                .active_terminal(agent_id)
                .map(|active| active.info))
        })
    }

    /// Up to 64 KiB of the session's terminal bytes from the cursor `after`
    /// (the `next` of the previous slice; the start for `None`), waiting up to
    /// 250 ms when there is nothing yet. Bytes of a session that ended can be
    /// read until the Agent's next terminal session, and `ended` says when
    /// nothing more will come. A session that is not the Agent's latest is
    /// `ended` with no bytes, so a late reader stops quietly; an Agent that is
    /// not in terminal mode is refused with `terminal.session_mismatch`.
    pub fn read_terminal(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        after: Option<u64>,
    ) -> Result<TerminalSlice, CortexError> {
        self.run_use_case("read_terminal", Access::Read, |correlation_id| {
            let agent = self.agents.get(agent_id, correlation_id)?;
            require_terminal_agent(&agent, correlation_id)?;
            Ok(self
                .sessions
                .read_terminal(agent_id, session_id, after, MAX_READ_BYTES, READ_WAIT))
        })
    }

    /// Types `input` (1 to 16384 bytes of UTF-8, control characters included)
    /// into the terminal of a `READY` or `BUSY` Agent. Fail closed: `session_id` must be
    /// the Agent's current `ACTIVE` terminal session (`terminal.session_mismatch`
    /// otherwise, also for an Agent in structured mode, and `agent.state_conflict`
    /// while the Agent is not `READY`), and then nothing is written.
    pub fn write_terminal(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        input: &str,
    ) -> Result<(), CortexError> {
        self.run_use_case("write_terminal", Access::Write, |correlation_id| {
            if input.is_empty() || input.len() > MAX_INPUT_BYTES {
                return Err(CortexError::new(
                    "validation.invalid_input",
                    ErrorCategory::User,
                    format!("The terminal input must have 1 to {MAX_INPUT_BYTES} bytes"),
                    correlation_id,
                )
                .with_remediation("Send smaller pieces of input."));
            }
            let active = self.owned_terminal(agent_id, session_id, correlation_id)?;
            // Typing is activity, counted before it reaches the process: an
            // idle release either sees it, or already claimed the session and
            // the input is refused (TODO 11.5).
            if !self.sessions.record_terminal_input(agent_id, session_id) {
                return Err(CortexError::new(
                    "agent.state_conflict",
                    ErrorCategory::User,
                    format!(
                        "Agent {agent_id} is being stopped after staying idle and takes no input"
                    ),
                    correlation_id,
                )
                .with_remediation("Start the agent again once it is STOPPED."));
            }
            terminal_of(&active, correlation_id)?.write(input.as_bytes(), correlation_id)?;
            // Enter or Esc answers the question the terminal asked (QA-001);
            // the arrow keys only move between its choices.
            if input.contains(['\r', '\n']) || input == "\u{1b}" {
                self.sessions
                    .record_terminal_prompt(agent_id, session_id, None, correlation_id);
            }
            Ok(())
        })
    }

    /// Gives the terminal of the Agent's `ACTIVE` session `cols` by `rows`
    /// cells (20-400 by 5-200, else `validation.invalid_terminal_size`) and
    /// remembers it for `agent_terminal`. The same ownership checks as
    /// `write_terminal`; the process is neither restarted nor replaced.
    pub fn resize_terminal(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        cols: u16,
        rows: u16,
    ) -> Result<(), CortexError> {
        self.run_use_case("resize_terminal", Access::Write, |correlation_id| {
            let size = TerminalSize::parse(cols, rows, correlation_id)?;
            let active = self.owned_terminal(agent_id, session_id, correlation_id)?;
            terminal_of(&active, correlation_id)?.resize(size, correlation_id)?;
            self.sessions.set_terminal_size(agent_id, session_id, size);
            Ok(())
        })
    }

    /// The Agent's `ACTIVE` terminal session, if it is `session_id` and the
    /// Agent is `READY` in terminal mode; the checks of every operation that
    /// reaches the process.
    fn owned_terminal(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        correlation_id: &CorrelationId,
    ) -> Result<ActiveTerminal, CortexError> {
        let agent = self.agents.get(agent_id, correlation_id)?;
        require_terminal_agent(&agent, correlation_id)?;
        let not_ready = || {
            CortexError::new(
                "agent.state_conflict",
                ErrorCategory::User,
                format!(
                    "Agent \"{}\" ({}) is {} and its terminal cannot be used",
                    agent.display_name(),
                    agent.agent_id(),
                    agent.state().as_str()
                ),
                correlation_id,
            )
            .with_remediation("Start the agent and wait until it is READY.")
        };
        // A terminal Agent running a Task is `BUSY` and its user still answers the CLI.
        if !matches!(agent.state(), AgentState::Ready | AgentState::Busy) {
            return Err(not_ready());
        }
        let active = self
            .sessions
            .active_terminal(agent_id)
            .ok_or_else(not_ready)?;
        if active.info.session_id != *session_id {
            return Err(session_mismatch(
                format!(
                    "Session {session_id} is not the active terminal session of agent {agent_id}"
                ),
                correlation_id,
            ));
        }
        Ok(active)
    }
}

/// Refuses a runtime that cannot run the terminal mode:
/// `runtime.capability_missing`.
pub(crate) fn ensure_terminal_capable(
    runtime: &dyn AgentRuntime,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if runtime.capabilities().interactive_terminal {
        return Ok(());
    }
    Err(CortexError::new(
        "runtime.capability_missing",
        ErrorCategory::User,
        format!(
            "Runtime \"{}\" does not support the interactive terminal",
            runtime.runtime_id()
        ),
        correlation_id,
    )
    .with_remediation("Use the structured interaction mode for this runtime."))
}

/// The terminal of a session that is `ACTIVE` in terminal mode; one without it
/// breaks the runtime contract.
fn terminal_of<'a>(
    active: &'a ActiveTerminal,
    correlation_id: &CorrelationId,
) -> Result<&'a dyn RuntimeTerminal, CortexError> {
    active.runtime.terminal().ok_or_else(|| {
        CortexError::new(
            "runtime.capability_missing",
            ErrorCategory::Internal,
            format!(
                "The runtime of terminal session {} offers no terminal",
                active.info.session_id
            ),
            correlation_id,
        )
    })
}

/// An Agent in structured mode has no terminal session to name.
fn require_terminal_agent(
    agent: &Agent,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    if agent.interaction() == InteractionMode::Terminal {
        return Ok(());
    }
    Err(session_mismatch(
        format!(
            "Agent \"{}\" ({}) is not in terminal mode and has no terminal",
            agent.display_name(),
            agent.agent_id()
        ),
        correlation_id,
    ))
}

fn session_mismatch(message: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "terminal.session_mismatch",
        ErrorCategory::User,
        message,
        correlation_id,
    )
    .with_remediation("Reattach to the agent's current terminal session.")
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::thread;
    use std::time::Instant;

    use cortex_domain::agent::{AgentConfig, AgentDraft};
    use cortex_domain::ids::{ProjectId, RuntimeId};
    use cortex_domain::name::DisplayName;
    use cortex_domain::runtime::RuntimeCapabilities;
    use cortex_domain::testing::{
        FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeStart, SequentialIds,
    };

    use super::*;
    use crate::fixture::{Fixture, RUNTIME, TERMINAL_RUNTIME};
    use crate::orchestration::TERMINAL_QUIET_PERIOD;
    use crate::{
        CreateAgentRequest, CreateObjectiveRequest, CreateTaskRequest, ObjectiveView, TaskId,
        TaskState, TaskView, UpdateAgentRequest,
    };

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("test"))
    }

    fn create(
        fixture: &Fixture,
        name: &str,
        runtime: &str,
        interaction: InteractionMode,
    ) -> Result<Agent, CortexError> {
        let project = fixture.project();
        fixture.api.create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: runtime.to_owned(),
            config: BTreeMap::new(),
            interaction,
            role: Default::default(),
        })
    }

    fn terminal_agent(fixture: &Fixture, name: &str) -> Agent {
        create(fixture, name, TERMINAL_RUNTIME, InteractionMode::Terminal).unwrap()
    }

    /// A Core with one terminal Agent, already `READY`, and its session.
    fn ready_terminal() -> (Fixture, Agent, SessionId) {
        let fixture = Fixture::new();
        let agent = terminal_agent(&fixture, "Coder");
        fixture.api.start_agent(agent.agent_id()).unwrap();
        let session = session_of(&fixture, &agent);
        (fixture, agent, session)
    }

    fn session_of(fixture: &Fixture, agent: &Agent) -> SessionId {
        fixture
            .api
            .agent_terminal(agent.agent_id())
            .unwrap()
            .expect("the agent has an active terminal session")
            .session_id
    }

    fn fake(fixture: &Fixture) -> Arc<FakeRuntime> {
        fixture.runtimes.fake(TERMINAL_RUNTIME)
    }

    fn fake_session(fixture: &Fixture, index: usize) -> Arc<FakeRuntimeSession> {
        fake(fixture).sessions()[index].clone()
    }

    fn state(fixture: &Fixture, agent: &Agent) -> AgentState {
        fixture.api.get_agent(agent.agent_id()).unwrap().state()
    }

    fn read_all(fixture: &Fixture, agent: &Agent, session: &SessionId) -> TerminalSlice {
        fixture
            .api
            .read_terminal(agent.agent_id(), session, None)
            .unwrap()
    }

    /// An Agent stored in terminal mode on a runtime, bypassing `create_agent`.
    fn seeded(fixture: &Fixture, name: &str, runtime: &str) -> Agent {
        fixture
            .agents
            .create(
                AgentDraft {
                    display_name: DisplayName::parse(name, "name", &cid()).unwrap(),
                    project_id: ProjectId::from_string("project-1"),
                    runtime_id: RuntimeId::parse(runtime, &cid()).unwrap(),
                    config: AgentConfig::default(),
                    interaction: InteractionMode::Terminal,
                    role: Default::default(),
                },
                &cid(),
            )
            .unwrap()
    }

    /// QA-001: the question the terminal asks is the Agent's until the user
    /// answers it with Enter; the arrow keys keep it.
    #[test]
    fn the_terminal_question_stays_until_enter_answers_it() {
        use cortex_domain::runtime::TerminalPrompt;

        let (fixture, agent, session) = ready_terminal();
        let id = agent.agent_id();
        fake_session(&fixture, 0).emit_terminal_prompt(TerminalPrompt::TrustFolder);
        assert_eq!(
            fixture.api.agent_terminal_prompt(id),
            Some(TerminalPrompt::TrustFolder)
        );

        fixture
            .api
            .write_terminal(id, &session, "\u{1b}[B")
            .unwrap();
        assert_eq!(
            fixture.api.agent_terminal_prompt(id),
            Some(TerminalPrompt::TrustFolder),
            "moving between the choices answers nothing"
        );
        fixture.api.write_terminal(id, &session, "\r").unwrap();
        assert_eq!(fixture.api.agent_terminal_prompt(id), None);
    }

    #[test]
    fn a_terminal_agent_is_ready_on_its_first_bytes_and_its_terminal_is_served_without_a_second_process()
     {
        let (fixture, agent, session) = ready_terminal();
        let id = agent.agent_id();

        let first = read_all(&fixture, &agent, &session);
        assert!(first.data.starts_with(b"fake terminal ready"));
        assert!(!first.ended);
        fixture.api.write_terminal(id, &session, "ls\r").unwrap();
        fixture.api.resize_terminal(id, &session, 100, 30).unwrap();

        assert_eq!(fake_session(&fixture, 0).terminal_writes(), [b"ls\r"]);
        let echoed = fixture
            .api
            .read_terminal(id, &session, Some(first.next))
            .unwrap();
        assert_eq!(echoed.data, b"ls\r", "the echo follows the first bytes");
        let info = fixture.api.agent_terminal(id).unwrap().unwrap();
        assert_eq!(info.session_id, session);
        assert_eq!(
            (info.size.cols(), info.size.rows()),
            (100, 30),
            "the size is remembered"
        );
        assert_eq!(
            fake_session(&fixture, 0).terminal_size(),
            (info.size, 1),
            "the process was resized, not replaced"
        );
        assert_eq!(
            fake(&fixture).sessions().len(),
            1,
            "one process per session"
        );
        assert!(
            fixture.api.agent_output(id, None).unwrap().lines.is_empty(),
            "the terminal is not the structured output"
        );

        let stopped = fixture.api.stop_agent(id).unwrap();

        assert_eq!(stopped.state(), AgentState::Stopped);
        assert!(fixture.api.agent_terminal(id).unwrap().is_none());
        assert_eq!(fake(&fixture).running(), 0);
        let tail = fixture
            .api
            .read_terminal(id, &session, Some(first.next))
            .unwrap();
        assert_eq!(
            (tail.data.as_slice(), tail.ended),
            (&b"ls\r"[..], true),
            "an ended session can still be read to its end"
        );
    }

    #[test]
    fn a_terminal_agent_takes_no_structured_input() {
        let (fixture, agent, _session) = ready_terminal();
        let created = terminal_agent(&fixture, "Idle");

        for target in [&agent, &created] {
            let error = fixture
                .api
                .send_to_agent(target.agent_id(), "hello")
                .unwrap_err();
            assert_eq!(error.code(), "runtime.unsupported_in_terminal_mode");
            assert_eq!(error.category(), ErrorCategory::User);
            assert_eq!(error.remediation(), Some("Type in the agent terminal."));
        }
        assert!(fake_session(&fixture, 0).inputs().is_empty());
    }

    #[test]
    fn the_terminal_mode_needs_a_runtime_that_supports_it_and_a_stopped_agent_to_change() {
        let fixture = Fixture::new();

        let refused = create(&fixture, "Nope", RUNTIME, InteractionMode::Terminal).unwrap_err();
        assert_eq!(refused.code(), "runtime.capability_missing");
        assert_eq!(refused.category(), ErrorCategory::User);
        assert!(refused.message().contains(RUNTIME));
        assert!(refused.remediation().is_some());
        assert!(fixture.api.list_agents().unwrap().is_empty());

        let structured = create(&fixture, "Plain", RUNTIME, InteractionMode::Structured).unwrap();
        let switch = |agent: &Agent, interaction| {
            fixture.api.update_agent_config(
                agent.agent_id(),
                UpdateAgentRequest {
                    display_name: None,
                    config: None,
                    interaction: Some(interaction),
                    role: None,
                },
            )
        };
        assert_eq!(
            switch(&structured, InteractionMode::Terminal)
                .unwrap_err()
                .code(),
            "runtime.capability_missing"
        );
        assert_eq!(
            fixture.api.get_agent(structured.agent_id()).unwrap(),
            structured,
            "a refused update changes nothing"
        );

        let capable = create(
            &fixture,
            "Capable",
            TERMINAL_RUNTIME,
            InteractionMode::Structured,
        )
        .unwrap();
        assert_eq!(
            switch(&capable, InteractionMode::Terminal)
                .unwrap()
                .interaction(),
            InteractionMode::Terminal
        );
        fixture.api.start_agent(capable.agent_id()).unwrap();
        assert_eq!(
            switch(&capable, InteractionMode::Structured)
                .unwrap_err()
                .code(),
            "agent.state_conflict",
            "the mode cannot change under a live session"
        );
        fixture.api.stop_agent(capable.agent_id()).unwrap();
        assert_eq!(
            switch(&capable, InteractionMode::Structured)
                .unwrap()
                .interaction(),
            InteractionMode::Structured
        );
    }

    #[test]
    fn a_start_checks_the_capability_again_and_changes_nothing_when_it_is_missing() {
        let fixture = Fixture::new();
        // Stored in terminal mode on a runtime without a terminal, as if the
        // adapter had been replaced by one that does not have it.
        let agent = seeded(&fixture, "Old", RUNTIME);

        let error = fixture.api.start_agent(agent.agent_id()).unwrap_err();

        assert_eq!(error.code(), "runtime.capability_missing");
        assert_eq!(state(&fixture, &agent), AgentState::Created);
        assert_eq!(fixture.slots.in_use(), 0);
        assert!(fixture.runtimes.fake(RUNTIME).sessions().is_empty());
    }

    #[test]
    fn a_wrong_session_or_agent_fails_closed_without_writing_or_showing_anything() {
        let (fixture, agent, session) = ready_terminal();
        let other = terminal_agent(&fixture, "Other");
        fixture.api.start_agent(other.agent_id()).unwrap();
        let other_session = session_of(&fixture, &other);
        let id = agent.agent_id();
        let bogus = SessionId::from_string("not-a-session");

        for wrong in [&bogus, &other_session] {
            for error in [
                fixture.api.write_terminal(id, wrong, "x").unwrap_err(),
                fixture.api.resize_terminal(id, wrong, 100, 30).unwrap_err(),
            ] {
                assert_eq!(error.code(), "terminal.session_mismatch");
                assert_eq!(error.category(), ErrorCategory::User);
                assert!(error.remediation().is_some());
            }
            let read = fixture.api.read_terminal(id, wrong, None).unwrap();
            assert_eq!((read.data.len(), read.ended), (0, true), "nothing leaks");
        }
        assert!(fake_session(&fixture, 0).terminal_writes().is_empty());
        assert!(fake_session(&fixture, 1).terminal_writes().is_empty());
        assert_eq!(fake_session(&fixture, 0).terminal_size().1, 0);
        // The right pair still works, so the refusals were about the pairing.
        fixture.api.write_terminal(id, &session, "ok").unwrap();
        assert_eq!(fake_session(&fixture, 0).terminal_writes(), [b"ok"]);
    }

    #[test]
    fn a_session_that_ended_or_an_agent_that_is_not_ready_takes_nothing() {
        let (fixture, agent, old) = ready_terminal();
        let id = agent.agent_id();
        fixture.api.stop_agent(id).unwrap();

        let stopped = fixture.api.write_terminal(id, &old, "x").unwrap_err();
        assert_eq!(stopped.code(), "agent.state_conflict");
        assert!(stopped.message().contains("STOPPED"));
        let resize = fixture.api.resize_terminal(id, &old, 100, 30).unwrap_err();
        assert_eq!(resize.code(), "agent.state_conflict");

        fixture.api.start_agent(id).unwrap();
        let renewed = session_of(&fixture, &agent);
        assert_ne!(renewed, old);
        let late = fixture.api.write_terminal(id, &old, "x").unwrap_err();
        assert_eq!(
            late.code(),
            "terminal.session_mismatch",
            "the old session is not the current one"
        );
        assert!(fake_session(&fixture, 0).terminal_writes().is_empty());
        assert!(fake_session(&fixture, 1).terminal_writes().is_empty());

        let created = terminal_agent(&fixture, "Never started");
        let never = fixture
            .api
            .write_terminal(created.agent_id(), &renewed, "x")
            .unwrap_err();
        assert_eq!(never.code(), "agent.state_conflict");
        assert!(
            fixture
                .api
                .agent_terminal(created.agent_id())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn an_agent_in_structured_mode_has_no_terminal() {
        let fixture = Fixture::new();
        let agent = create(&fixture, "Plain", RUNTIME, InteractionMode::Structured).unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();
        let session = SessionId::from_string("any");
        let id = agent.agent_id();

        assert!(fixture.api.agent_terminal(id).unwrap().is_none());
        for error in [
            fixture.api.write_terminal(id, &session, "x").unwrap_err(),
            fixture
                .api
                .resize_terminal(id, &session, 100, 30)
                .unwrap_err(),
            fixture.api.read_terminal(id, &session, None).unwrap_err(),
        ] {
            assert_eq!(error.code(), "terminal.session_mismatch");
            assert!(error.message().contains("not in terminal mode"));
        }
        assert!(
            fixture.runtimes.fake(RUNTIME).sessions()[0]
                .inputs()
                .is_empty()
        );
    }

    #[test]
    fn input_is_bounded_in_bytes_and_a_size_in_cells_and_nothing_is_written_when_refused() {
        let (fixture, agent, session) = ready_terminal();
        let id = agent.agent_id();
        let accepted = "x".repeat(MAX_INPUT_BYTES);
        // Few characters, too many bytes.
        let multibyte = "é".repeat(MAX_INPUT_BYTES / 2 + 1);

        fixture.api.write_terminal(id, &session, &accepted).unwrap();
        fixture.api.write_terminal(id, &session, "\u{3}").unwrap();
        for refused in [String::new(), "x".repeat(MAX_INPUT_BYTES + 1), multibyte] {
            let error = fixture
                .api
                .write_terminal(id, &session, &refused)
                .unwrap_err();
            assert_eq!(error.code(), "validation.invalid_input");
            assert_eq!(error.category(), ErrorCategory::User);
        }
        assert_eq!(
            fake_session(&fixture, 0).terminal_writes().len(),
            2,
            "only the two valid writes arrived"
        );

        for (cols, rows) in [(0, 24), (80, 0), (19, 24), (80, 4), (401, 24), (80, 201)] {
            let error = fixture
                .api
                .resize_terminal(id, &session, cols, rows)
                .unwrap_err();
            assert_eq!(error.code(), "validation.invalid_terminal_size");
        }
        fixture.api.resize_terminal(id, &session, 20, 5).unwrap();
        fixture.api.resize_terminal(id, &session, 400, 200).unwrap();
        assert_eq!(fake_session(&fixture, 0).terminal_size().1, 2);
        assert_eq!(fake(&fixture).sessions().len(), 1, "no process was added");
    }

    #[test]
    fn a_read_returns_at_most_64_kib_and_tells_a_slow_reader_what_it_missed() {
        let (fixture, agent, session) = ready_terminal();
        let chunk = vec![b'z'; 32 * 1024];
        for _ in 0..40 {
            fake_session(&fixture, 0).emit_terminal(&chunk);
        }

        let slice = read_all(&fixture, &agent, &session);

        assert_eq!(slice.data.len(), MAX_READ_BYTES);
        assert!(slice.dropped > 0, "the buffer is bounded and says so");
        assert_eq!(slice.next, slice.dropped + MAX_READ_BYTES as u64);
        assert!(!slice.ended);
        let more = fixture
            .api
            .read_terminal(agent.agent_id(), &session, Some(slice.next))
            .unwrap();
        assert_eq!((more.dropped, more.data.len()), (0, MAX_READ_BYTES));
    }

    #[test]
    fn leaving_the_cli_from_its_terminal_is_an_orderly_stop_not_a_crash() {
        let (fixture, agent, session) = ready_terminal();
        let published = fixture.bus.published().len();

        fake_session(&fixture, 0).exit_by_itself(0);

        let stopped = fixture.api.get_agent(agent.agent_id()).unwrap();
        assert_eq!(stopped.state(), AgentState::Stopped);
        assert!(stopped.last_failure().is_none());
        let events = fixture.bus.published();
        let types: Vec<_> = events[published..]
            .iter()
            .map(|event| event.event_type)
            .collect();
        assert_eq!(
            types,
            [
                "agent.state_changed",
                "agent.stopping",
                "session.closed",
                "agent.state_changed",
                "agent.stopped",
            ]
        );
        assert_eq!(
            events[published].payload["reason"],
            "session ended from the terminal"
        );
        assert_eq!(fixture.slots.in_use(), 0, "the slot went with the session");
        assert!(!read_all(&fixture, &agent, &session).data.is_empty());
        // The Agent is free to start again.
        fixture.api.start_agent(agent.agent_id()).unwrap();
        assert_eq!(fake(&fixture).sessions().len(), 2);
    }

    #[test]
    fn a_failing_or_unknown_exit_of_a_terminal_is_still_a_crash() {
        for code in [1, -1] {
            let (fixture, agent, _session) = ready_terminal();
            let published = fixture.bus.published().len();

            fake_session(&fixture, 0).exit_by_itself(code);

            let crashed = fixture.api.get_agent(agent.agent_id()).unwrap();
            assert_eq!(crashed.state(), AgentState::Crashed, "{code}");
            let failure = crashed.last_failure().unwrap();
            assert_eq!(failure.code(), "runtime.exited_unexpectedly");
            assert!(failure.message().contains(&format!("exit code {code}")));
            assert_eq!(
                fixture.bus.published()[published].event_type,
                "session.lost"
            );
            assert_eq!(fixture.slots.in_use(), 0);
        }
    }

    #[test]
    fn a_terminal_that_does_not_come_up_fails_the_start_with_its_cause() {
        for (start, code) in [
            (FakeStart::ExitDuringStartup, "runtime.start_failed"),
            (FakeStart::ExitAfterReady, "runtime.exited_unexpectedly"),
        ] {
            let fixture = Fixture::new();
            let agent = terminal_agent(&fixture, "Coder");
            fake(&fixture).set_start(start);

            let error = fixture.api.start_agent(agent.agent_id()).unwrap_err();

            assert_eq!(error.code(), code, "{start:?}");
            let failed = fixture.api.get_agent(agent.agent_id()).unwrap();
            assert_eq!(failed.state(), AgentState::Failed);
            assert_eq!(failed.last_failure().unwrap().code(), code);
            assert_eq!(fake(&fixture).running(), 0);
            assert_eq!(fixture.slots.in_use(), 0);
        }
    }

    /// The CLI exits by itself (code 0) while the user stops the Agent: the end
    /// is always `STOPPED`, never `CRASHED` or stuck in `STOPPING`, and the
    /// session and its slot go. Repeated because the two threads race.
    #[test]
    fn a_user_stop_racing_the_orderly_exit_of_the_cli_always_ends_stopped() {
        for _ in 0..200 {
            let (fixture, agent, _session) = ready_terminal();
            let id = agent.agent_id();
            let process = fake_session(&fixture, 0);

            thread::scope(|scope| {
                let exit = scope.spawn(|| process.exit_by_itself(0));
                let stop = scope.spawn(|| fixture.api.stop_agent(id));
                exit.join().unwrap();
                stop.join().unwrap().unwrap();
            });

            assert_eq!(state(&fixture, &agent), AgentState::Stopped);
            assert_eq!(fake(&fixture).running(), 0);
            assert_eq!(fixture.slots.in_use(), 0);
            fixture.api.start_agent(id).unwrap();
        }
    }

    #[test]
    fn bytes_of_an_earlier_session_never_reach_the_current_one() {
        let (fixture, agent, old_session) = ready_terminal();
        let id = agent.agent_id();
        fixture.api.restart_agent(id).unwrap();
        let current = session_of(&fixture, &agent);
        assert_ne!(current, old_session);

        fake_session(&fixture, 0).emit_terminal(b"from the old session");
        fake_session(&fixture, 0).exit_by_itself(1);

        assert_eq!(state(&fixture, &agent), AgentState::Ready);
        let shown = read_all(&fixture, &agent, &current);
        assert!(
            !String::from_utf8_lossy(&shown.data).contains("old session"),
            "{shown:?}"
        );
        let old = read_all(&fixture, &agent, &old_session);
        assert!(old.ended);
        assert!(
            !String::from_utf8_lossy(&old.data).contains("old session"),
            "the late bytes were dropped"
        );
    }

    #[test]
    fn terminal_sessions_count_against_the_process_limit_and_end_with_the_shutdown() {
        let fixture = Fixture::with_limit(1);
        let first = terminal_agent(&fixture, "First");
        let second = terminal_agent(&fixture, "Second");
        fixture.api.start_agent(first.agent_id()).unwrap();
        let session = session_of(&fixture, &first);

        let refused = fixture.api.start_agent(second.agent_id()).unwrap_err();

        assert_eq!(refused.code(), "resource.limit_reached");
        assert_eq!(state(&fixture, &second), AgentState::Created);
        fixture.api.stop_running_agents(&cid());
        assert_eq!(state(&fixture, &first), AgentState::Stopped);
        assert_eq!(fake(&fixture).running(), 0);
        assert_eq!(fixture.slots.in_use(), 0);
        assert!(read_all(&fixture, &first, &session).ended);
    }

    #[test]
    fn a_terminal_agent_left_ready_by_a_dead_cortex_is_recovered_as_crashed() {
        let fixture = Fixture::starting();
        // The Core is still starting: only the Agent Manager can seed it.
        let agent = seeded(&fixture, "Left", TERMINAL_RUNTIME);
        for next in [AgentState::Starting, AgentState::Ready] {
            fixture
                .agents
                .transition(agent.agent_id(), next, "seed", &cid())
                .unwrap();
        }

        fixture.api.recover(&cid()).unwrap();

        let recovered = fixture.api.get_agent(agent.agent_id()).unwrap();
        assert_eq!(recovered.state(), AgentState::Crashed);
        assert_eq!(
            recovered.last_failure().unwrap().code(),
            "recovery.cortex_restart"
        );
        assert_eq!(recovered.interaction(), InteractionMode::Terminal);
    }

    #[test]
    fn terminal_bytes_publish_no_event() {
        let (fixture, agent, session) = ready_terminal();
        let id = agent.agent_id();
        let published = fixture.bus.published().len();

        // More than the buffer holds, so the overflow is covered too.
        let chunk = vec![b'z'; 32 * 1024];
        for _ in 0..40 {
            fake_session(&fixture, 0).emit_terminal(&chunk);
        }
        fixture.api.write_terminal(id, &session, "typed\r").unwrap();
        let slice = read_all(&fixture, &agent, &session);

        assert!(
            !slice.data.is_empty() && slice.dropped > 0,
            "the bytes flowed"
        );
        let events = fixture.bus.published();
        let types: Vec<_> = events[published..]
            .iter()
            .map(|event| event.event_type)
            .collect();
        assert!(types.is_empty(), "terminal bytes are not events: {types:?}");
    }

    /// The tests below use the capabilities the Claude Code adapter declares:
    /// the terminal and the structured mode on one runtime, so only the
    /// Agent's mode can keep it out of the Tasks, the input and the interrupt.
    const CLAUDE_LIKE: &str = "claude-like-runtime";
    const PATIENCE: Duration = Duration::from_secs(5);

    fn claude_like() -> Fixture {
        Fixture::with_runtimes(
            FakeRuntimeRegistry::default().with_runtime(FakeRuntime::declaring(
                CLAUDE_LIKE,
                RuntimeCapabilities {
                    interactive_terminal: true,
                    interactive_input: true,
                    interrupt: true,
                    streaming: true,
                    turn_completion: true,
                    ..RuntimeCapabilities::default()
                },
            )),
        )
    }

    /// A started terminal Agent on the Claude-like runtime.
    fn claude_terminal(fixture: &Fixture, name: &str) -> Agent {
        let agent = create(fixture, name, CLAUDE_LIKE, InteractionMode::Terminal).unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap()
    }

    fn claude_session(fixture: &Fixture, index: usize) -> Arc<FakeRuntimeSession> {
        fixture.runtimes.fake(CLAUDE_LIKE).sessions()[index].clone()
    }

    /// An objective of one task, assigned to `assigned` when given. The Agents
    /// created before it made the Project.
    fn one_task(fixture: &Fixture, assigned: Option<&Agent>) -> Result<ObjectiveView, CortexError> {
        let project = fixture.api.list_projects().unwrap().remove(0);
        fixture.api.create_objective(CreateObjectiveRequest {
            project_id: project.project_id().clone(),
            title: "Ship it".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Task a".to_owned(),
                description: "Do a.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: assigned.map(|agent| agent.agent_id().clone()),
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: None,
            }],
        })
    }

    /// Waits until the Task is `COMPLETED`; the dispatcher runs on its own
    /// thread.
    fn wait_completed(fixture: &Fixture, task_id: &TaskId) -> TaskView {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let view = fixture.api.get_task(task_id).unwrap();
            if view.task.status() == TaskState::Completed {
                return view;
            }
            assert!(
                Instant::now() < deadline,
                "the task never completed: {view:?}"
            );
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_task_can_be_assigned_to_a_terminal_agent_of_a_runtime_that_has_a_terminal() {
        let fixture = claude_like();
        let terminal = claude_terminal(&fixture, "Coder");

        one_task(&fixture, Some(&terminal)).unwrap();

        assert_eq!(fixture.api.list_objectives().unwrap().len(), 1);
    }

    #[test]
    fn a_task_is_typed_into_a_terminal_agent_and_ends_when_its_terminal_goes_quiet() {
        let fixture = claude_like();
        let terminal = claude_terminal(&fixture, "Coder");
        let created = one_task(&fixture, None).unwrap();
        let task_id = created.tasks[0].task.task_id().clone();

        let process = claude_session(&fixture, 0);
        let deadline = Instant::now() + PATIENCE;
        while process.terminal_writes().len() < 2 {
            assert!(Instant::now() < deadline, "the task was never typed in");
            thread::sleep(Duration::from_millis(5));
        }
        let writes = process.terminal_writes();
        let pasted = String::from_utf8(writes[0].clone()).unwrap();
        assert!(
            pasted.starts_with("\u{1b}[200~") && pasted.ends_with("\u{1b}[201~"),
            "the task goes in as a bracketed paste: {pasted:?}"
        );
        assert!(pasted.contains("Do a."), "{pasted:?}");
        assert_eq!(writes[1], b"\r", "then Enter submits it");
        assert!(process.inputs().is_empty(), "no structured input was sent");
        assert_eq!(state(&fixture, &terminal), AgentState::Busy);

        // Still printing within the quiet period: nothing ends.
        fixture.clock.advance(1_000);
        fixture.api.supervise_executions();
        assert_eq!(
            fixture.api.get_task(&task_id).unwrap().task.status(),
            TaskState::Running
        );

        let quiet_ms = i64::try_from(TERMINAL_QUIET_PERIOD.as_millis()).unwrap();
        fixture.clock.advance(quiet_ms);
        fixture.api.supervise_executions();
        let done = wait_completed(&fixture, &task_id);

        assert_eq!(done.executions[0].agent_id(), terminal.agent_id());
        let deadline = Instant::now() + PATIENCE;
        while state(&fixture, &terminal) != AgentState::Ready {
            assert!(Instant::now() < deadline, "the Agent was never released");
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_terminal_agent_takes_no_interrupt_and_no_input_even_on_a_runtime_that_has_both() {
        let fixture = claude_like();
        let ready = claude_terminal(&fixture, "Coder");
        let session = session_of(&fixture, &ready);
        // Not started: the mode is checked before the state.
        let created = create(&fixture, "Idle", CLAUDE_LIKE, InteractionMode::Terminal).unwrap();

        for target in [&ready, &created] {
            for error in [
                fixture.api.interrupt_agent(target.agent_id()).unwrap_err(),
                fixture
                    .api
                    .send_to_agent(target.agent_id(), "hello")
                    .unwrap_err(),
            ] {
                assert_eq!(error.code(), "runtime.unsupported_in_terminal_mode");
                assert_eq!(error.category(), ErrorCategory::User);
                assert_eq!(error.remediation(), Some("Type in the agent terminal."));
            }
        }

        let process = claude_session(&fixture, 0);
        assert!(process.inputs().is_empty());
        assert!(process.terminal_writes().is_empty());
        assert!(!process.turn_running());
        assert_eq!(state(&fixture, &ready), AgentState::Ready);
        // The terminal is still its interface.
        fixture
            .api
            .write_terminal(ready.agent_id(), &session, "ls\r")
            .unwrap();
        assert_eq!(process.terminal_writes(), [b"ls\r"]);
    }
}
