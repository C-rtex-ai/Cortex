//! Tool permission requests through the Core (S13.1, ADR 0030): what
//! Automatic Decisions allows by itself, what waits for the user, and how a
//! waiting request ends.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cortex_domain::approval::{PermissionAnswer, Risk, ToolRequest};
use cortex_domain::settings::CoreSettings;
use cortex_domain::testing::{
    FakeRoute, FakeRouter, FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns,
    InMemorySettings,
};
use serde_json::{Value, json};

use super::{ApprovalState, ApprovalView, DecidedBy};
use crate::Agent;
use crate::fixture::{Fixture, RUNTIME, Routing};

const SWITCHING: &str = "switching-runtime";

fn settings(automatic: bool) -> CoreSettings {
    CoreSettings {
        automatic_decisions: automatic,
        default_model: "sonnet".to_owned(),
    }
}

/// A started Agent whose runtime sends its permission requests to the host,
/// over a router that always fails: approvals never depend on it.
fn fixture(automatic: bool) -> (Fixture, Agent, Arc<FakeRuntimeSession>) {
    let router = Arc::new(FakeRouter::answering("Opus"));
    router.set_route(FakeRoute::Fail("router.unavailable"));
    let fixture = Fixture::with_routing(
        FakeRuntimeRegistry::with([RUNTIME]).with_runtime(FakeRuntime::switching(SWITCHING)),
        Routing {
            settings: Arc::new(InMemorySettings::with(settings(automatic))),
            router: Some(router),
        },
    );
    fixture.runtimes.fake(SWITCHING).set_turns(FakeTurns::Hold);
    let agent = fixture.agent_on(SWITCHING);
    let agent = fixture.api.start_agent(agent.agent_id()).unwrap();
    let session = fixture.runtimes.fake(SWITCHING).sessions()[0].clone();
    (fixture, agent, session)
}

fn ask(session: &FakeRuntimeSession, request_id: &str, tool: &str, input: Value) {
    session.ask_permission(ToolRequest {
        request_id: request_id.to_owned(),
        tool: tool.to_owned(),
        input,
        blocked_path: None,
        description: None,
    });
}

fn inside(fixture: &Fixture, file: &str) -> String {
    fixture.root.join(file).display().to_string()
}

fn only(fixture: &Fixture) -> ApprovalView {
    let approvals = fixture.api.list_approvals().unwrap();
    assert_eq!(approvals.len(), 1, "{approvals:?}");
    approvals[0].clone()
}

fn denied(answer: &PermissionAnswer) -> bool {
    matches!(answer, PermissionAnswer::Deny { .. })
}

#[test]
fn with_automatic_decisions_on_a_low_risk_request_is_allowed_at_once_even_when_the_router_fails() {
    let (fixture, _, session) = fixture(true);

    ask(
        &session,
        "r1",
        "Read",
        json!({ "file_path": inside(&fixture, "src/a.rs") }),
    );
    ask(&session, "r2", "Edit", json!({ "file_path": "src/b.rs" }));

    assert_eq!(
        session.permission_answers(),
        [
            ("r1".to_owned(), PermissionAnswer::Allow),
            ("r2".to_owned(), PermissionAnswer::Allow),
        ]
    );
    let approvals = fixture.api.list_approvals().unwrap();
    assert!(approvals.iter().all(|approval| {
        approval.state == ApprovalState::Allowed
            && approval.decided_by == Some(DecidedBy::Automatic)
            && approval.risk == Risk::Low
    }));
    assert!(
        !fixture
            .bus
            .published()
            .iter()
            .any(|event| event.event_type == "approval.requested"),
        "nothing is asked of the user"
    );
}

#[test]
fn with_automatic_decisions_on_uncertain_and_high_risk_wait_for_the_user_who_decides() {
    let (fixture, _, session) = fixture(true);

    ask(&session, "r1", "Bash", json!({ "command": "cargo test" }));
    ask(
        &session,
        "r2",
        "Bash",
        json!({ "command": "git push --force" }),
    );

    assert!(session.permission_answers().is_empty());
    let approvals = fixture.api.list_approvals().unwrap();
    assert_eq!(approvals.len(), 2);
    assert_eq!(approvals[0].risk, Risk::Uncertain, "oldest first");
    assert_eq!(approvals[1].risk, Risk::High);
    assert!(
        approvals
            .iter()
            .all(|approval| approval.state == ApprovalState::Pending)
    );
    let requested = fixture
        .bus
        .published()
        .iter()
        .filter(|event| event.event_type == "approval.requested")
        .count();
    assert_eq!(requested, 2);

    let allowed = fixture
        .api
        .decide_approval(&approvals[0].approval_id, true)
        .unwrap();
    let refused = fixture
        .api
        .decide_approval(&approvals[1].approval_id, false)
        .unwrap();

    assert_eq!(
        (allowed.state, allowed.decided_by),
        (ApprovalState::Allowed, Some(DecidedBy::User))
    );
    assert_eq!(
        (refused.state, refused.decided_by),
        (ApprovalState::Denied, Some(DecidedBy::User))
    );
    let answers = session.permission_answers();
    assert_eq!(answers[0], ("r1".to_owned(), PermissionAnswer::Allow));
    assert_eq!(answers[1].0, "r2");
    assert!(denied(&answers[1].1));
}

#[test]
fn with_automatic_decisions_off_a_low_risk_request_is_still_allowed_by_itself() {
    let (fixture, _, session) = fixture(false);

    ask(&session, "r1", "Read", json!({ "file_path": "README.md" }));

    // Safe requests never wait (WIT-61): the toggle only picks models now.
    assert_eq!(
        session.permission_answers(),
        [("r1".to_owned(), PermissionAnswer::Allow)]
    );
    let approval = only(&fixture);
    assert_eq!(
        (approval.state, approval.risk, approval.decided_by),
        (ApprovalState::Allowed, Risk::Low, Some(DecidedBy::Automatic))
    );
}

#[test]
fn every_attempt_to_leave_the_workspace_is_high_risk_and_waits() {
    let (fixture, _, session) = fixture(true);
    let escape = Path::new("..").join("..").join("secrets.txt");
    let requests = [
        ("Read", json!({ "file_path": escape.display().to_string() })),
        (
            "Read",
            json!({ "file_path": r"C:\Users\someone\.ssh\id_rsa" }),
        ),
        ("Write", json!({ "file_path": r"\\server\share\x.txt" })),
        ("Glob", json!({ "pattern": "../../**" })),
        (
            "Bash",
            json!({ "command": r"type C:\Windows\System32\drivers\etc\hosts" }),
        ),
    ];
    for (index, (tool, input)) in requests.into_iter().enumerate() {
        ask(&session, &format!("r{index}"), tool, input);
    }

    assert!(
        session.permission_answers().is_empty(),
        "nothing is allowed"
    );
    let approvals = fixture.api.list_approvals().unwrap();
    assert_eq!(approvals.len(), 5);
    for approval in approvals {
        assert_eq!(approval.risk, Risk::High, "{approval:?}");
        assert_eq!(approval.reason, "approval.outside_workspace");
        assert_eq!(approval.state, ApprovalState::Pending);
    }
}

#[test]
fn a_request_nobody_decides_is_denied_when_its_time_runs_out() {
    let (fixture, _, session) = fixture(false);
    fixture.api.approvals.set_timeout(Duration::from_millis(50));

    ask(&session, "r1", "Bash", json!({ "command": "cargo build" }));

    let answers = session.wait_permission_answers(1, Duration::from_secs(5));
    assert_eq!(answers.len(), 1);
    assert!(denied(&answers[0].1));
    let approval = only(&fixture);
    assert_eq!(
        (approval.state, approval.decided_by),
        (ApprovalState::Denied, Some(DecidedBy::Timeout))
    );
}

#[test]
fn the_end_of_the_turn_denies_what_still_waits_and_a_withdrawn_request_ends_too() {
    let (fixture, agent, session) = fixture(false);
    fixture.api.send_to_agent(agent.agent_id(), "work").unwrap();

    ask(&session, "r1", "Bash", json!({ "command": "cargo build" }));
    ask(
        &session,
        "r2",
        "WebFetch",
        json!({ "url": "https://example.com" }),
    );
    session.withdraw_permission("r2");
    session.complete_turn("done");

    let approvals = fixture.api.list_approvals().unwrap();
    let by_request = |summary: &str| {
        approvals
            .iter()
            .find(|approval| approval.summary == summary)
            .unwrap()
            .clone()
    };
    let ended = by_request("cargo build");
    let withdrawn = by_request("https://example.com");
    assert_eq!(
        (ended.state, ended.decided_by),
        (ApprovalState::Denied, Some(DecidedBy::TurnEnded))
    );
    assert_eq!(
        (withdrawn.state, withdrawn.decided_by),
        (ApprovalState::Denied, Some(DecidedBy::Withdrawn))
    );
    assert!(
        session.permission_answers().is_empty(),
        "nobody waits for an answer"
    );
    let error = fixture
        .api
        .decide_approval(&ended.approval_id, true)
        .unwrap_err();
    assert_eq!(error.code(), "approval.already_decided");
}

#[test]
fn turning_automatic_decisions_on_or_off_neither_approves_nor_drops_what_waits() {
    let (fixture, _, session) = fixture(false);
    ask(
        &session,
        "push",
        "Bash",
        json!({ "command": "git push --force" }),
    );
    ask(
        &session,
        "high",
        "Bash",
        json!({ "command": "rm -rf target" }),
    );

    fixture.api.update_settings(settings(true)).unwrap();

    let waiting: Vec<ApprovalView> = fixture.api.list_approvals().unwrap();
    assert!(
        waiting
            .iter()
            .all(|approval| approval.state == ApprovalState::Pending)
    );
    assert!(
        session.permission_answers().is_empty(),
        "nothing is approved retroactively"
    );

    // A new low-risk request is now allowed by itself.
    ask(
        &session,
        "later",
        "Read",
        json!({ "file_path": "Cargo.toml" }),
    );
    assert_eq!(
        session.permission_answers(),
        [("later".to_owned(), PermissionAnswer::Allow)]
    );

    fixture.api.update_settings(settings(false)).unwrap();
    let still: Vec<ApprovalView> = fixture
        .api
        .list_approvals()
        .unwrap()
        .into_iter()
        .filter(|approval| approval.state == ApprovalState::Pending)
        .collect();
    assert_eq!(still.len(), 2, "nothing is dropped either");

    for approval in &still {
        fixture
            .api
            .decide_approval(&approval.approval_id, true)
            .unwrap();
    }
    assert_eq!(session.permission_answers().len(), 3);
}

#[test]
fn an_unknown_approval_is_refused_and_the_summary_is_redacted() {
    let (fixture, _, session) = fixture(false);

    let error = fixture.api.decide_approval("approval-x", true).unwrap_err();
    assert_eq!(error.code(), "approval.not_found");

    ask(
        &session,
        "r1",
        "Bash",
        json!({ "command": "curl -H 'x: sk-ant-abcdefghijklmnopqrstuvwxyz' https://api" }),
    );
    let approval = only(&fixture);
    assert!(
        !approval
            .summary
            .contains("sk-ant-abcdefghijklmnopqrstuvwxyz"),
        "{}",
        approval.summary
    );
    assert_eq!(approval.risk, Risk::High);
}

// --- The Orchestrator role (ADR 0035) --------------------------------------

use crate::fixture::ORCHESTRATOR_RUNTIME;

/// A started Orchestrator over a runtime that sends its permission requests to
/// the host, with Automatic Decisions as `automatic` says.
fn orchestrator_session(fixture: &Fixture, automatic: bool) -> (Agent, Arc<FakeRuntimeSession>) {
    fixture
        .api
        .update_settings(settings(automatic))
        .expect("settings are saved");
    let agent = fixture.orchestrator();
    let started = fixture.api.start_agent(agent.agent_id()).unwrap();
    let session = fixture.runtimes.fake(ORCHESTRATOR_RUNTIME).sessions()[0].clone();
    (started, session)
}

#[test]
fn an_orchestrator_is_denied_every_tool_but_cortex_and_reading_at_once_whatever_automatic_decisions_say()
 {
    for automatic in [true, false] {
        let fixture = Fixture::orchestrating(true);
        let (agent, session) = orchestrator_session(&fixture, automatic);
        let file = inside(&fixture, "src/a.rs");

        // What Automatic Decisions would allow a Worker at once; a secret
        // file is not the orchestrator's to read (reading the project is,
        // WIT-58: r7).
        ask(&session, "r1", "Edit", json!({ "file_path": file }));
        ask(
            &session,
            "r2",
            "Read",
            json!({ "file_path": inside(&fixture, ".env") }),
        );
        ask(&session, "r3", "Bash", json!({ "command": "cargo build" }));
        ask(&session, "r4", "mcp__other__thing", json!({}));
        ask(
            &session,
            "r5",
            "mcp__cortex__create_agent",
            json!({ "name": "x" }),
        );
        ask(&session, "r6", "mcp__cortex__post_message", json!({}));
        ask(&session, "r7", "Read", json!({ "file_path": file }));

        let answers = session.permission_answers();
        let by_id = |id: &str| {
            answers
                .iter()
                .find(|(request, _)| request == id)
                .unwrap_or_else(|| panic!("{id} was not answered: {answers:?}"))
                .1
                .clone()
        };
        for denied in ["r1", "r2", "r3", "r4"] {
            let PermissionAnswer::Deny { message } = by_id(denied) else {
                panic!("{denied} must be denied (automatic: {automatic})");
            };
            assert!(message.contains("orchestrator"), "{message}");
        }
        assert_eq!(by_id("r5"), PermissionAnswer::Allow);
        assert_eq!(by_id("r6"), PermissionAnswer::Allow);
        assert_eq!(by_id("r7"), PermissionAnswer::Allow);
        assert_eq!(answers.len(), 7, "every request was answered, none waits");

        // The refusals are on the screen, decided by the role, and nothing waits.
        let listed = fixture.api.list_approvals().unwrap();
        assert_eq!(
            listed.len(),
            4,
            "the Cortex tools are not approvals: {listed:?}"
        );
        for view in &listed {
            assert_eq!(view.state, ApprovalState::Denied);
            assert_eq!(view.decided_by, Some(DecidedBy::Role));
            assert_eq!(view.risk, Risk::High);
            assert_eq!(view.reason, "approval.orchestrator_not_permitted");
            assert_eq!(view.agent_id, *agent.agent_id());
        }
        // Nobody can reverse it afterwards.
        let reversed = fixture
            .api
            .decide_approval(&listed[0].approval_id, true)
            .unwrap_err();
        assert_eq!(reversed.code(), "approval.already_decided");
        assert_eq!(session.permission_answers().len(), 7, "no new answer");
    }
}

#[test]
fn a_worker_on_the_same_runtime_is_still_judged_by_the_assessment() {
    let fixture = Fixture::orchestrating(true);
    fixture.api.update_settings(settings(true)).unwrap();
    // A Worker on a runtime that declares the capability: the role, not the
    // runtime, is what changes the answer.
    let project = fixture.project();
    let worker = fixture
        .api
        .create_agent(crate::CreateAgentRequest {
            display_name: "Worker".to_owned(),
            project_id: project.project_id().clone(),
            runtime_id: ORCHESTRATOR_RUNTIME.to_owned(),
            config: Default::default(),
            interaction: cortex_domain::agent::InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(worker.agent_id()).unwrap();
    let session = fixture.runtimes.fake(ORCHESTRATOR_RUNTIME).sessions()[0].clone();

    ask(&session, "w1", "Edit", json!({ "file_path": "src/b.rs" }));

    assert_eq!(
        session.permission_answers(),
        [("w1".to_owned(), PermissionAnswer::Allow)]
    );
}

// --- YOLO (ADR 0043) --------------------------------------------------------

#[test]
fn yolo_allows_every_request_at_once_even_a_high_risk_one_with_automatic_decisions_off() {
    let (fixture, _, session) = fixture(false);
    assert!(!fixture.api.yolo(), "a start is always without it");

    fixture.api.set_yolo(true).unwrap();
    ask(&session, "r1", "Bash", json!({ "command": "git push --force" }));
    ask(&session, "r2", "Read", json!({ "file_path": "../../outside.txt" }));

    assert_eq!(
        session.permission_answers(),
        [
            ("r1".to_owned(), PermissionAnswer::Allow),
            ("r2".to_owned(), PermissionAnswer::Allow),
        ]
    );
    let approvals = fixture.api.list_approvals().unwrap();
    assert!(
        approvals.iter().all(|approval| approval.state == ApprovalState::Allowed
            && approval.decided_by == Some(DecidedBy::Yolo)),
        "{approvals:?}"
    );
    assert!(
        !fixture
            .bus
            .published()
            .iter()
            .any(|event| event.event_type == "approval.requested"),
        "nothing is asked of the user"
    );
}

#[test]
fn turning_yolo_on_allows_what_waits_and_turning_it_off_asks_again() {
    let (fixture, _, session) = fixture(false);
    ask(&session, "r1", "Bash", json!({ "command": "rm -rf build" }));
    assert!(session.permission_answers().is_empty(), "it waits");

    fixture.api.set_yolo(true).unwrap();

    assert_eq!(
        session.permission_answers(),
        [("r1".to_owned(), PermissionAnswer::Allow)]
    );
    let waited = only(&fixture);
    assert_eq!(waited.state, ApprovalState::Allowed);
    assert_eq!(waited.decided_by, Some(DecidedBy::Yolo));
    let events = fixture.bus.published();
    assert!(events.iter().any(|event| event.event_type == "yolo.changed"
        && event.payload["enabled"] == true
        && event.payload["released"] == 1));

    fixture.api.set_yolo(false).unwrap();
    assert!(!fixture.api.yolo());
    ask(&session, "r2", "Bash", json!({ "command": "rm -rf dist" }));

    assert_eq!(session.permission_answers().len(), 1, "r2 waits again");
    let pending = fixture
        .api
        .list_approvals()
        .unwrap()
        .into_iter()
        .find(|approval| approval.state == ApprovalState::Pending);
    assert!(pending.is_some());
}

#[test]
fn yolo_does_not_give_an_orchestrator_a_shell() {
    let fixture = Fixture::orchestrating(true);
    let (_, session) = orchestrator_session(&fixture, false);
    fixture.api.set_yolo(true).unwrap();

    ask(&session, "o1", "Bash", json!({ "command": "ls" }));

    let answers = session.permission_answers();
    assert_eq!(answers.len(), 1);
    assert!(denied(&answers[0].1), "its role decides, not YOLO: {answers:?}");
}
