//! Boot recovery (Plan §31.2 steps Process → Session → Agent, TODO 5.4): what
//! the composition root runs while the Core is `STARTING`, before it accepts
//! any command (I-L4). The persisted state is a hypothesis; the OS decides.
//!
//! No Session survives a restart of Cortex in V1.0 (Sessions are volatile and
//! not resumable), so every Agent persisted as active is `CRASHED` with its
//! cause, and a live process of the earlier run is ended, never reattached.
//! Resources start empty: the process slots live in memory and nothing holds
//! one yet.

use cortex_domain::agent::AgentFailure;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::event_types;
use cortex_domain::ids::{AgentId, CorrelationId, TaskId};
use cortex_domain::lifecycle::{AgentState, CorePhase};
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::task::TaskState;
use serde_json::json;

use crate::{CortexApi, Origin};

const MODULE: &str = "application.recovery";
/// Source of `core.recovery_completed`.
const SOURCE: &str = "Recovery";

/// What the recovery did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    /// Agents persisted as `STARTING`, `READY`, `BUSY` or `STOPPING`, now
    /// `CRASHED`.
    pub agents_crashed: Vec<AgentId>,
    /// Tasks persisted as `RUNNING`: their attempt ended `CRASHED` and the
    /// retry policy decided (TODO 8.9).
    pub tasks_reconciled: Vec<TaskId>,
    /// Live processes of the earlier run whose tree was ended.
    pub orphans_terminated: usize,
    /// Process records dropped because their process was gone or its PID
    /// belongs to another program now.
    pub process_records_dropped: usize,
}

impl CortexApi {
    /// Reconciles what the earlier run left with the real world: ends the
    /// recorded runtime processes that are still alive (identity validated by
    /// the Process Manager, never by name), moves every Agent persisted as
    /// `STARTING`, `READY`, `BUSY` or `STOPPING` to `CRASHED` with
    /// `recovery.cortex_restart`, and ends the attempt of every Task persisted
    /// as `RUNNING` (`CRASHED`, then the retry policy: `READY` or `FAILED`), so
    /// no attempt or Process is duplicated. Then publishes
    /// `core.recovery_completed`.
    /// Idempotent: a second run finds nothing to change. Only the composition
    /// root calls it, with the startup correlation id, and only while the Core
    /// is `STARTING`: later, live Agents would be mistaken for survivors. Any
    /// failure (an unreadable process record, a store that cannot be
    /// written) is a startup error: nothing is guessed.
    pub fn recover(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError> {
        let (_in_flight, phase) = self.enter(correlation_id)?;
        if phase != CorePhase::Starting {
            let error = CortexError::new(
                "recovery.invalid_phase",
                ErrorCategory::Internal,
                format!(
                    "Recovery runs only while the Core is STARTING, not {}",
                    phase.as_str()
                ),
                correlation_id,
            );
            self.log_failure("recover", &error, Origin::Desktop, None);
            return Err(error);
        }
        self.reconcile(correlation_id)
            .inspect_err(|error| self.log_failure("recover", error, Origin::Desktop, None))
    }

    fn reconcile(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError> {
        let orphans = self.processes.reconcile_orphans(correlation_id)?;
        let tasks_reconciled: Vec<TaskId> = self
            .orchestrator
            .list(correlation_id)?
            .iter()
            .flat_map(|objective| objective.tasks())
            .filter(|task| task.status() == TaskState::Running)
            .map(|task| task.task_id().clone())
            .collect();
        let mut agents_crashed = Vec::new();
        for agent in self.agents.list(correlation_id)? {
            // What the earlier run's console showed (QA-002); only once.
            self.sessions
                .seed_output(agent.agent_id(), self.transcripts.load(agent.agent_id()));
            let from = agent.state();
            if !from.has_live_session() {
                continue;
            }
            let cause = CortexError::new(
                "recovery.cortex_restart",
                ErrorCategory::Integration,
                format!(
                    "Cortex ended while the agent was {} and its runtime process did not survive",
                    from.as_str()
                ),
                correlation_id,
            );
            let crashed = self.agents.transition_from(
                agent.agent_id(),
                from,
                AgentState::Crashed,
                "Cortex restarted",
                Some(AgentFailure::from_error(&cause)),
                correlation_id,
            )?;
            if let Some(crashed) = crashed {
                agents_crashed.push(crashed.agent_id().clone());
            }
        }
        // A BUSY Agent's crash already ended its attempt (ADR 0011); this ends
        // the rest, e.g. a Task whose BUSY was never stored.
        self.orchestrator.reconcile_after_restart(correlation_id)?;
        let report = RecoveryReport {
            agents_crashed,
            tasks_reconciled,
            orphans_terminated: orphans.terminated,
            process_records_dropped: orphans.dropped,
        };
        self.publish(
            event_types::CORE_RECOVERY_COMPLETED,
            SOURCE,
            correlation_id,
            json!({
                "agents_crashed": report.agents_crashed.iter().map(AgentId::as_str).collect::<Vec<_>>(),
                "tasks_reconciled": report.tasks_reconciled.iter().map(TaskId::as_str).collect::<Vec<_>>(),
                "orphans_terminated": report.orphans_terminated,
                "process_records_dropped": report.process_records_dropped,
            }),
        );
        let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
        self.log.log(
            LogRecord::new(LogLevel::Info, MODULE, "recovery.completed", correlation_id)
                .field("agents_crashed", count(report.agents_crashed.len()))
                .field("tasks_reconciled", count(report.tasks_reconciled.len()))
                .field("orphans_terminated", count(report.orphans_terminated))
                .field(
                    "process_records_dropped",
                    count(report.process_records_dropped),
                ),
        );
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::agent::{Agent, AgentConfig, AgentDraft, InteractionMode};
    use cortex_domain::ids::{ProjectId, RuntimeId};
    use cortex_domain::name::DisplayName;
    use cortex_domain::process::OrphanReconciliation;
    use cortex_domain::testing::SequentialIds;

    use crate::fixture::{Fixture, RUNTIME};

    use super::*;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("boot"))
    }

    /// An Agent as the earlier run left it, in `state`.
    fn left_in(fixture: &Fixture, name: &str, state: AgentState) -> Agent {
        let created = fixture
            .agents
            .create(
                AgentDraft {
                    display_name: DisplayName::parse(name, "display_name", &cid()).unwrap(),
                    project_id: ProjectId::from_string("project"),
                    runtime_id: RuntimeId::parse(RUNTIME, &cid()).unwrap(),
                    config: AgentConfig::default(),
                    interaction: InteractionMode::Structured,
                    role: Default::default(),
                },
                &cid(),
            )
            .unwrap();
        let path: &[AgentState] = match state {
            AgentState::Created => &[],
            AgentState::Starting => &[AgentState::Starting],
            AgentState::Ready => &[AgentState::Starting, AgentState::Ready],
            AgentState::Busy => &[AgentState::Starting, AgentState::Ready, AgentState::Busy],
            AgentState::Paused => &[AgentState::Starting, AgentState::Ready, AgentState::Paused],
            AgentState::Stopping => &[AgentState::Starting, AgentState::Stopping],
            AgentState::Stopped => &[
                AgentState::Starting,
                AgentState::Stopping,
                AgentState::Stopped,
            ],
            AgentState::Failed => &[AgentState::Starting, AgentState::Failed],
            AgentState::Crashed => &[AgentState::Starting, AgentState::Crashed],
        };
        for next in path {
            fixture
                .agents
                .transition(created.agent_id(), *next, "seed", &cid())
                .unwrap();
        }
        fixture.agents.get(created.agent_id(), &cid()).unwrap()
    }

    fn stored(fixture: &Fixture, agent: &Agent) -> Agent {
        fixture.agents.get(agent.agent_id(), &cid()).unwrap()
    }

    /// QA-002: the console shows what the earlier run kept, then a line that
    /// marks the restart; a second recovery adds nothing.
    #[test]
    fn the_console_of_each_agent_shows_the_earlier_run_then_the_restart() {
        use cortex_domain::process::OutputStream;
        use cortex_domain::session::RESTART_BOUNDARY;

        let fixture = Fixture::starting();
        let talked = left_in(&fixture, "Talked", AgentState::Ready);
        let quiet = left_in(&fixture, "Quiet", AgentState::Stopped);
        fixture.transcripts.put(
            talked.agent_id(),
            vec![
                (OutputStream::Stdout, "1".to_owned()),
                (OutputStream::Stderr, "warning".to_owned()),
            ],
        );

        fixture.api.recover(&cid()).unwrap();
        fixture.api.recover(&cid()).unwrap();

        let lines: Vec<_> = fixture
            .sessions
            .output(talked.agent_id(), None)
            .lines
            .into_iter()
            .map(|line| (line.stream, line.text))
            .collect();
        assert_eq!(
            lines,
            [
                (OutputStream::Stdout, "1".to_owned()),
                (OutputStream::Stderr, "warning".to_owned()),
                (OutputStream::Stdout, RESTART_BOUNDARY.to_owned()),
            ]
        );
        assert!(
            fixture
                .sessions
                .output(quiet.agent_id(), None)
                .lines
                .is_empty()
        );
    }

    #[test]
    fn agents_left_active_crash_with_the_cause_and_the_others_are_left_alone() {
        let fixture = Fixture::starting();
        let active = [
            left_in(&fixture, "Starting", AgentState::Starting),
            left_in(&fixture, "Ready", AgentState::Ready),
            left_in(&fixture, "Paused", AgentState::Paused),
            left_in(&fixture, "Stopping", AgentState::Stopping),
        ];
        let resting = [
            left_in(&fixture, "Created", AgentState::Created),
            left_in(&fixture, "Stopped", AgentState::Stopped),
            left_in(&fixture, "Failed", AgentState::Failed),
            left_in(&fixture, "Crashed", AgentState::Crashed),
        ];
        let before: Vec<_> = resting
            .iter()
            .map(|agent| stored(&fixture, agent))
            .collect();
        fixture.processes.set_orphans(OrphanReconciliation {
            terminated: 2,
            dropped: 3,
        });

        let report = fixture.api.recover(&cid()).unwrap();

        assert_eq!(
            report,
            RecoveryReport {
                agents_crashed: active
                    .iter()
                    .map(|agent| agent.agent_id().clone())
                    .collect(),
                tasks_reconciled: Vec::new(),
                orphans_terminated: 2,
                process_records_dropped: 3,
            }
        );
        for (agent, from) in active
            .iter()
            .zip(["STARTING", "READY", "PAUSED", "STOPPING"])
        {
            let crashed = stored(&fixture, agent);
            assert_eq!(crashed.state(), AgentState::Crashed);
            let failure = crashed.last_failure().unwrap();
            assert_eq!(failure.code(), "recovery.cortex_restart");
            assert_eq!(
                failure.message(),
                format!(
                    "Cortex ended while the agent was {from} and its runtime process did not survive"
                )
            );
        }
        let after: Vec<_> = resting
            .iter()
            .map(|agent| stored(&fixture, agent))
            .collect();
        assert_eq!(after, before, "agents at rest are left alone");
        assert_eq!(fixture.processes.reconciliations(), 1);
    }

    #[test]
    fn recovery_is_idempotent_and_publishes_one_summary_per_run() {
        let fixture = Fixture::starting();
        let ready = left_in(&fixture, "Ready", AgentState::Ready);
        let published = fixture.bus.published().len();

        let first = fixture.api.recover(&cid()).unwrap();
        let after_first = stored(&fixture, &ready);
        let second = fixture.api.recover(&cid()).unwrap();

        assert_eq!(first.agents_crashed, [ready.agent_id().clone()]);
        assert!(second.agents_crashed.is_empty(), "nothing is left to fix");
        assert_eq!(stored(&fixture, &ready), after_first);
        let events = fixture.bus.published();
        let summaries: Vec<_> = events
            .iter()
            .skip(published)
            .filter(|event| event.event_type == "core.recovery_completed")
            .collect();
        assert_eq!(summaries.len(), 2);
        assert_eq!(summaries[0].source, "Recovery");
        assert_eq!(
            summaries[0].payload,
            json!({
                "agents_crashed": [ready.agent_id().as_str()],
                "tasks_reconciled": [],
                "orphans_terminated": 0,
                "process_records_dropped": 0,
            })
        );
        assert_eq!(summaries[1].payload["agents_crashed"], json!([]));
        let completed = fixture
            .log
            .records()
            .into_iter()
            .filter(|record| record.event == "recovery.completed")
            .count();
        assert_eq!(completed, 2);
    }

    #[test]
    fn recovery_runs_only_while_the_core_is_starting() {
        let fixture = Fixture::new();

        let error = fixture.api.recover(&cid()).unwrap_err();

        assert_eq!(error.code(), "recovery.invalid_phase");
        assert_eq!(error.category(), ErrorCategory::Internal);
        assert!(error.message().contains("READY"));
        assert_eq!(fixture.processes.reconciliations(), 0);
        assert_eq!(fixture.log.failures().len(), 1);
    }

    #[test]
    fn an_unreadable_process_record_fails_the_recovery_before_any_agent_changes() {
        let fixture = Fixture::starting();
        let ready = left_in(&fixture, "Ready", AgentState::Ready);
        fixture.processes.fail_reconcile(true);

        let error = fixture.api.recover(&cid()).unwrap_err();

        assert_eq!(error.code(), "storage.corrupt_record");
        assert_eq!(stored(&fixture, &ready).state(), AgentState::Ready);
        assert_eq!(fixture.log.failures().len(), 1);
    }
}
