//! The use cases of plan proposals (S14, ADR 0031): propose a plan for a
//! goal, list, edit, reject and approve it. The planner's text is untrusted:
//! a proposal is a record only, kept in its own store, and nothing here
//! touches the Orchestrator until [`CortexApi::approve_proposal_as`], which a
//! person alone may take, creates the Objective through the same code as
//! `create_objective` (with YOLO on the person's standing "ask me nothing"
//! approves it at once, WIT-61). The domain's [`ProposalLog`] decides every change of a
//! proposal; this layer resolves the project, checks permissions, persists
//! under the proposals' own lock and publishes the `proposal.*` facts after
//! releasing it. No Core state lock is held while the planner runs.

use std::sync::PoisonError;

use cortex_domain::code_graph::{GraphQuestion, MAX_QUESTION_CHARS};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::event_types;
use cortex_domain::ids::{CorrelationId, ObjectiveId, ProjectId, ProposalId};
use cortex_domain::permission::Action;
use cortex_domain::planning::{ContextPackage, ObjectiveReport, OpenWork};
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::project::Project;
use cortex_domain::proposal::{
    MAX_REASON_CHARS, NewProposal, Plan, PlanInput, Proposal, ProposalLog, ProposalState, Source,
};
use cortex_domain::task::{Objective, TaskState, parse_goal};
use serde_json::{Value, json};

use crate::agent::project_not_found;
use crate::orchestration::{CreateObjectiveRequest, CreateTaskRequest, ObjectiveView, approver_of};
use crate::{CallContext, CortexApi};

/// Source of the `proposal.*` events.
const PROPOSAL_SOURCE: &str = "Planner";
const MODULE: &str = "application.proposals";
/// The tokens of the code graph's answer the planner gets (WIT-58).
const PLANNER_GRAPH_BUDGET: u32 = 1_200;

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
            let package = self.research(&project, goal, correlation_id);
            self.plan_and_store(&project, goal, goal, package, None, correlation_id)
        })
        .map(|proposal| self.start_under_yolo(proposal))
    }

    /// With YOLO on, a plan starts at once (WIT-61): the person chose to be asked
    /// nothing. Approved as the person would, through the same use case; if that
    /// fails the proposal stays pending for them.
    fn start_under_yolo(&self, proposal: Proposal) -> Proposal {
        if !self.approvals.yolo() {
            return proposal;
        }
        self.approve_proposal(proposal.proposal_id())
            .map_or(proposal, |approved| approved.proposal)
    }

    /// Asks the planner for the work that continues `objective_id` (ADR 0055):
    /// it gets the original goal, a fresh context package and the report of
    /// what the Objective's Tasks became, with `note`, the person's word on
    /// what to change. The answer is stored as a pending proposal that names
    /// the Objective; approving it cancels this one's open Tasks and creates a
    /// new Objective, keeping its completed Tasks and history (WIT-54).
    /// Nothing runs before a person approves, so no Agent can change the plan
    /// by itself. Refused while a Task of the Objective runs
    /// (`proposal.objective_running`) and once an approved replan continues
    /// it (`proposal.already_replanned`).
    pub fn propose_replan(
        &self,
        objective_id: &ObjectiveId,
        note: Option<&str>,
    ) -> Result<Proposal, CortexError> {
        self.propose_replan_as(&CallContext::DESKTOP, objective_id, note)
    }

    /// `propose_replan` for `context`, a control action like
    /// `propose_objective`.
    pub fn propose_replan_as(
        &self,
        context: &CallContext,
        objective_id: &ObjectiveId,
        note: Option<&str>,
    ) -> Result<Proposal, CortexError> {
        self.run_use_case_as(context, Action::ProposeObjective, |correlation_id| {
            let note = note.map(str::trim).filter(|note| !note.is_empty());
            if let Some(note) = note
                && (note.chars().count() > MAX_REASON_CHARS || note.chars().any(char::is_control))
            {
                return Err(CortexError::new(
                    "validation.invalid_proposal",
                    ErrorCategory::User,
                    format!(
                        "The note must have at most {MAX_REASON_CHARS} characters and no \
                         control characters"
                    ),
                    correlation_id,
                ));
            }
            let objective = self.orchestrator.get(objective_id, correlation_id)?;
            if runs_a_task(&objective) {
                return Err(objective_running(objective_id, correlation_id));
            }
            let project_id = objective.project_id();
            let project = self
                .projects
                .get(project_id, correlation_id)?
                .ok_or_else(|| project_not_found(project_id, correlation_id))?;
            let log = self.proposals.load(correlation_id)?;
            if let Some(continuation) = continuation_of(&log, objective_id) {
                return Err(already_replanned(
                    objective_id,
                    continuation,
                    correlation_id,
                ));
            }
            let origin = origin_of(&log, objective_id);
            let report = ObjectiveReport::of(&objective, origin);
            let goal = origin.map_or_else(|| objective.title().to_owned(), |p| p.goal().to_owned());
            let mut package = self.research(&project, &goal, correlation_id);
            let mut previous = report.render();
            if let Some(note) = note {
                previous.push_str(&format!(
                    "Note from the person who asked for this replan: {note}\n"
                ));
            }
            package.previous = Some(previous);
            let ask = format!(
                "{goal}\n\nThis is a replan: the objective in the project context was already \
                 worked on. Plan only what is still missing or must be redone, building on what \
                 its tasks completed."
            );
            self.plan_and_store(
                &project,
                &goal,
                &ask,
                package,
                Some(objective_id.clone()),
                correlation_id,
            )
        })
        .map(|proposal| self.start_under_yolo(proposal))
    }

    /// The Validation Report of `objective_id` (ADR 0055): each Task's state,
    /// attempts, evidence and cause, the plan's acceptance and done criteria,
    /// and the issues a person must look at. Read only; computed each time.
    pub fn objective_report(
        &self,
        objective_id: &ObjectiveId,
    ) -> Result<ObjectiveReport, CortexError> {
        self.objective_report_as(&CallContext::DESKTOP, objective_id)
    }

    pub fn objective_report_as(
        &self,
        context: &CallContext,
        objective_id: &ObjectiveId,
    ) -> Result<ObjectiveReport, CortexError> {
        self.run_use_case_as(context, Action::ListTasks, |correlation_id| {
            let scope = self.read_scope(context, correlation_id)?;
            let objective = self
                .orchestrator
                .get(objective_id, correlation_id)
                .and_then(|objective| match &scope {
                    Some(project) if objective.project_id() != project => {
                        Err(Objective::not_found_error(objective_id, correlation_id))
                    }
                    _ => Ok(objective),
                })?;
            let log = self.proposals.load(correlation_id)?;
            let mut report = ObjectiveReport::of(&objective, origin_of(&log, objective_id));
            report.continued_by = continuation_of(&log, objective_id)
                .and_then(Proposal::objective_id)
                .cloned();
            Ok(report)
        })
    }

    /// Stage 2 of ADR 0055: what Cortex can learn about `project` for `goal`
    /// before the planner runs, from the bounded read-only look of ADR 0039
    /// and its own records. Never fails: what cannot be learned is a gap in
    /// the package, and planning goes on.
    fn research(
        &self,
        project: &Project,
        goal: &str,
        correlation_id: &CorrelationId,
    ) -> ContextPackage {
        let scan = self.project_scanner.scan(project, correlation_id);
        let files = self.project_scanner.files(project, correlation_id);
        let mut gaps = Vec::new();
        let instructions = match self
            .project_context
            .decisions(project.project_id(), correlation_id)
        {
            Ok(decisions) => decisions
                .into_iter()
                .filter(|decision| decision.included)
                .map(|decision| decision.path)
                .collect(),
            Err(error) => {
                gaps.push(format!(
                    "the user's decisions on instruction files could not be read ({})",
                    error.code()
                ));
                Vec::new()
            }
        };
        let open_work = match self.orchestrator.list(correlation_id) {
            Ok(objectives) => objectives
                .iter()
                .filter(|objective| objective.project_id() == project.project_id())
                .flat_map(|objective| {
                    objective
                        .tasks()
                        .iter()
                        .filter(|task| {
                            matches!(
                                task.status(),
                                TaskState::Created
                                    | TaskState::Ready
                                    | TaskState::Running
                                    | TaskState::Blocked
                            )
                        })
                        .map(|task| OpenWork {
                            objective_id: objective.objective_id().clone(),
                            objective: objective.title().to_owned(),
                            task: task.title().to_owned(),
                            state: task.status().as_str().to_owned(),
                            paths: task.paths().to_vec(),
                        })
                })
                .collect(),
            Err(error) => {
                gaps.push(format!(
                    "the project's open objectives could not be read ({})",
                    error.code()
                ));
                Vec::new()
            }
        };
        let mut package = ContextPackage::build(goal, Some(&scan), &files, instructions, open_work);
        package.gaps.extend(gaps);
        // The code graph first (WIT-58): where the goal's words are in the
        // code and what depends on them. Never blocks planning.
        if self.code_graphs.status_of(project).answers() {
            let question = GraphQuestion::Query {
                text: goal.chars().take(MAX_QUESTION_CHARS).collect(),
                budget: PLANNER_GRAPH_BUDGET,
            };
            match self.code_graphs.ask(project, &question, correlation_id) {
                Ok(answer) => package.code_graph = Some(answer),
                Err(error) => package.gaps.push(format!(
                    "the code graph could not be read ({})",
                    error.code()
                )),
            }
        } else {
            // Built now, in the background, for the plans that follow.
            self.code_graphs
                .request(project.project_id(), "first_query");
            package
                .gaps
                .push("the project has no code graph yet (Cortex started building it)".to_owned());
        }
        self.log.log(
            LogRecord::new(
                LogLevel::Info,
                MODULE,
                "orchestrator.context_gathered",
                correlation_id,
            )
            .field("project_id", project.project_id().as_str())
            .field("relevant_files", count(package.relevant_files.len()))
            .field("files_seen", package.files_seen)
            .field("open_work", count(package.open_work.len()))
            .field("gaps", count(package.gaps.len())),
        );
        package
    }

    /// Stages 3 and 4 of ADR 0055: the planner answers `ask` with `package`
    /// as data, the answer must obey every rule of creation, and it is stored
    /// as a pending proposal for `goal` with the package that informed it.
    /// No Task exists and nothing runs until a person approves it.
    fn plan_and_store(
        &self,
        project: &Project,
        goal: &str,
        ask: &str,
        package: ContextPackage,
        replans: Option<ObjectiveId>,
        correlation_id: &CorrelationId,
    ) -> Result<Proposal, CortexError> {
        let answer =
            self.planner
                .propose_in_context(ask, &package.render(), project, correlation_id)?;
        let plan = Plan::parse(&answer, correlation_id)?;
        let origin = self.planner.origin();
        let now = self.clock.now();
        let proposal = self.change_proposals(correlation_id, |log| {
            log.propose(
                NewProposal {
                    proposal_id: ProposalId::generate(self.ids.as_ref()),
                    project_id: project.project_id().clone(),
                    goal: goal.to_owned(),
                    plan,
                    source: Source::Planner {
                        runtime: origin.runtime,
                        model: origin.model,
                    },
                    context: Some(package),
                    replans,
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
    /// proposal stays pending. A replan first supersedes the Objective it
    /// continues (see `supersede`).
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
                let pending = log.pending_proposal(proposal_id, correlation_id)?;
                let request = objective_request(pending);
                if let Some(previous) = pending.replans().cloned() {
                    self.supersede(context, &log, &previous, proposal_id, correlation_id)?;
                }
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

    /// Before the continuation of a replan exists (WIT-54), the replanned
    /// Objective `previous` gives up the work it has not done, so the same
    /// step never runs in both: its open Tasks are cancelled with the
    /// proposal named in their cause, and its completed Tasks keep their
    /// results and evidence. Refused when another approved replan already
    /// continues it (`proposal.already_replanned`) or while one of its Tasks
    /// runs (`proposal.objective_running`), so no running turn is cut.
    ///
    /// shortcut: this runs before the continuation is created, so a creation
    /// that fails leaves `previous` cancelled and the proposal pending; a
    /// second approval retries the creation. Cancelling after creation would
    /// instead leave both Objectives open on a failure.
    fn supersede(
        &self,
        context: &CallContext,
        log: &ProposalLog,
        previous: &ObjectiveId,
        proposal_id: &ProposalId,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        if let Some(continuation) = continuation_of(log, previous) {
            return Err(already_replanned(previous, continuation, correlation_id));
        }
        if runs_a_task(&self.orchestrator.get(previous, correlation_id)?) {
            return Err(objective_running(previous, correlation_id));
        }
        let cancellation = self.orchestrator.cancel_objective(
            previous,
            &format!(
                "replanned: proposal \"{proposal_id}\" continues this work in a new objective"
            ),
            Some(&approver_of(context)),
            correlation_id,
        )?;
        // A Task the dispatcher started after the check above.
        for attempt in &cancellation.interrupted {
            self.end_cancelled_attempt(
                &attempt.agent_id,
                &attempt.execution_id,
                "task replanned",
                correlation_id,
            );
        }
        Ok(())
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

/// The request `create_objective` gets for a proposal: the plan's draft and
/// nothing else, so no Agent, model, timeout or retry count of the planner
/// reaches the Objective. Each Task's description carries its acceptance
/// criteria and the plan's constraints, and its files become its `paths`
/// lease (ADR 0055).
fn objective_request(proposal: &Proposal) -> CreateObjectiveRequest {
    let draft = proposal.plan().draft(proposal.project_id().clone());
    CreateObjectiveRequest {
        project_id: draft.project_id,
        title: draft.title,
        tasks: draft
            .tasks
            .into_iter()
            .map(|task| CreateTaskRequest {
                key: task.key,
                title: task.title,
                description: task.description,
                task_type: Some(task.task_type.as_str().to_owned()),
                priority: Some(task.priority.as_str().to_owned()),
                depends_on: task.depends_on,
                assigned_agent_id: None,
                requirements: task.requirements,
                outputs: Vec::new(),
                paths: task.paths,
                timeout_secs: None,
                max_retries: None,
                model: None,
            })
            .collect(),
    }
}

/// The proposal whose approval created `objective_id`, if one did.
fn origin_of<'a>(log: &'a ProposalLog, objective_id: &ObjectiveId) -> Option<&'a Proposal> {
    log.proposals()
        .iter()
        .find(|proposal| proposal.objective_id() == Some(objective_id))
}

/// The approved replan that continues `objective_id`, if one does: there is
/// at most one, since approving a second is refused.
fn continuation_of<'a>(log: &'a ProposalLog, objective_id: &ObjectiveId) -> Option<&'a Proposal> {
    log.proposals().iter().find(|proposal| {
        proposal.state() == ProposalState::Approved && proposal.replans() == Some(objective_id)
    })
}

fn runs_a_task(objective: &Objective) -> bool {
    objective
        .tasks()
        .iter()
        .any(|task| task.status() == TaskState::Running)
}

fn objective_running(objective_id: &ObjectiveId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "proposal.objective_running",
        ErrorCategory::User,
        format!("A task of objective \"{objective_id}\" is still running"),
        correlation_id,
    )
    .with_remediation("Wait for it to end, or pause the objective, then replan.")
}

fn already_replanned(
    objective_id: &ObjectiveId,
    continuation: &Proposal,
    correlation_id: &CorrelationId,
) -> CortexError {
    let by = continuation.objective_id().map_or_else(String::new, |id| {
        format!(": objective \"{id}\" continues it")
    });
    CortexError::new(
        "proposal.already_replanned",
        ErrorCategory::User,
        format!("Objective \"{objective_id}\" was already replanned{by}"),
        correlation_id,
    )
    .with_remediation("Replan the continuation objective instead.")
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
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
        "replans": proposal.replans().map(ObjectiveId::as_str),
        "by": by,
    })
}

#[cfg(test)]
mod tests;
