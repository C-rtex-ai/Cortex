//! Snapshots (ADR 0043): before the first session of a Project starts, Cortex
//! compresses its folder, and one button of the window puts every Project back
//! as its latest snapshot had it. A snapshot never holds up a session: when it
//! cannot be taken (the folder is too large, the disk is full) the session
//! starts anyway and the reason is logged and published.
//!
//! A restore is never silent about what it replaces: it refuses while an Agent
//! of an affected Project runs (it would write over the restore), and it takes
//! a snapshot of the current state first, so the next press of the button
//! undoes it.

use cortex_domain::agent::Agent;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::project::Project;
use cortex_domain::snapshot::{RestoreReport, SnapshotInfo, SnapshotReason};
use serde_json::json;

use crate::{Access, CortexApi};

const MODULE: &str = "application.snapshots";
const SOURCE: &str = "Snapshots";

/// The latest snapshot of a Project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotView {
    pub project_id: ProjectId,
    pub project_name: String,
    pub snapshot: SnapshotInfo,
}

/// What a restore did to one Project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoredProject {
    pub project_id: ProjectId,
    pub project_name: String,
    /// The snapshot it put back.
    pub snapshot: SnapshotInfo,
    pub report: RestoreReport,
}

/// An Agent whose session may be writing in its Project's folder.
fn is_live(state: AgentState) -> bool {
    matches!(
        state,
        AgentState::Starting
            | AgentState::Ready
            | AgentState::Busy
            | AgentState::Paused
            | AgentState::Stopping
    )
}

impl CortexApi {
    /// The latest snapshot of each Project that has one, newest first.
    pub fn list_snapshots(&self) -> Result<Vec<SnapshotView>, CortexError> {
        self.run_use_case("list_snapshots", Access::Read, |correlation_id| {
            self.latest_snapshots(correlation_id)
        })
    }

    /// Puts every Project that has a snapshot back as its latest one had it:
    /// the files the Agents changed or deleted return, the ones they made are
    /// deleted (`.git`, build folders and files over 100 MiB are never
    /// touched). Refused while an Agent of one of them runs
    /// (`snapshot.agents_running`) and with no snapshot at all
    /// (`snapshot.none`). The current state is snapshotted first.
    pub fn restore_snapshots(&self) -> Result<Vec<RestoredProject>, CortexError> {
        self.run_use_case("restore_snapshots", Access::Write, |correlation_id| {
            let latest = self.latest_snapshots(correlation_id)?;
            if latest.is_empty() {
                return Err(CortexError::new(
                    "snapshot.none",
                    ErrorCategory::User,
                    "There is no snapshot to restore yet",
                    correlation_id,
                )
                .with_remediation(
                    "A snapshot is taken before the first session of a project starts.",
                ));
            }
            let running: Vec<String> = self
                .agents
                .list(correlation_id)?
                .iter()
                .filter(|agent| {
                    is_live(agent.state())
                        && latest
                            .iter()
                            .any(|view| &view.project_id == agent.project_id())
                })
                .map(|agent| agent.display_name().to_string())
                .collect();
            if !running.is_empty() {
                return Err(CortexError::new(
                    "snapshot.agents_running",
                    ErrorCategory::User,
                    format!(
                        "Agents are running in these projects: {}",
                        running.join(", ")
                    ),
                    correlation_id,
                )
                .with_remediation(
                    "Stop them first: a running agent would write over the restore.",
                ));
            }
            // The way back first: nothing is replaced until every project has it.
            let mut projects = Vec::new();
            for view in &latest {
                let project = self
                    .projects
                    .get(&view.project_id, correlation_id)?
                    .ok_or_else(|| {
                        crate::agent::project_not_found(&view.project_id, correlation_id)
                    })?;
                self.snapshots.take(
                    &project,
                    SnapshotReason::Restore,
                    self.clock.now(),
                    correlation_id,
                )?;
                projects.push(project);
            }
            let mut restored = Vec::new();
            for (view, project) in latest.into_iter().zip(projects) {
                let report = self
                    .snapshots
                    .restore(&view.snapshot, &project, correlation_id)?;
                self.log.log(
                    LogRecord::new(LogLevel::Warn, MODULE, "snapshot.restored", correlation_id)
                        .field("project_id", view.project_id.as_str())
                        .field("snapshot_id", view.snapshot.snapshot_id.as_str())
                        .field("restored", report.restored)
                        .field("removed", report.removed)
                        .field("failed", report.failed.len() as u32),
                );
                self.publish(
                    "snapshot.restored",
                    SOURCE,
                    correlation_id,
                    json!({
                        "project_id": view.project_id.as_str(),
                        "snapshot_id": view.snapshot.snapshot_id,
                        "restored": report.restored,
                        "removed": report.removed,
                        "failed": report.failed.len(),
                    }),
                );
                restored.push(RestoredProject {
                    project_id: view.project_id,
                    project_name: view.project_name,
                    snapshot: view.snapshot,
                    report,
                });
            }
            Ok(restored)
        })
    }

    fn latest_snapshots(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Vec<SnapshotView>, CortexError> {
        let mut views = Vec::new();
        for project in self.projects.list(correlation_id)? {
            if let Some(snapshot) = self
                .snapshots
                .list(project.project_id(), correlation_id)?
                .into_iter()
                .next()
            {
                views.push(SnapshotView {
                    project_id: project.project_id().clone(),
                    project_name: project.name().to_string(),
                    snapshot,
                });
            }
        }
        views.sort_by_key(|view| std::cmp::Reverse(view.snapshot.taken_at.as_unix_millis()));
        Ok(views)
    }

    /// Before `agent` starts a session: snapshots its Project's folder, unless
    /// another Agent of the Project already runs (the folder is then in the
    /// middle of that session's work, and the snapshot from before it is the one
    /// to keep). Never fails: a snapshot that cannot be taken is logged and
    /// published as `snapshot.skipped`, and the session starts.
    pub(crate) fn snapshot_before_session(
        &self,
        agent: &Agent,
        project: &Project,
        correlation_id: &CorrelationId,
    ) {
        let others_run = self.agents.list(correlation_id).is_ok_and(|agents| {
            agents.iter().any(|other| {
                other.agent_id() != agent.agent_id()
                    && other.project_id() == agent.project_id()
                    && is_live(other.state())
            })
        });
        if others_run {
            return;
        }
        match self.snapshots.take(
            project,
            SnapshotReason::Session,
            self.clock.now(),
            correlation_id,
        ) {
            // Logged, not published: nothing waits for it, and it comes before every
            // first session, so an event would sit in front of all of that start's.
            Ok(snapshot) => self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "snapshot.taken", correlation_id)
                    .field("project_id", project.project_id().as_str())
                    .field("snapshot_id", snapshot.snapshot_id.as_str())
                    .field("files", snapshot.files)
                    .field("bytes", snapshot.bytes.to_string()),
            ),
            Err(error) => {
                self.log.log(
                    LogRecord::new(LogLevel::Warn, MODULE, "snapshot.skipped", correlation_id)
                        .field("project_id", project.project_id().as_str())
                        .field("code", error.code())
                        .field("message", error.message().to_owned()),
                );
                self.publish(
                    "snapshot.skipped",
                    SOURCE,
                    correlation_id,
                    json!({
                        "project_id": project.project_id().as_str(),
                        "code": error.code(),
                        "message": error.message(),
                    }),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::snapshot::SnapshotReason;

    use crate::fixture::{Fixture, RUNTIME};

    fn kinds(fixture: &Fixture) -> Vec<&'static str> {
        fixture
            .snapshots
            .taken()
            .into_iter()
            .map(|(_, reason)| reason.as_str())
            .collect()
    }

    #[test]
    fn the_first_session_of_a_project_is_snapshotted_and_a_second_agent_does_not_add_one() {
        let fixture = Fixture::new();
        let first = fixture.agent_on(RUNTIME);
        let second = fixture.agent_on(RUNTIME);

        fixture.api.start_agent(first.agent_id()).unwrap();
        fixture.api.start_agent(second.agent_id()).unwrap();

        assert_eq!(kinds(&fixture), ["session"], "only before the first session");
    }

    #[test]
    fn a_snapshot_that_cannot_be_taken_never_stops_the_session() {
        let fixture = Fixture::new();
        fixture.snapshots.fail_take(true);
        let agent = fixture.agent_on(RUNTIME);

        let started = fixture.api.start_agent(agent.agent_id()).unwrap();

        assert_eq!(started.state().as_str(), "READY");
        let skipped: Vec<_> = fixture
            .bus
            .published()
            .into_iter()
            .filter(|event| event.event_type == "snapshot.skipped")
            .collect();
        assert_eq!(skipped.len(), 1);
        assert_eq!(skipped[0].payload["code"], "snapshot.too_large");
    }

    #[test]
    fn nothing_restores_without_a_snapshot_nor_while_an_agent_of_the_project_runs() {
        let fixture = Fixture::new();
        assert_eq!(
            fixture.api.restore_snapshots().unwrap_err().code(),
            "snapshot.none"
        );
        let agent = fixture.agent_on(RUNTIME);
        fixture.api.start_agent(agent.agent_id()).unwrap();
        assert_eq!(fixture.api.list_snapshots().unwrap().len(), 1);

        let refused = fixture.api.restore_snapshots().unwrap_err();

        assert_eq!(refused.code(), "snapshot.agents_running");
        assert!(fixture.snapshots.restored().is_empty());
    }

    #[test]
    fn a_restore_snapshots_the_current_state_first_so_the_next_one_undoes_it() {
        let fixture = Fixture::new();
        let agent = fixture.agent_on(RUNTIME);
        fixture.api.start_agent(agent.agent_id()).unwrap();
        fixture.api.stop_agent(agent.agent_id()).unwrap();

        let restored = fixture.api.restore_snapshots().unwrap();

        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].snapshot.reason, SnapshotReason::Session);
        assert_eq!(kinds(&fixture), ["session", "restore"]);
        assert_eq!(fixture.snapshots.restored(), ["1-session"]);
        // The latest is now the one taken before the restore.
        let latest = fixture.api.list_snapshots().unwrap();
        assert_eq!(latest[0].snapshot.reason, SnapshotReason::Restore);
    }
}
