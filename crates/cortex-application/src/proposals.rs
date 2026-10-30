//! The use cases of plan proposals (S14, ADR 0031): propose a plan for a
//! goal, list, edit, reject and approve it. The planner's text is untrusted:
//! a proposal is a record only, kept in its own store, and nothing here
//! touches the Orchestrator until [`CortexApi::approve_proposal_as`], which a
//! person alone may take, creates the Objective through the same code as
//! `create_objective`. The domain's [`ProposalLog`] decides every change of a
//! proposal; this layer resolves the project, checks permissions, persists
//! under the proposals' own lock and publishes the `proposal.*` facts after
//! releasing it. No Core state lock is held while the planner runs.

use std::sync::PoisonError;

use cortex_domain::error::CortexError;
use cortex_domain::event::event_types;
use cortex_domain::ids::{CorrelationId, ProjectId, ProposalId};
use cortex_domain::permission::Action;
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::proposal::{
    NewProposal, Plan, PlanInput, Proposal, ProposalLog, ProposalState, Source,
};
use cortex_domain::task::parse_goal;
use serde_json::{Value, json};

use crate::agent::project_not_found;
use crate::orchestration::{CreateObjectiveRequest, CreateTaskRequest, ObjectiveView};
use crate::{CallContext, CortexApi};

/// Source of the `proposal.*` events.
const PROPOSAL_SOURCE: &str = "Planner";
const MODULE: &str = "application.proposals";

/// Which proposals a read returns; each field narrows the list.
#[derive(Debug, Clone, Default)]
pub struct ProposalFilter {
    pub proposal_id: Option<ProposalId>,
    pub project_id: Option<ProjectId>,
    pub state: Option<ProposalState>,
}

impl CortexApi {
    /// Asks the planner to split `goal` into the Tasks of an Objective of the
    /// project and stores its answer as a pending proposal (ADR 0031). The
    /// answer must obey every rule of creation, or nothing is stored. No Task
    /// exists and nothing runs until a person approves the proposal.
    pub fn propose_objective(
        &self,
        project_id: &ProjectId,
        goal: &str,
    ) -> Result<Proposal, CortexError> {
        self.propose_objective_as(&CallContext::DESKTOP, project_id, goal)
    }

    /// `propose_objective` for `context`, a control action: it starts a
    /// runtime session and spends a turn.
    pub fn propose_objective_as(
        &self,
        context: &CallContext,
        project_id: &ProjectId,
        goal: &str,
    ) -> Result<Proposal, CortexError> {
        self.run_use_case_as(context, Action::ProposeObjective, |correlation_id| {
            let goal = parse_goal(goal, correlation_id)?;
            let project = self
                .projects
                .get(project_id, correlation_id)?
                .ok_or_else(|| project_not_found(project_id, correlation_id))?;
            let answer = self.planner.propose(goal, &project, correlation_id)?;
            let plan = Plan::parse(&answer, correlation_id)?;
            let origin = self.planner.origin();
            let now = self.clock.now();
            let proposal = self.change_proposals(correlation_id, |log| {
                log.propose(
                    NewProposal {
                        proposal_id: ProposalId::generate(self.ids.as_ref()),
                        project_id: project_id.clone(),
                        goal: goal.to_owned(),
                        plan,
                        source: Source::Planner {
                            runtime: origin.runtime,
                            model: origin.model,
                        },
                    },
                    now,
                    correlation_id,
                )
            })?;
            self.log_proposal("orchestrator.objective_proposed", &proposal, correlation_id);
            self.publish(
                event_types::PROPOSAL_CREATED,
                PROPOSAL_SOURCE,
                correlation_id,
                fact(&proposal, None),
            );
            Ok(proposal)
        })
    }

    /// The proposals that match `filter`, oldest first. Reading changes
    /// nothing, and the text of a proposal is data for whoever reads it.
    pub fn list_proposals(&self, filter: &ProposalFilter) -> Result<Vec<Proposal>, CortexError> {
        self.list_proposals_as(&CallContext::DESKTOP, filter)
    }

    pub fn list_proposals_as(
        &self,
        context: &CallContext,
        filter: &ProposalFilter,
    ) -> Result<Vec<Proposal>, CortexError> {
        self.run_use_case_as(context, Action::ListProposals, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            Ok(self
                .proposals
                .load(correlation_id)?
                .proposals()
                .iter()
                .filter(|proposal| {
                    scope
                        .as_ref()
                        .is_none_or(|project| proposal.project_id() == project)
                        && filter
                            .proposal_id
                            .as_ref()
                            .is_none_or(|id| proposal.proposal_id() == id)
                        && filter
                            .project_id
                            .as_ref()
                            .is_none_or(|id| proposal.project_id() == id)
                        && filter.state.is_none_or(|state| proposal.state() == state)
                })
                .cloned()
                .collect())
        })
    }

    /// A person's edit of a pending proposal: `plan` becomes a new pending
    /// revision, checked by every rule of creation, and the edited one is
    /// superseded for good. Editing a revision that was already replaced,
    /// approved or rejected is refused, so two people cannot both win.
    pub fn edit_proposal(
        &self,
        proposal_id: &ProposalId,
        plan: PlanInput,
    ) -> Result<Proposal, CortexError> {
        self.edit_proposal_as(&CallContext::DESKTOP, proposal_id, plan)
    }

    pub fn edit_proposal_as(
        &self,
        context: &CallContext,
        proposal_id: &ProposalId,
        plan: PlanInput,
    ) -> Result<Proposal, CortexError> {
        self.run_use_case_as(context, Action::EditProposal, |correlation_id| {
            let plan = Plan::from_input(plan, correlation_id)?;
            let by = context.caller().describe();
            let now = self.clock.now();
            let proposal = self.change_proposals(correlation_id, |log| {
                log.edit(
                    proposal_id,
                    ProposalId::generate(self.ids.as_ref()),
                    plan,
                    &by,
                    now,
                    correlation_id,
                )
            })?;
            self.log_proposal("orchestrator.proposal_edited", &proposal, correlation_id);
            self.publish(
                event_types::PROPOSAL_EDITED,
                PROPOSAL_SOURCE,
                correlation_id,
                fact(&proposal, Some(&by)),
            );
            Ok(proposal)
        })
    }

    /// A person's rejection of a pending proposal, with the reason they
    /// gave. It decides the proposal for good; no Objective is created.
    pub fn reject_proposal(
        &self,
        proposal_id: &ProposalId,
        reason: Option<&str>,
    ) -> Result<Proposal, CortexError> {
        self.reject_proposal_as(&CallContext::DESKTOP, proposal_id, reason)
    }

    pub fn reject_proposal_as(
        &self,
        context: &CallContext,
        proposal_id: &ProposalId,
        reason: Option<&str>,
    ) -> Result<Proposal, CortexError> {
        self.run_use_case_as(context, Action::RejectProposal, |correlation_id| {
            let by = context.caller().describe();
            let now = self.clock.now();
            let proposal = self.change_proposals(correlation_id, |log| {
                log.reject(proposal_id, reason, &by, now, correlation_id)
            })?;
            self.log_proposal("orchestrator.proposal_rejected", &proposal, correlation_id);
            self.publish(
                event_types::PROPOSAL_REJECTED,
                PROPOSAL_SOURCE,
                correlation_id,
                fact(&proposal, Some(&by)),
            );
            Ok(proposal)
        })
    }

    /// A person's approval of a pending proposal: the one operation that
    /// turns a planner's text into work. It creates the Objective with
    /// exactly the plan's Tasks through the code of `create_objective`, so
    /// every check of creation applies and the Tasks without dependencies
    /// become `READY` only now. The proposal is decided under the same lock,
    /// so approving twice, or approving one that was edited or rejected, is
    /// refused and creates no second Objective. If creation fails, the
    /// proposal stays pending.
    pub fn approve_proposal(
        &self,
        proposal_id: &ProposalId,
    ) -> Result<ApprovedProposal, CortexError> {
        self.approve_proposal_as(&CallContext::DESKTOP, proposal_id)
    }

    pub fn approve_proposal_as(
        &self,
        context: &CallContext,
        proposal_id: &ProposalId,
    ) -> Result<ApprovedProposal, CortexError> {
        self.run_use_case_as(context, Action::ApproveProposal, |correlation_id| {
            let by = context.caller().describe();
            let (proposal, objective) = {
                let _writer = self
                    .proposal_writer
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let mut log = self.proposals.load(correlation_id)?;
                let request = objective_request(log.pending_proposal(proposal_id, correlation_id)?);
                let objective = self.create_objective_in(context, request, correlation_id)?;
                let objective_id = objective.objective.objective_id().clone();
                let proposal = log.approve(
                    proposal_id,
                    objective_id.clone(),
                    &by,
                    self.clock.now(),
                    correlation_id,
                )?;
                log.prune();
                // shortcut: the Objective is created before the approval is
                // recorded, so a crash or a failed write between them leaves
                // the proposal pending; the error names the Objective so a
                // person rejects the proposal instead of approving it again.
                self.proposals.save(&log, correlation_id).map_err(|error| {
                    error.with_remediation(format!(
                        "Objective \"{objective_id}\" was created from this proposal; reject \
                         the proposal instead of approving it again."
                    ))
                })?;
                (proposal, objective)
            };
            self.log_proposal("orchestrator.proposal_approved", &proposal, correlation_id);
            self.publish(
                event_types::PROPOSAL_APPROVED,
                PROPOSAL_SOURCE,
                correlation_id,
                fact(&proposal, Some(&by)),
            );
            Ok(ApprovedProposal {
                proposal,
                objective,
            })
        })
    }

    /// Runs `change` on the stored log under the proposals' lock and writes
    /// the log back when it succeeds; a refusal stores nothing.
    fn change_proposals<T>(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut ProposalLog) -> Result<T, CortexError>,
    ) -> Result<T, CortexError> {
        let _writer = self
            .proposal_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut log = self.proposals.load(correlation_id)?;
        let changed = change(&mut log)?;
        log.prune();
        self.proposals.save(&log, correlation_id)?;
        Ok(changed)
    }

    fn log_proposal(&self, message: &'static str, proposal: &Proposal, cid: &CorrelationId) {
        self.log.log(
            LogRecord::new(LogLevel::Info, MODULE, message, cid)
                .field("proposal_id", proposal.proposal_id().as_str())
                .field("project_id", proposal.project_id().as_str())
                .field("revision", proposal.revision())
                .field(
                    "tasks",
                    u32::try_from(proposal.plan().tasks().len()).unwrap_or(u32::MAX),
                ),
        );
    }
}

/// The Objective a person's approval created, and the proposal it decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedProposal {
    pub proposal: Proposal,
    pub objective: ObjectiveView,
}

/// The request `create_objective` gets for a proposal: the plan's fields and
/// nothing else, so no Agent, path, model, timeout or retry count of the
/// planner reaches the Objective.
fn objective_request(proposal: &Proposal) -> CreateObjectiveRequest {
    CreateObjectiveRequest {
        project_id: proposal.project_id().clone(),
        title: proposal.plan().title().to_owned(),
        tasks: proposal
            .plan()
            .tasks()
            .iter()
            .map(|task| CreateTaskRequest {
                key: task.key.clone(),
                title: task.title.clone(),
                description: task.description.clone(),
                task_type: Some(task.task_type.as_str().to_owned()),
                priority: Some(task.priority.as_str().to_owned()),
                depends_on: task.depends_on.clone(),
                assigned_agent_id: None,
                requirements: task.requirements.clone(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: None,
                model: None,
            })
            .collect(),
    }
}

/// The payload of a `proposal.*` event: ids, revision and actor, never the
/// plan's text.
fn fact(proposal: &Proposal, by: Option<&str>) -> Value {
    let resolution = proposal.resolution();
    json!({
        "proposal_id": proposal.proposal_id().as_str(),
        "project_id": proposal.project_id().as_str(),
        "revision": proposal.revision(),
        "previous": proposal.previous().map(ProposalId::as_str),
        "state": proposal.state().as_str(),
        "tasks": proposal.plan().tasks().len(),
        "source": serde_json::to_value(proposal.source()).unwrap_or(Value::Null),
        "objective_id": resolution
            .and_then(|resolution| resolution.objective_id.as_ref())
            .map(|id| id.as_str()),
        "by": by,
    })
}

#[cfg(test)]
mod tests;
