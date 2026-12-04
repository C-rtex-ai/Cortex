use serde_json::{Value, json};

use super::*;
use crate::ids::CorrelationId;
use crate::ports::IdPort;

struct FixedId;

impl IdPort for FixedId {
    fn new_id(&self) -> String {
        "corr-1".to_owned()
    }
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&FixedId)
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

fn project() -> ProjectId {
    ProjectId::from_string("p1")
}

fn answer(tasks: Value) -> String {
    json!({"title": "Login", "tasks": tasks}).to_string()
}

fn two_tasks() -> String {
    answer(json!([
        {"key": "model", "title": "Model", "estimate": "small"},
        {"key": "page", "title": "Page", "depends_on": ["model"], "requirements": ["streaming"],
         "type": "implementation", "priority": "high", "estimate": "large"},
    ]))
}

fn plan(raw: &str) -> Plan {
    Plan::parse(raw, &cid()).expect("a valid plan")
}

fn code(result: Result<impl std::fmt::Debug, CortexError>) -> &'static str {
    result.expect_err("an error").code()
}

fn new(id: &str, plan: Plan) -> NewProposal {
    NewProposal {
        proposal_id: ProposalId::from_string(id),
        project_id: project(),
        goal: "add a login page".to_owned(),
        plan,
        source: Source::Planner {
            runtime: Some("claude-code".to_owned()),
            model: None,
        },
        context: None,
        replans: None,
    }
}

fn log_with(id: &str) -> ProposalLog {
    let mut log = ProposalLog::default();
    log.propose(new(id, plan(&two_tasks())), at(1), &cid())
        .unwrap();
    log
}

fn id(raw: &str) -> ProposalId {
    ProposalId::from_string(raw)
}

#[test]
fn a_planner_answer_becomes_a_plan_with_its_estimates() {
    let plan = plan(&two_tasks());

    assert_eq!(plan.title(), "Login");
    assert_eq!(plan.tasks().len(), 2);
    assert_eq!(plan.tasks()[0].estimate, Some(Estimate::Small));
    assert_eq!(plan.tasks()[1].estimate, Some(Estimate::Large));
    assert_eq!(plan.tasks()[1].priority, TaskPriority::High);
    assert_eq!(plan.tasks()[1].depends_on, ["model"]);
    plan.validate(&project(), &cid()).unwrap();
}

#[test]
fn the_draft_of_a_plan_carries_no_agent_path_model_timeout_or_estimate() {
    let draft = plan(&two_tasks()).draft(project());

    assert_eq!(draft.tasks.len(), 2);
    assert!(draft.origin.is_none());
    for task in &draft.tasks {
        assert!(task.assigned_agent_id.is_none());
        assert!(task.paths.is_empty() && task.outputs.is_empty());
        assert!(task.timeout_secs.is_none() && task.model.is_none());
        assert_eq!(task.retry_policy, RetryPolicy::default());
    }
}

/// A planner answer with the reasoning of ADR 0055.
fn structured() -> String {
    json!({
        "title": "Login",
        "spec": {
            "objective": "Users sign in with e-mail.",
            "requirements": ["a login form"],
            "constraints": ["keep the session cookie"],
            "done_criteria": ["the login test passes"],
            "complexity": "medium",
            "ambiguities": ["is SSO needed?"]
        },
        "strategy": "Model first, then the page.",
        "decisions": ["reuse the existing auth service"],
        "risks": ["the cookie name is shared"],
        "tasks": [
            {"key": "model", "title": "Model", "description": "Add the user model.",
             "files": ["src/user.rs"], "acceptance": ["the model has an e-mail"]},
            {"key": "page", "title": "Page", "depends_on": ["model"],
             "files": ["src/login.rs", "src/user.rs"]}
        ]
    })
    .to_string()
}

#[test]
fn a_structured_answer_keeps_its_reasoning_and_gives_each_agent_what_binds_its_task() {
    let plan = plan(&structured());

    let spec = plan.spec().unwrap();
    assert_eq!(spec.complexity, Some(Estimate::Medium));
    assert_eq!(spec.ambiguities, ["is SSO needed?"]);
    assert_eq!(plan.strategy(), "Model first, then the page.");
    assert_eq!(plan.risks(), ["the cookie name is shared"]);
    plan.validate(&project(), &cid()).unwrap();

    let draft = plan.draft(project());
    // The files become the Task's lease; the context is its description.
    assert_eq!(draft.tasks[0].paths, ["src/user.rs"]);
    assert_eq!(draft.tasks[1].paths, ["src/login.rs", "src/user.rs"]);
    assert_eq!(
        draft.tasks[0].description,
        "Add the user model.\n\nAcceptance criteria:\n- the model has an e-mail\n\n\
         Files this task is expected to change (another task writing them waits):\n- src/user.rs\
         \n\nConstraints of the objective:\n- keep the session cookie\n\n\
         Decisions of the plan:\n- reuse the existing auth service"
    );
    assert!(draft.tasks[1].description.starts_with("Files this task"));
}

#[test]
fn a_plan_of_the_older_shape_reads_and_stores_as_it_did() {
    let stored = json!({"title": "Login", "tasks": [{
        "key": "a", "title": "A", "description": "", "type": "implementation",
        "priority": "normal", "depends_on": [], "requirements": [], "estimate": null
    }]});

    let plan: Plan = serde_json::from_value(stored.clone()).unwrap();

    assert!(plan.spec().is_none() && plan.strategy().is_empty());
    assert_eq!(serde_json::to_value(&plan).unwrap(), stored);
    assert_eq!(plan.draft(project()).tasks[0].description, "");
}

#[test]
fn notes_and_files_obey_their_limits() {
    let with = |change: &dyn Fn(&mut Value)| {
        let mut raw: Value = serde_json::from_str(&structured()).unwrap();
        change(&mut raw);
        Plan::parse(&raw.to_string(), &cid()).and_then(|plan| plan.validate(&project(), &cid()))
    };
    let too_many: Vec<String> = (0..=MAX_NOTES).map(|n| format!("risk {n}")).collect();
    let broken = [
        with(&|raw| raw["risks"] = json!(too_many)),
        with(&|raw| raw["decisions"] = json!(["two\nlines"])),
        with(&|raw| raw["spec"]["done_criteria"] = json!(["  "])),
        with(&|raw| raw["tasks"][0]["acceptance"] = json!(["x".repeat(MAX_PLAN_NOTE_CHARS + 1)])),
        with(&|raw| raw["strategy"] = json!("x".repeat(MAX_STRATEGY_CHARS + 1))),
    ];
    for result in broken {
        assert_eq!(code(result), "validation.invalid_proposal");
    }
    // A file is checked as a path: nothing outside the project.
    assert_eq!(
        code(with(&|raw| raw["tasks"][0]["files"] = json!(["../secrets"]))),
        "validation.invalid_objective"
    );
    assert_eq!(
        code(with(&|raw| raw["spec"]["complexity"] = json!("huge"))),
        "validation.invalid_proposal"
    );
    with(&|_| {}).unwrap();
}

#[test]
fn an_answer_that_is_not_exactly_one_known_object_is_refused() {
    let refused = [
        "not json".to_owned(),
        format!("```json\n{}\n```", two_tasks()),
        format!("Here is the plan: {}", two_tasks()),
        format!("{} and more", two_tasks()),
        r#"{"title":"x"}"#.to_owned(),
        r#"{"title":"x","tasks":"none"}"#.to_owned(),
        // The planner may not choose anything but the plan's own fields.
        answer(json!([{"key": "a", "title": "A", "paths": ["src"]}])),
        answer(json!([{"key": "a", "title": "A", "assigned_agent_id": "agent-1"}])),
        answer(json!([{"key": "a", "title": "A", "timeout_secs": 10}])),
        answer(json!([{"key": "a", "title": "A", "model": "opus"}])),
        answer(json!([{"key": "a", "title": "A", "command": "rm -rf /"}])),
        r#"{"title":"x","tasks":[],"permissions":"allow_all"}"#.to_owned(),
        r#"{"title":"x","tasks":[],"allow_commands":["sh"]}"#.to_owned(),
    ];
    for raw in refused {
        assert_eq!(
            code(Plan::parse(&raw, &cid())),
            "planner.invalid_plan",
            "{raw}"
        );
    }
}

#[test]
fn an_answer_larger_than_the_limit_is_refused_before_it_is_parsed() {
    let big =
        answer(json!([{"key": "a", "title": "A", "description": "x".repeat(MAX_PLAN_BYTES)}]));

    assert_eq!(code(Plan::parse(&big, &cid())), "planner.invalid_plan");
}

#[test]
fn a_planner_cannot_choose_where_a_task_writes() {
    let raw = answer(json!([{"key": "a", "title": "A", "requirements": ["workspace_isolation"]}]));

    assert_eq!(code(Plan::parse(&raw, &cid())), "planner.invalid_plan");
    // A person's edit may ask for it: the decision is theirs.
    let input = serde_json::from_str::<PlanInput>(&raw).unwrap();
    Plan::from_input(input, &cid())
        .unwrap()
        .validate(&project(), &cid())
        .unwrap();
}

#[test]
fn unknown_types_priorities_and_estimates_are_refused() {
    for task in [
        json!({"key": "a", "title": "A", "type": "wizardry"}),
        json!({"key": "a", "title": "A", "priority": "urgent"}),
        json!({"key": "a", "title": "A", "estimate": "huge"}),
        json!({"key": "a", "title": "A", "estimate": 3}),
    ] {
        assert!(Plan::parse(&answer(json!([task])), &cid()).is_err());
    }
}

#[test]
fn a_plan_obeys_every_rule_of_creation() {
    let eleven: Vec<Value> = (0..=MAX_TASKS)
        .map(|n| json!({"key": format!("t{n}"), "title": "T"}))
        .collect();
    let cases = [
        (answer(json!([])), "validation.invalid_objective"),
        (answer(Value::Array(eleven)), "validation.invalid_objective"),
        (
            answer(json!([{"key": "a", "title": "A"}, {"key": "a", "title": "B"}])),
            "validation.invalid_objective",
        ),
        (
            answer(json!([{"key": "a", "title": "A", "depends_on": ["ghost"]}])),
            "task.unknown_dependency",
        ),
        (
            answer(json!([
                {"key": "a", "title": "A", "depends_on": ["b"]},
                {"key": "b", "title": "B", "depends_on": ["a"]},
            ])),
            "task.dependency_cycle",
        ),
        (
            answer(json!([{"key": "a", "title": "A", "depends_on": ["a"]}])),
            "task.dependency_cycle",
        ),
        (
            answer(json!([{"key": "a", "title": "A", "requirements": ["root_access"]}])),
            "validation.invalid_objective",
        ),
        (
            answer(json!([{"key": "a", "title": " "}])),
            "validation.invalid_objective",
        ),
    ];
    for (raw, expected) in cases {
        let plan = Plan::parse(&raw, &cid()).unwrap();
        assert_eq!(code(plan.validate(&project(), &cid())), expected, "{raw}");
    }
}

const MAX_TASKS: usize = crate::task::MAX_TASKS_PER_OBJECTIVE;

#[test]
fn proposing_stores_a_pending_first_revision_and_nothing_else() {
    let log = log_with("a");

    let proposal = log.get(&id("a")).unwrap();
    assert_eq!(proposal.state(), ProposalState::Pending);
    assert_eq!(proposal.revision(), 1);
    assert!(proposal.previous().is_none());
    assert!(proposal.resolution().is_none());
    assert_eq!(proposal.goal(), "add a login page");
    assert_eq!(
        proposal.source(),
        &Source::Planner {
            runtime: Some("claude-code".to_owned()),
            model: None
        }
    );
    log.check().unwrap();
}

#[test]
fn an_invalid_plan_is_not_stored() {
    let mut log = ProposalLog::default();
    let cyclic = plan(&answer(json!([
        {"key": "a", "title": "A", "depends_on": ["b"]},
        {"key": "b", "title": "B", "depends_on": ["a"]},
    ])));

    assert_eq!(
        code(log.propose(new("a", cyclic), at(1), &cid())),
        "task.dependency_cycle"
    );
    assert!(log.proposals().is_empty());
}

#[test]
fn only_a_limited_number_of_proposals_may_wait() {
    let mut log = ProposalLog::default();
    for n in 0..MAX_PENDING {
        log.propose(new(&format!("p{n}"), plan(&two_tasks())), at(1), &cid())
            .unwrap();
    }

    assert_eq!(
        code(log.propose(new("extra", plan(&two_tasks())), at(2), &cid())),
        "proposal.too_many_pending"
    );
    // Deciding one makes room.
    log.reject(&id("p0"), None, "user", at(3), &cid()).unwrap();
    log.propose(new("extra", plan(&two_tasks())), at(4), &cid())
        .unwrap();
}

#[test]
fn an_edit_supersedes_its_base_and_starts_a_new_pending_revision() {
    let mut log = log_with("a");
    let edited = plan(&answer(json!([{"key": "only", "title": "Everything"}])));

    let revised = log
        .edit(&id("a"), id("b"), edited.clone(), "user", at(5), &cid())
        .unwrap();

    assert_eq!(revised.proposal_id(), &id("b"));
    assert_eq!(revised.revision(), 2);
    assert_eq!(revised.previous(), Some(&id("a")));
    assert_eq!(revised.source(), &Source::Operator);
    assert_eq!(revised.plan(), &edited);
    assert_eq!(revised.goal(), "add a login page");
    let old = log.get(&id("a")).unwrap();
    assert_eq!(old.state(), ProposalState::Superseded);
    let resolution = old.resolution().unwrap();
    assert_eq!(resolution.replaced_by, Some(id("b")));
    assert_eq!((resolution.by.as_str(), resolution.at), ("user", at(5)));
    // The base's content did not change.
    assert_eq!(old.plan(), &plan(&two_tasks()));
    log.check().unwrap();
}

#[test]
fn two_edits_of_the_same_revision_cannot_both_win() {
    let mut log = log_with("a");
    let one = plan(&answer(json!([{"key": "x", "title": "X"}])));
    let other = plan(&answer(json!([{"key": "y", "title": "Y"}])));

    log.edit(&id("a"), id("b"), one, "user", at(2), &cid())
        .unwrap();
    let error = log
        .edit(&id("a"), id("c"), other, "user", at(3), &cid())
        .expect_err("the base was replaced");

    assert_eq!(error.code(), "proposal.superseded");
    assert!(error.to_string().contains("\"b\""), "{error}");
    assert!(log.get(&id("c")).is_none());
    assert_eq!(log.proposals().len(), 2);
}

#[test]
fn an_invalid_edit_changes_nothing() {
    let mut log = log_with("a");
    let before = log.clone();
    let cyclic = plan(&answer(json!([
        {"key": "a", "title": "A", "depends_on": ["a"]},
    ])));

    assert_eq!(
        code(log.edit(&id("a"), id("b"), cyclic, "user", at(2), &cid())),
        "task.dependency_cycle"
    );
    assert_eq!(log, before);
}

#[test]
fn a_rejection_decides_for_good_and_keeps_who_when_and_why() {
    let mut log = log_with("a");

    let rejected = log
        .reject(&id("a"), Some("  too big  "), "user", at(9), &cid())
        .unwrap();

    assert_eq!(rejected.state(), ProposalState::Rejected);
    let resolution = rejected.resolution().unwrap();
    assert_eq!(resolution.reason.as_deref(), Some("too big"));
    assert_eq!((resolution.by.as_str(), resolution.at), ("user", at(9)));
    assert!(resolution.objective_id.is_none() && resolution.replaced_by.is_none());
    assert_eq!(
        code(log.reject(&id("a"), None, "user", at(10), &cid())),
        "proposal.already_decided"
    );
    assert_eq!(
        code(log.approve(
            &id("a"),
            ObjectiveId::from_string("o1"),
            "user",
            at(10),
            &cid()
        )),
        "proposal.already_decided"
    );
    assert_eq!(
        code(log.edit(
            &id("a"),
            id("b"),
            plan(&two_tasks()),
            "user",
            at(10),
            &cid()
        )),
        "proposal.already_decided"
    );
    log.check().unwrap();
}

#[test]
fn a_blank_reason_is_none_and_a_bad_one_is_refused() {
    let mut log = log_with("a");

    for reason in [
        "x".repeat(MAX_REASON_CHARS + 1),
        "bad\u{7}reason".to_owned(),
    ] {
        assert_eq!(
            code(log.reject(&id("a"), Some(&reason), "user", at(2), &cid())),
            "validation.invalid_proposal"
        );
    }
    assert_eq!(log.get(&id("a")).unwrap().state(), ProposalState::Pending);
    let rejected = log
        .reject(&id("a"), Some("  "), "user", at(3), &cid())
        .unwrap();
    assert_eq!(rejected.resolution().unwrap().reason, None);
}

#[test]
fn an_approval_names_the_objective_and_cannot_repeat() {
    let mut log = log_with("a");

    let approved = log
        .approve(
            &id("a"),
            ObjectiveId::from_string("o1"),
            "user",
            at(7),
            &cid(),
        )
        .unwrap();

    assert_eq!(approved.state(), ProposalState::Approved);
    assert_eq!(
        approved.resolution().unwrap().objective_id,
        Some(ObjectiveId::from_string("o1"))
    );
    let again = log
        .approve(
            &id("a"),
            ObjectiveId::from_string("o2"),
            "user",
            at(8),
            &cid(),
        )
        .expect_err("already approved");
    assert_eq!(again.code(), "proposal.already_decided");
    assert!(again.to_string().contains("\"o1\""), "{again}");
    assert_eq!(
        code(log.edit(&id("a"), id("b"), plan(&two_tasks()), "user", at(8), &cid())),
        "proposal.already_decided"
    );
    log.check().unwrap();
}

#[test]
fn an_unknown_proposal_is_not_found() {
    let mut log = ProposalLog::default();

    assert_eq!(
        code(log.reject(&id("ghost"), None, "user", at(1), &cid())),
        "proposal.not_found"
    );
    assert_eq!(
        code(log.pending_proposal(&id("ghost"), &cid())),
        "proposal.not_found"
    );
}

#[test]
fn a_log_round_trips_and_a_tampered_one_is_caught() {
    let mut log = log_with("a");
    log.edit(&id("a"), id("b"), plan(&two_tasks()), "user", at(2), &cid())
        .unwrap();
    log.approve(
        &id("b"),
        ObjectiveId::from_string("o1"),
        "user",
        at(3),
        &cid(),
    )
    .unwrap();

    let stored = serde_json::to_value(&log).unwrap();
    let reloaded: ProposalLog = serde_json::from_value(stored.clone()).unwrap();
    assert_eq!(reloaded, log);
    reloaded.check().unwrap();

    let mut duplicated = stored.clone();
    duplicated["proposals"][1]["proposal_id"] = json!("a");
    let duplicated: ProposalLog = serde_json::from_value(duplicated).unwrap();
    assert!(duplicated.check().unwrap_err().contains("more than once"));

    let mut unresolved = stored.clone();
    unresolved["proposals"][1]["resolution"] = Value::Null;
    let unresolved: ProposalLog = serde_json::from_value(unresolved).unwrap();
    assert!(unresolved.check().unwrap_err().contains("inconsistent"));

    let mut approved_without_objective = stored.clone();
    approved_without_objective["proposals"][1]["resolution"]
        .as_object_mut()
        .unwrap()
        .remove("objective_id");
    let approved_without_objective: ProposalLog =
        serde_json::from_value(approved_without_objective).unwrap();
    assert!(
        approved_without_objective
            .check()
            .unwrap_err()
            .contains("inconsistent")
    );

    let mut with_unknown_field = stored;
    with_unknown_field["proposals"][0]["plan"]["tasks"][0]["paths"] = json!(["src"]);
    assert!(serde_json::from_value::<ProposalLog>(with_unknown_field).is_err());
}

#[test]
fn old_decided_proposals_are_dropped_and_pending_ones_never() {
    let mut log = ProposalLog::default();
    log.propose(new("waiting", plan(&two_tasks())), at(0), &cid())
        .unwrap();
    for n in 0..MAX_FINISHED_KEPT + 3 {
        let name = format!("d{n}");
        log.propose(new(&name, plan(&two_tasks())), at(1), &cid())
            .unwrap();
        log.reject(&id(&name), None, "user", at(2), &cid()).unwrap();
    }

    assert_eq!(log.prune(), 3);

    assert_eq!(log.proposals().len(), MAX_FINISHED_KEPT + 1);
    assert!(log.get(&id("waiting")).is_some());
    assert!(log.get(&id("d0")).is_none() && log.get(&id("d2")).is_none());
    assert!(log.get(&id("d3")).is_some());
    assert_eq!(log.prune(), 0);
}
