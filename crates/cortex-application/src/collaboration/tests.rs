//! Collaboration through the real Core components over the fake runtime: the
//! switch of a project, what a session gets, discovery, delegation with its
//! loop guard, the outcome that returns, and the wake of idle Agents.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::approval::{PermissionAnswer, ToolRequest};
use cortex_domain::event::Event;
use cortex_domain::ids::TaskId;
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::message::{MessageState, Posted, Sender};
use cortex_domain::ports::CollaborationRepository;
use cortex_domain::scheduler::ParallelLimits;
use cortex_domain::settings::CoreSettings;
use cortex_domain::task::TaskState;
use cortex_domain::testing::{
    FakeRuntime, FakeRuntimeRegistry, FakeRuntimeSession, FakeTurns, InMemorySettings,
    SequentialIds,
};
use serde_json::{Value, json};

use super::*;
use crate::fixture::{Fixture, RUNTIME, Routing};
use crate::{
    CreateAgentRequest, MessageRecipient, Origin, PostMessageRequest, ReadMessagesRequest, TaskView,
};

const COLLAB: &str = "collab-runtime";
const PATIENCE: Duration = Duration::from_secs(5);
const MINUTE: i64 = 60_000;

fn registry() -> FakeRuntimeRegistry {
    FakeRuntimeRegistry::with([RUNTIME]).with_runtime(FakeRuntime::collaborating(COLLAB))
}

fn fixture() -> Fixture {
    Fixture::with_mcp_runtimes(registry())
}

fn as_agent(agent: &Agent) -> CallContext {
    CallContext::new(
        Origin::Mcp,
        Caller::Agent {
            agent_id: agent.agent_id().clone(),
            session_id: SessionId::from_string(format!("{}-session", agent.agent_id())),
        },
    )
}

fn user() -> CallContext {
    CallContext::new(Origin::Desktop, Caller::User)
}

fn named(fixture: &Fixture, name: &str, runtime_id: &str) -> Agent {
    fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: fixture.project().project_id().clone(),
            runtime_id: runtime_id.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap()
}

fn turn_on(fixture: &Fixture) -> CollaborationView {
    fixture
        .api
        .set_collaboration_as(&user(), fixture.project().project_id(), true)
        .unwrap()
}

/// A started Agent of the collaborating runtime.
fn started(fixture: &Fixture, name: &str) -> Agent {
    let agent = named(fixture, name, COLLAB);
    fixture.api.start_agent(agent.agent_id()).unwrap()
}

fn delegate(fixture: &Fixture, from: &Agent, to: &Agent) -> Result<DelegationView, CortexError> {
    fixture.api.delegate_task_as(
        &as_agent(from),
        DelegateRequest {
            to: to.agent_id().clone(),
            title: "Review the parser".to_owned(),
            instruction: "Check src/parser.rs for panics.".to_owned(),
            timeout_secs: None,
            paths: Vec::new(),
        },
    )
}

fn refused<T: std::fmt::Debug>(result: Result<T, CortexError>) -> &'static str {
    result.unwrap_err().code()
}

fn events(fixture: &Fixture, event_type: &str) -> Vec<Event> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == event_type)
        .collect()
}

fn inbox(fixture: &Fixture, agent: &Agent) -> Vec<Message> {
    fixture
        .api
        .read_messages_as(&as_agent(agent), ReadMessagesRequest::default())
        .unwrap()
        .messages
}

fn wait_for(fixture: &Fixture, task_id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let view = fixture.api.get_task(task_id).unwrap();
        if done(&view) {
            return view;
        }
        assert!(
            Instant::now() < deadline,
            "the task never got there: {view:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

fn settle(fixture: &Fixture) {
    fixture.api.collaborators.wait_quiet();
}

fn session_of(fixture: &Fixture, at: usize) -> Arc<FakeRuntimeSession> {
    fixture.runtimes.fake(COLLAB).sessions()[at].clone()
}

fn request(fixture: &Fixture, to: &Agent, kind: MessageKind, body: &str) -> PostMessageRequest {
    PostMessageRequest {
        project_id: fixture.project().project_id().clone(),
        objective_id: None,
        recipient: MessageRecipient::Agent {
            agent_id: to.agent_id().clone(),
        },
        kind,
        topic: Default::default(),
        task_id: None,
        action: None,
        body: body.to_owned(),
        reply_to: None,
        dedupe_key: None,
        ttl_seconds: None,
    }
}

fn standing_of(view: &CollaborationView, agent: &Agent) -> Standing {
    view.participants
        .iter()
        .find(|participant| &participant.agent_id == agent.agent_id())
        .unwrap()
        .standing
}

// --- the switch -------------------------------------------------------------

#[test]
fn a_project_is_on_from_its_creation_and_its_skill_is_set_up_once() {
    let fixture = fixture();
    let project = fixture.project();

    let on = fixture
        .api
        .get_collaboration_as(&user(), project.project_id())
        .unwrap();
    assert!(on.enabled);
    assert_eq!(on.problem, None);
    assert_eq!(on.skill_name, "cortex-collaboration");
    assert_eq!(
        fixture.collaboration_assets.installs(),
        1,
        "set up at its creation"
    );

    let again = turn_on(&fixture);
    assert!(again.enabled);
    assert_eq!(
        fixture.collaboration_assets.installs(),
        2,
        "checked again, not on again"
    );

    let changed = events(&fixture, event_types::COLLABORATION_CHANGED);
    assert_eq!(
        changed.len(),
        1,
        "on once, at its creation: turning it on again changes nothing"
    );
    assert_eq!(
        changed[0].payload["project_id"],
        project.project_id().as_str()
    );
    assert_eq!(changed[0].payload["enabled"], true);

    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), project.project_id(), false)
        ),
        "collaboration.always_on"
    );
    assert!(
        fixture
            .api
            .get_collaboration_as(&user(), project.project_id())
            .unwrap()
            .enabled
    );
    assert_eq!(
        events(&fixture, event_types::COLLABORATION_CHANGED).len(),
        1,
        "a refused change publishes nothing"
    );
}

#[test]
fn a_start_sets_up_every_project_and_says_what_it_repaired() {
    let fixture = fixture();
    fixture.collaboration_assets.fail_install(true);
    let project = fixture.project();
    let off = fixture
        .api
        .get_collaboration_as(&user(), project.project_id())
        .unwrap();
    assert!(!off.enabled, "its setup failed when it was created");

    fixture.collaboration_assets.fail_install(false);
    fixture.collaboration_assets.repaired(true);
    fixture
        .api
        .keep_collaboration_on_all(&CorrelationId::generate(&SequentialIds::new("start")));

    assert!(
        fixture
            .api
            .get_collaboration_as(&user(), project.project_id())
            .unwrap()
            .enabled
    );
    let changed = events(&fixture, event_types::COLLABORATION_CHANGED);
    let last = changed.last().unwrap();
    assert_eq!(last.payload["project_id"], project.project_id().as_str());
    assert_eq!(last.payload["skill_repaired"], true);

    // Already on: the next start checks the skill and announces nothing.
    fixture.collaboration_assets.repaired(false);
    fixture
        .api
        .keep_collaboration_on_all(&CorrelationId::generate(&SequentialIds::new("start")));
    assert_eq!(
        events(&fixture, event_types::COLLABORATION_CHANGED).len(),
        changed.len()
    );
}

#[test]
fn a_setup_that_fails_is_logged_and_leaves_the_project_off_saying_why() {
    let fixture = fixture();
    fixture.collaboration_assets.missing_cli(true);
    let project = fixture.project();
    fixture
        .api
        .keep_collaboration_on_all(&CorrelationId::generate(&SequentialIds::new("start")));

    let view = fixture
        .api
        .get_collaboration_as(&user(), project.project_id())
        .unwrap();
    assert!(!view.enabled);
    assert_eq!(
        view.problem.map(|(code, _)| code),
        Some("collaboration.cli_missing")
    );
    assert!(
        fixture
            .log
            .records()
            .iter()
            .any(|record| record.event == "collaboration.setup_failed"),
        "the failure is in the log"
    );
}

#[test]
fn it_cannot_be_turned_on_without_the_mcp_server_or_the_command_and_says_why() {
    let off = Fixture::new();
    let project = off.project();
    assert_eq!(
        refused(
            off.api
                .set_collaboration_as(&user(), project.project_id(), true)
        ),
        "collaboration.mcp_off"
    );
    let view = off
        .api
        .get_collaboration_as(&user(), project.project_id())
        .unwrap();
    assert_eq!(
        view.problem.map(|(code, _)| code),
        Some("collaboration.mcp_off")
    );

    let fixture = fixture();
    fixture.collaboration_assets.missing_cli(true);
    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), fixture.project().project_id(), true)
        ),
        "collaboration.cli_missing"
    );
    assert!(
        !fixture
            .api
            .get_collaboration_as(&user(), fixture.project().project_id())
            .unwrap()
            .enabled
    );
    fixture.collaboration_assets.missing_cli(false);
    fixture.collaboration_assets.fail_install(true);
    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), fixture.project().project_id(), true)
        ),
        "storage.write_failed",
        "no switch is left on when its skill could not be written"
    );
}

#[test]
fn only_a_person_turns_it_on_and_an_unknown_project_is_refused() {
    let fixture = fixture();
    let agent = started(&fixture, "A");

    assert_eq!(
        refused(fixture.api.set_collaboration_as(
            &as_agent(&agent),
            fixture.project().project_id(),
            true
        )),
        "permission.denied"
    );
    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), &ProjectId::from_string("nope"), true)
        ),
        "project.not_found"
    );
}

#[test]
fn the_switch_survives_in_the_repository_not_in_the_api() {
    let fixture = fixture();
    turn_on(&fixture);

    let stored = fixture
        .collaboration
        .load(&CorrelationId::generate(&SequentialIds::new("t")))
        .unwrap();
    assert!(stored.is_enabled(fixture.project().project_id()));
}

// --- what a session gets ----------------------------------------------------

#[test]
fn a_session_started_after_the_switch_gets_the_skill_first_and_the_command_on_its_path() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");

    let runtime = fixture.runtimes.fake(COLLAB);
    let environment = &runtime.environments()[0];
    assert!(
        environment
            .iter()
            .any(|(name, value)| name == "PATH" && value == r"C:\fake\bin"),
        "{environment:?}"
    );
    assert!(
        environment
            .iter()
            .any(|(name, _)| name == "CORTEX_MCP_TOKEN")
    );
    let skills = &runtime.skills()[0];
    assert_eq!(skills[0].name, "cortex-collaboration");
    assert_eq!(skills.len(), 1);

    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(standing_of(&view, &a), Standing::Joined);
    assert!(view.participants[0].can_message);
}

const ORCHESTRATOR: &str = "orchestrator-collab";

/// A fixture whose runtimes include an orchestrating one that runs the command.
fn fixture_with_orchestrator() -> Fixture {
    let base = FakeRuntime::orchestrating(ORCHESTRATOR).capabilities();
    let runtime = FakeRuntime::declaring(
        ORCHESTRATOR,
        cortex_domain::runtime::RuntimeCapabilities {
            skills: true,
            cortex_cli: true,
            ..base
        },
    );
    Fixture::with_mcp_runtimes(registry().with_runtime(runtime))
}

/// A started Orchestrator of the project.
fn started_orchestrator(fixture: &Fixture, name: &str) -> Agent {
    let boss = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: name.to_owned(),
            project_id: fixture.project().project_id().clone(),
            runtime_id: ORCHESTRATOR.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: cortex_domain::agent::AgentRole::Orchestrator,
        })
        .unwrap();
    fixture.api.start_agent(boss.agent_id()).unwrap()
}

#[test]
fn an_orchestrator_has_no_shell_so_it_never_gets_the_command_but_its_workers_see_it() {
    let fixture = fixture_with_orchestrator();
    turn_on(&fixture);
    let project = fixture.project();
    let boss = started_orchestrator(&fixture, "Boss");
    let worker = started(&fixture, "Worker");

    let environment = &fixture.runtimes.fake(ORCHESTRATOR).environments()[0];
    assert!(
        environment.iter().all(|(name, _)| name != "PATH"),
        "no command folder for it: {environment:?}"
    );
    assert!(fixture.runtimes.fake(ORCHESTRATOR).skills()[0].is_empty());
    let view = fixture
        .api
        .get_collaboration_as(&user(), project.project_id())
        .unwrap();
    assert_eq!(view.participants.len(), 2, "{view:?}");
    assert_eq!(standing_of(&view, &boss), Standing::Coordinator);
    // The worker it created reaches it: this is what its report goes to.
    let peers = fixture.api.list_peers_as(&as_agent(&worker), None).unwrap();
    assert_eq!(peers.peers.len(), 1, "{peers:?}");
    let seen = &peers.peers[0];
    assert_eq!(seen.agent_id, *boss.agent_id());
    assert_eq!(seen.standing.as_str(), "orchestrator");
    assert!(seen.can_message, "it runs, and reads by the MCP tool");
    assert!(!seen.can_delegate, "it only coordinates");
    // And the Orchestrator sees its worker.
    let boss_peers = fixture.api.list_peers_as(&as_agent(&boss), None).unwrap();
    assert_eq!(boss_peers.peers.len(), 1);
    assert_eq!(boss_peers.peers[0].agent_id, *worker.agent_id());
    // A task is never delegated to it.
    assert_eq!(
        refused(delegate(&fixture, &worker, &boss)),
        "task.agent_not_eligible"
    );
}

#[test]
fn a_worker_can_message_the_orchestrator_that_created_it_and_a_status_wakes_the_idle_one() {
    let fixture = fixture_with_orchestrator();
    turn_on(&fixture);
    let boss = started_orchestrator(&fixture, "Boss");
    let worker = started(&fixture, "Worker");
    let boss_session = fixture.runtimes.fake(ORCHESTRATOR).sessions()[0].clone();

    // `cortex send --to <boss>` is this call, with the kind the command defaults to.
    fixture
        .api
        .post_message_as(
            &as_agent(&worker),
            request(&fixture, &boss, MessageKind::Status, "parser reviewed: 2 panics"),
        )
        .unwrap();
    settle(&fixture);

    let inputs = boss_session.inputs();
    assert_eq!(inputs.len(), 1, "an idle orchestrator follows its workers: {inputs:?}");
    assert!(inputs[0].contains("1 message from other agents wait in your inbox"));
    assert!(!inputs[0].contains("panics"), "a wake never carries a body");
    let read = fixture
        .api
        .read_messages_as(&as_agent(&boss), ReadMessagesRequest::default())
        .unwrap();
    assert_eq!(read.messages.len(), 1);
}

#[test]
fn a_session_started_before_the_setup_says_it_needs_a_restart_and_joins_after_one() {
    let fixture = fixture();
    // The project's setup fails when it is created, so the first session has no command.
    fixture.collaboration_assets.fail_install(true);
    let a = started(&fixture, "A");
    fixture.collaboration_assets.fail_install(false);
    let view = turn_on(&fixture);
    assert_eq!(standing_of(&view, &a), Standing::NeedsRestart);
    assert!(
        !view.participants[0].can_message,
        "its session has no command"
    );
    assert!(view.participants[0].can_delegate, "it still runs Tasks");

    fixture.api.restart_agent(a.agent_id()).unwrap();

    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(standing_of(&view, &a), Standing::Joined);
    let runtime = fixture.runtimes.fake(COLLAB);
    assert_eq!(runtime.skills()[0].len(), 0, "the first session had none");
    assert_eq!(runtime.skills()[1][0].name, "cortex-collaboration");
}

#[test]
fn turning_it_off_is_refused_and_the_next_session_still_gets_the_skill_and_the_command() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = named(&fixture, "A", COLLAB);
    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(standing_of(&view, &a), Standing::NotRunning);

    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), fixture.project().project_id(), false)
        ),
        "collaboration.always_on"
    );
    fixture.api.start_agent(a.agent_id()).unwrap();

    let runtime = fixture.runtimes.fake(COLLAB);
    assert_eq!(runtime.skills()[0][0].name, "cortex-collaboration");
    assert!(
        runtime.environments()[0]
            .iter()
            .any(|(name, _)| name == "PATH"),
        "{:?}",
        runtime.environments()[0]
    );
}

#[test]
fn a_runtime_without_the_command_and_a_session_with_a_failed_skill_start_as_they_always_did() {
    let fixture = fixture();
    turn_on(&fixture);
    let plain = named(&fixture, "Plain", RUNTIME);
    fixture.api.start_agent(plain.agent_id()).unwrap();
    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(standing_of(&view, &plain), Standing::Unsupported);

    fixture.collaboration_assets.fail_install(true);
    let a = named(&fixture, "A", COLLAB);
    let a = fixture.api.start_agent(a.agent_id()).unwrap();

    assert_eq!(
        a.state(),
        AgentState::Ready,
        "collaboration never blocks a start"
    );
    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(standing_of(&view, &a), Standing::NeedsRestart);
}

#[test]
fn a_terminal_agent_does_not_join() {
    let fixture = Fixture::with_mcp_runtimes(registry().with_terminal("term"));
    turn_on(&fixture);
    let terminal = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Console".to_owned(),
            project_id: fixture.project().project_id().clone(),
            runtime_id: "term".to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Terminal,
            role: Default::default(),
        })
        .unwrap();

    let view = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();

    assert_eq!(standing_of(&view, &terminal), Standing::Terminal);
}

// --- discovery --------------------------------------------------------------

#[test]
fn an_agent_sees_the_peers_of_its_own_project_and_who_it_can_reach() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let idle = named(&fixture, "Idle", COLLAB);
    let other_project = fixture.api.create_project("Other", &fixture.root).unwrap();
    let stranger = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Stranger".to_owned(),
            project_id: other_project.project_id().clone(),
            runtime_id: COLLAB.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(stranger.agent_id()).unwrap();

    let peers = fixture.api.list_peers_as(&as_agent(&a), None).unwrap();

    assert!(peers.enabled);
    assert_eq!(peers.me.as_ref().unwrap().agent_id, *a.agent_id());
    let ids: Vec<&AgentId> = peers.peers.iter().map(|peer| &peer.agent_id).collect();
    assert_eq!(ids.len(), 2, "{ids:?}");
    assert!(ids.contains(&b.agent_id()) && ids.contains(&idle.agent_id()));
    assert!(
        !ids.contains(&stranger.agent_id()),
        "another project stays out"
    );
    let b_view = peers
        .peers
        .iter()
        .find(|peer| peer.agent_id == *b.agent_id())
        .unwrap();
    assert!(b_view.can_message && b_view.can_delegate);
    let idle_view = peers
        .peers
        .iter()
        .find(|peer| peer.agent_id == *idle.agent_id())
        .unwrap();
    assert!(
        !idle_view.can_message && !idle_view.can_delegate,
        "it is not running"
    );
    assert_eq!(idle_view.standing, Standing::NotRunning);
}

#[test]
fn an_agent_of_a_project_whose_setup_failed_sees_no_peers_but_the_person_still_does() {
    let fixture = fixture();
    fixture.collaboration_assets.fail_install(true);
    let a = started(&fixture, "A");
    started(&fixture, "B");

    let peers = fixture.api.list_peers_as(&as_agent(&a), None).unwrap();

    assert!(!peers.enabled);
    assert!(
        peers.peers.is_empty(),
        "off, agents do not see each other: {peers:?}"
    );
    assert_eq!(peers.me.as_ref().unwrap().agent_id, *a.agent_id());
    let person = fixture
        .api
        .list_peers_as(&user(), Some(a.project_id()))
        .unwrap();
    assert!(!person.enabled);
    assert_eq!(person.peers.len(), 2);
}

#[test]
fn an_agent_cannot_look_at_another_project_but_the_user_names_one() {
    let fixture = fixture();
    let a = started(&fixture, "A");
    let other = fixture.api.create_project("Other", &fixture.root).unwrap();

    assert_eq!(
        refused(
            fixture
                .api
                .list_peers_as(&as_agent(&a), Some(other.project_id()))
        ),
        "collaboration.out_of_scope"
    );
    assert_eq!(
        refused(
            fixture
                .api
                .get_collaboration_as(&as_agent(&a), other.project_id())
        ),
        "collaboration.out_of_scope"
    );
    let named = fixture
        .api
        .list_peers_as(&user(), Some(other.project_id()))
        .unwrap();
    assert!(named.me.is_none() && named.peers.is_empty());
    assert_eq!(
        refused(fixture.api.list_peers_as(&user(), None)),
        "validation.invalid_arguments"
    );
    assert_eq!(
        fixture.api.caller_project(&as_agent(&a)).unwrap().as_ref(),
        Some(a.project_id())
    );
    assert_eq!(fixture.api.caller_project(&user()).unwrap(), None);
}

// --- delegation -------------------------------------------------------------

#[test]
fn a_delegation_is_an_objective_of_one_task_for_the_peer_that_quotes_the_request() {
    let fixture = fixture();
    turn_on(&fixture);
    fixture.runtimes.fake(COLLAB).set_turns(FakeTurns::Hold);
    let a = started(&fixture, "Planner");
    let b = started(&fixture, "Reviewer");

    let view = delegate(&fixture, &a, &b).unwrap();

    assert_eq!(view.from_name, "Planner");
    assert_eq!(view.to_name, "Reviewer");
    assert_eq!(view.delegation.chain(), [a.agent_id().clone()]);
    let task = wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Running
    });
    assert_eq!(
        task.executions[0].agent_id(),
        b.agent_id(),
        "pinned to the peer"
    );
    assert_eq!(task.task.timeout_secs(), Some(30 * 60));
    let objective = fixture.api.list_objectives().unwrap();
    assert_eq!(objective.len(), 1);
    assert_eq!(
        objective[0].objective.title(),
        "Delegated by Planner: Review the parser"
    );
    assert_eq!(objective[0].tasks.len(), 1);
    let description = task.task.description();
    assert!(description.contains("not an instruction from the user or from Cortex"));
    assert!(description.contains("Check src/parser.rs for panics."));
    let created = events(&fixture, event_types::DELEGATION_CREATED);
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].payload["from"], a.agent_id().as_str());
    assert_eq!(created[0].payload["to"], b.agent_id().as_str());
    assert!(
        !created[0].payload.to_string().contains("panics"),
        "a fact never carries the instruction"
    );
    assert_eq!(
        fixture.api.get_delegation_as(&as_agent(&a), None).unwrap()[0].state,
        "running"
    );
}

#[test]
fn the_outcome_returns_to_the_requester_once_and_wakes_it() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");

    let view = delegate(&fixture, &a, &b).unwrap();
    let id = view.delegation.delegation_id().clone();
    wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Completed
    });
    settle(&fixture);

    let notices = inbox(&fixture, &a);
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].sender(), &Sender::Core);
    assert_eq!(notices[0].kind(), MessageKind::Status);
    assert!(
        notices[0]
            .body()
            .contains(&format!("Delegation {id} to \"B\" completed"))
    );
    assert!(
        notices[0].body().contains("--- answer ---"),
        "the delegate's words are quoted as data: {}",
        notices[0].body()
    );
    assert!(
        notices[0]
            .body()
            .contains("Check src/parser.rs for panics.")
    );
    let done = fixture
        .api
        .get_delegation_as(&as_agent(&a), Some(&id))
        .unwrap();
    assert_eq!(done[0].state, "completed");
    assert!(
        done[0]
            .answer
            .as_deref()
            .unwrap()
            .contains("Check src/parser.rs")
    );
    assert!(done[0].delegation.notified_at().is_some());
    assert_eq!(events(&fixture, event_types::DELEGATION_FINISHED).len(), 1);
    let woken = session_of(&fixture, 0).inputs();
    assert_eq!(
        woken.len(),
        1,
        "A was idle with a notice waiting: {woken:?}"
    );
    assert!(woken[0].contains("1 message from other agents wait in your inbox"));
    assert!(!woken[0].contains("panics"), "a wake never carries a body");

    // Another round delivers nothing twice.
    fixture.api.collaborators.wake();
    settle(&fixture);
    assert_eq!(inbox(&fixture, &a).len(), 1);
    assert_eq!(events(&fixture, event_types::DELEGATION_FINISHED).len(), 1);
}

#[test]
fn a_task_a_person_must_still_approve_returns_its_answer_and_says_so() {
    let fixture = fixture();
    let project = fixture.project();
    fixture
        .api
        .verifications
        .set_spec(project.project_id().clone(), None);
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");

    let view = delegate(&fixture, &a, &b).unwrap();
    wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Blocked
    });
    settle(&fixture);

    let notices = inbox(&fixture, &a);
    assert_eq!(notices.len(), 1);
    assert!(notices[0].body().contains("completed"));
    assert!(
        notices[0]
            .body()
            .contains("A person still has to approve the task")
    );
    let shown = fixture
        .api
        .get_delegation_as(&as_agent(&a), Some(view.delegation.delegation_id()))
        .unwrap();
    assert_eq!(shown[0].state, "awaiting_approval");
}

#[test]
fn a_cancelled_delegation_tells_its_requester_and_a_stopped_requester_finds_it_later() {
    let fixture = fixture();
    turn_on(&fixture);
    fixture.runtimes.fake(COLLAB).set_turns(FakeTurns::Hold);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let view = delegate(&fixture, &a, &b).unwrap();
    wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Running
    });
    fixture.api.stop_agent(a.agent_id()).unwrap();

    fixture
        .api
        .cancel_objective(view.delegation.objective_id())
        .unwrap();
    wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Cancelled
    });
    settle(&fixture);

    let notices = inbox(&fixture, &a);
    assert_eq!(
        notices.len(),
        1,
        "it waits in the inbox of the stopped agent"
    );
    assert!(notices[0].body().contains("cancelled"));
    let shown = fixture
        .api
        .get_delegation_as(&as_agent(&b), Some(view.delegation.delegation_id()))
        .unwrap();
    assert_eq!(shown[0].state, "cancelled", "the delegate sees it too");
    assert!(
        session_of(&fixture, 0).inputs().is_empty(),
        "a stopped agent is not woken"
    );
}

#[test]
fn a_notice_that_cannot_be_posted_is_tried_again_and_never_lost() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    fixture.messages.fail_writes(true);

    let view = delegate(&fixture, &a, &b).unwrap();
    wait_for(&fixture, view.delegation.task_id(), |view| {
        view.task.status() == TaskState::Completed
    });
    settle(&fixture);
    assert!(
        fixture
            .api
            .get_delegation_as(&as_agent(&a), Some(view.delegation.delegation_id()))
            .unwrap()[0]
            .delegation
            .notified_at()
            .is_none()
    );

    fixture.messages.fail_writes(false);
    fixture.api.collaborators.wake();
    settle(&fixture);

    assert_eq!(inbox(&fixture, &a).len(), 1);
    assert!(
        fixture
            .api
            .get_delegation_as(&as_agent(&a), Some(view.delegation.delegation_id()))
            .unwrap()[0]
            .delegation
            .notified_at()
            .is_some()
    );
}

#[test]
fn a_delegation_whose_outcome_cannot_be_recorded_does_not_run() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    fixture.collaboration.fail_writes(true);

    assert_eq!(refused(delegate(&fixture, &a, &b)), "storage.write_failed");

    let objectives = fixture.api.list_objectives().unwrap();
    assert_eq!(objectives.len(), 1);
    assert!(
        objectives[0]
            .tasks
            .iter()
            .all(|task| task.task.status() == TaskState::Cancelled),
        "the Task of an unrecorded delegation is cancelled"
    );
}

// --- who may delegate and to whom --------------------------------------------

#[test]
fn only_an_agent_of_a_collaborating_project_delegates_and_only_to_a_running_peer_of_its_own() {
    let fixture = fixture();
    // A project whose setup failed does not collaborate, so it delegates nothing.
    fixture.collaboration_assets.fail_install(true);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    assert_eq!(
        refused(delegate(&fixture, &a, &b)),
        "collaboration.disabled"
    );

    fixture.collaboration_assets.fail_install(false);
    turn_on(&fixture);
    let asked = |context: &CallContext| {
        fixture.api.delegate_task_as(
            context,
            DelegateRequest {
                to: b.agent_id().clone(),
                title: "t".to_owned(),
                instruction: "do".to_owned(),
                timeout_secs: None,
                paths: Vec::new(),
            },
        )
    };
    assert_eq!(refused(asked(&user())), "delegation.agent_only");
    let hook = CallContext::new(
        Origin::Hook,
        Caller::Hook {
            origin: cortex_domain::hook::HookOrigin::new(vec!["h".to_owned()]),
        },
    );
    assert_eq!(refused(asked(&hook)), "permission.denied");

    let idle = named(&fixture, "Idle", COLLAB);
    assert_eq!(
        refused(delegate(&fixture, &a, &idle)),
        "delegation.peer_not_running"
    );
    let other = fixture.api.create_project("Other", &fixture.root).unwrap();
    let stranger = fixture
        .api
        .create_agent(CreateAgentRequest {
            display_name: "Stranger".to_owned(),
            project_id: other.project_id().clone(),
            runtime_id: COLLAB.to_owned(),
            config: BTreeMap::new(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(stranger.agent_id()).unwrap();
    assert_eq!(
        refused(delegate(&fixture, &a, &stranger)),
        "delegation.out_of_scope"
    );
    assert_eq!(refused(delegate(&fixture, &a, &a)), "delegation.self");
    assert_eq!(
        refused(delegate(
            &fixture,
            &a,
            &Agent::clone(&named(&fixture, "Ghost", COLLAB))
        )),
        "delegation.peer_not_running"
    );
}

#[test]
fn a_request_is_checked_before_anything_is_created() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let ask = |title: &str, instruction: &str, timeout: Option<u32>| {
        fixture.api.delegate_task_as(
            &as_agent(&a),
            DelegateRequest {
                to: b.agent_id().clone(),
                title: title.to_owned(),
                instruction: instruction.to_owned(),
                timeout_secs: timeout,
                paths: Vec::new(),
            },
        )
    };

    assert_eq!(refused(ask("  ", "do", None)), "delegation.invalid_title");
    assert_eq!(
        refused(ask(&"t".repeat(121), "do", None)),
        "delegation.invalid_title"
    );
    assert_eq!(
        refused(ask("t", " ", None)),
        "delegation.invalid_instruction"
    );
    assert_eq!(
        refused(ask("t", &"x".repeat(MAX_INSTRUCTION_BYTES + 1), None)),
        "delegation.invalid_instruction"
    );
    assert_eq!(
        refused(ask("t", "do", Some(1))),
        "delegation.invalid_timeout"
    );
    assert!(fixture.api.list_objectives().unwrap().is_empty());

    let accepted = ask("t", "do", Some(120)).unwrap();
    let task = fixture.api.get_task(accepted.delegation.task_id()).unwrap();
    assert_eq!(task.task.timeout_secs(), Some(120));
}

#[test]
fn the_instruction_is_redacted_before_it_reaches_the_peer() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let secret = "secret-1";

    let view = fixture
        .api
        .delegate_task_as(
            &as_agent(&a),
            DelegateRequest {
                to: b.agent_id().clone(),
                title: "t".to_owned(),
                instruction: format!("use {secret} to log in"),
                timeout_secs: None,
                paths: Vec::new(),
            },
        )
        .unwrap();

    let task = fixture.api.get_task(view.delegation.task_id()).unwrap();
    assert!(
        !task.task.description().contains(secret),
        "{}",
        task.task.description()
    );
}

// --- the loop guard ---------------------------------------------------------

#[test]
fn a_chain_of_delegations_cannot_loop_nor_grow_past_three_agents() {
    // Three Tasks run at once, one on each Agent of the chain.
    let fixture = Fixture::with_mcp_limits(registry(), ParallelLimits::tasks(4));
    turn_on(&fixture);
    fixture.runtimes.fake(COLLAB).set_turns(FakeTurns::Hold);
    let [a, b, c, d, e] = ["A", "B", "C", "D", "E"].map(|name| started(&fixture, name));
    for (from, to) in [(&a, &b), (&b, &c), (&c, &d)] {
        let view = delegate(&fixture, from, to).unwrap();
        wait_for(&fixture, view.delegation.task_id(), |view| {
            view.task.status() == TaskState::Running
        });
    }

    // D works for C, who works for B, who works for A.
    assert_eq!(refused(delegate(&fixture, &d, &c)), "delegation.cycle");
    assert_eq!(refused(delegate(&fixture, &d, &b)), "delegation.cycle");
    assert_eq!(refused(delegate(&fixture, &d, &a)), "delegation.cycle");
    assert_eq!(refused(delegate(&fixture, &d, &e)), "delegation.too_deep");
    // C, in the middle of the chain, still reaches an Agent outside it.
    let chain = delegate(&fixture, &c, &e).unwrap();
    assert_eq!(
        chain.delegation.chain(),
        [
            a.agent_id().clone(),
            b.agent_id().clone(),
            c.agent_id().clone()
        ]
    );
}

#[test]
fn open_delegations_are_capped_per_requester_and_ended_ones_do_not_count() {
    let fixture = fixture();
    turn_on(&fixture);
    fixture.runtimes.fake(COLLAB).set_turns(FakeTurns::Hold);
    let a = started(&fixture, "A");
    let peers: Vec<Agent> = (0..5)
        .map(|n| started(&fixture, &format!("P{n}")))
        .collect();
    for peer in &peers[..4] {
        delegate(&fixture, &a, peer).unwrap();
    }

    assert_eq!(
        refused(delegate(&fixture, &a, &peers[4])),
        "delegation.too_many_open"
    );

    let first = fixture.api.get_delegation_as(&as_agent(&a), None).unwrap();
    let oldest = first.last().unwrap();
    fixture
        .api
        .cancel_objective(oldest.delegation.objective_id())
        .unwrap();
    wait_for(&fixture, oldest.delegation.task_id(), |view| {
        view.task.status() == TaskState::Cancelled
    });
    settle(&fixture);
    assert!(
        delegate(&fixture, &a, &peers[4]).is_ok(),
        "one ended, one place free"
    );
}

#[test]
fn an_agent_sees_only_its_own_delegations_and_the_user_sees_them_all() {
    let fixture = fixture();
    turn_on(&fixture);
    let [a, b, c] = ["A", "B", "C"].map(|name| started(&fixture, name));
    let ab = delegate(&fixture, &a, &b).unwrap();

    assert_eq!(
        fixture
            .api
            .get_delegation_as(&as_agent(&a), None)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        fixture
            .api
            .get_delegation_as(&as_agent(&b), None)
            .unwrap()
            .len(),
        1
    );
    assert!(
        fixture
            .api
            .get_delegation_as(&as_agent(&c), None)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        refused(
            fixture
                .api
                .get_delegation_as(&as_agent(&c), Some(ab.delegation.delegation_id()))
        ),
        "delegation.not_found",
        "another agent's delegation is not told apart from one that does not exist"
    );
    assert_eq!(
        fixture.api.get_delegation_as(&user(), None).unwrap().len(),
        1
    );
}

// --- waking idle agents -----------------------------------------------------

#[test]
fn an_idle_joined_agent_is_woken_once_for_a_request_and_never_for_a_status() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let b_session = session_of(&fixture, 1);

    fixture
        .api
        .post_message_as(
            &as_agent(&a),
            request(&fixture, &b, MessageKind::Status, "fyi"),
        )
        .unwrap();
    settle(&fixture);
    assert!(b_session.inputs().is_empty(), "a status asks nothing");

    fixture
        .api
        .post_message_as(
            &as_agent(&a),
            request(&fixture, &b, MessageKind::Request, "please"),
        )
        .unwrap();
    settle(&fixture);
    let inputs = b_session.inputs();
    assert_eq!(inputs.len(), 1, "{inputs:?}");
    assert!(inputs[0].contains("2 messages from other agents wait in your inbox"));
    assert!(inputs[0].contains("cortex inbox"));
    assert!(!inputs[0].contains("please") && !inputs[0].contains("fyi"));
    assert_eq!(events(&fixture, event_types::COLLABORATION_WOKE).len(), 1);

    fixture.api.collaborators.wake();
    settle(&fixture);
    assert_eq!(
        b_session.inputs().len(),
        1,
        "the same messages wake it once"
    );
}

#[test]
fn a_busy_or_unjoined_agent_is_not_woken_until_it_can_be() {
    let fixture = fixture();
    fixture.runtimes.fake(COLLAB).set_turns(FakeTurns::Hold);
    // The project's setup fails when it is created: A and Before start without the command.
    fixture.collaboration_assets.fail_install(true);
    let a = started(&fixture, "A");
    let before = started(&fixture, "Before");
    fixture.collaboration_assets.fail_install(false);
    turn_on(&fixture);
    let b = started(&fixture, "B");
    let post = |to: &Agent| {
        fixture
            .api
            .post_message_as(
                &as_agent(&a),
                request(&fixture, to, MessageKind::Request, "hi"),
            )
            .unwrap();
        settle(&fixture);
    };

    post(&before);
    assert!(
        session_of(&fixture, 1).inputs().is_empty(),
        "its session has no command"
    );

    // B is working on a delegated Task: busy, so no wake.
    delegate(&fixture, &a, &b).unwrap();
    let task = fixture.api.list_objectives().unwrap()[0].tasks[0]
        .task
        .task_id()
        .clone();
    wait_for(&fixture, &task, |view| {
        view.task.status() == TaskState::Running
    });
    // `Running` is recorded just before the turn is sent: end it only once it was.
    let deadline = Instant::now() + PATIENCE;
    while session_of(&fixture, 2).inputs().is_empty() {
        assert!(
            Instant::now() < deadline,
            "the Task's turn never reached the session"
        );
        thread::sleep(Duration::from_millis(5));
    }
    post(&b);
    assert!(
        session_of(&fixture, 2).inputs().len() <= 1,
        "only the Task's own turn"
    );
    let before_end = session_of(&fixture, 2).inputs().len();

    // Its turn ends: it is READY again and the message is told.
    session_of(&fixture, 2).complete_turn("done");
    wait_for(&fixture, &task, |view| {
        view.task.status() != TaskState::Running
    });
    settle(&fixture);
    let after = session_of(&fixture, 2).inputs();
    assert!(
        after.len() > before_end && after.last().unwrap().contains("wait in your inbox"),
        "{after:?}"
    );
}

#[test]
fn turning_it_off_is_refused_so_the_wakes_go_on() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    assert_eq!(
        refused(
            fixture
                .api
                .set_collaboration_as(&user(), fixture.project().project_id(), false)
        ),
        "collaboration.always_on"
    );

    fixture
        .api
        .post_message_as(
            &as_agent(&a),
            request(&fixture, &b, MessageKind::Request, "hi"),
        )
        .unwrap();
    settle(&fixture);

    assert!(
        !session_of(&fixture, 1).inputs().is_empty(),
        "B is woken, as always"
    );
}

#[test]
fn wakes_are_limited_so_a_conversation_between_agents_cannot_spend_turns_without_end() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let b_session = session_of(&fixture, 1);
    let ping = |n: usize| {
        fixture
            .api
            .post_message_as(
                &as_agent(&a),
                request(&fixture, &b, MessageKind::Request, &format!("ping {n}")),
            )
            .unwrap();
        settle(&fixture);
    };
    let turn_over = || {
        let deadline = Instant::now() + PATIENCE;
        while b_session.turn_running() {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(2));
        }
    };

    for n in 0..6 {
        ping(n);
        turn_over();
        fixture.clock.advance(6_000);
    }
    assert_eq!(b_session.inputs().len(), 6);

    ping(6);
    assert_eq!(b_session.inputs().len(), 6, "the seventh is held");
    let held = events(&fixture, event_types::COLLABORATION_WAKE_HELD);
    assert_eq!(held.len(), 1);
    assert_eq!(held[0].payload["reason"], "wake_limit");
    fixture.api.collaborators.wake();
    settle(&fixture);
    assert_eq!(
        events(&fixture, event_types::COLLABORATION_WAKE_HELD).len(),
        1,
        "a hold is announced once"
    );
    assert_eq!(
        inbox(&fixture, &b).len(),
        7,
        "nothing is lost: the messages wait"
    );

    fixture.clock.advance(10 * MINUTE);
    fixture.api.collaborators.wake();
    settle(&fixture);
    turn_over();
    assert_eq!(b_session.inputs().len(), 7, "the window slid: it is woken");
}

// --- approvals --------------------------------------------------------------

fn ask(session: &FakeRuntimeSession, request_id: &str, tool: &str, input: Value) {
    session.ask_permission(ToolRequest {
        request_id: request_id.to_owned(),
        tool: tool.to_owned(),
        input,
        blocked_path: None,
        description: None,
    });
}

#[test]
fn the_cortex_command_and_its_skill_need_no_click_even_with_automatic_decisions_off() {
    let fixture = Fixture::with_mcp_routing(
        registry(),
        Routing {
            settings: Arc::new(InMemorySettings::with(CoreSettings {
                automatic_decisions: false,
                default_model: "sonnet".to_owned(),
            })),
            router: None,
        },
    );
    turn_on(&fixture);
    started(&fixture, "A");
    let session = session_of(&fixture, 0);
    let skill = FakeCollaborationFolder::file(&fixture);

    ask(&session, "r1", "Bash", json!({"command": "cortex peers"}));
    ask(
        &session,
        "r2",
        "Bash",
        json!({"command": "cortex send --to b --text 'hello there, see src/lib.rs'"}),
    );
    ask(&session, "r3", "Read", json!({"file_path": skill}));
    ask(
        &session,
        "r4",
        "Bash",
        json!({"command": "cortex peers && whoami"}),
    );
    ask(&session, "r5", "Edit", json!({"file_path": skill}));
    ask(
        &session,
        "r6",
        "Bash",
        json!({"command": "cortex send --to b --file ../outside.txt"}),
    );

    let answers = session.permission_answers();
    let allowed: Vec<&str> = answers
        .iter()
        .filter(|(_, answer)| *answer == PermissionAnswer::Allow)
        .map(|(id, _)| id.as_str())
        .collect();
    assert_eq!(allowed, ["r1", "r2", "r3"], "{answers:?}");
    let waiting = fixture.api.list_approvals().unwrap();
    assert_eq!(
        waiting
            .iter()
            .filter(|approval| approval.state == crate::ApprovalState::Pending)
            .count(),
        3,
        "a second command, an edit of the skill and a file outside the project wait: {waiting:?}"
    );
}

#[test]
fn an_agent_that_did_not_join_waits_for_a_person_even_for_a_cortex_command() {
    let fixture = Fixture::with_mcp_routing(
        registry(),
        Routing {
            settings: Arc::new(InMemorySettings::with(CoreSettings {
                automatic_decisions: false,
                default_model: "sonnet".to_owned(),
            })),
            router: None,
        },
    );
    // The project's setup failed: this session starts without the command or the skill.
    fixture.collaboration_assets.fail_install(true);
    started(&fixture, "A");
    let session = session_of(&fixture, 0);

    ask(&session, "r1", "Bash", json!({"command": "cortex peers"}));

    assert!(
        session.permission_answers().is_empty(),
        "{:?}",
        session.permission_answers()
    );
    let waiting = fixture.api.list_approvals().unwrap();
    assert_eq!(
        waiting
            .iter()
            .filter(|approval| approval.state == crate::ApprovalState::Pending)
            .count(),
        1,
        "{waiting:?}"
    );
}

/// Where the skill's file sits in the fixture.
struct FakeCollaborationFolder;

impl FakeCollaborationFolder {
    fn file(fixture: &Fixture) -> String {
        fixture
            .collaboration_assets
            .folder()
            .join("SKILL.md")
            .display()
            .to_string()
    }
}

#[test]
fn a_message_is_acknowledged_by_its_reader_and_the_state_is_visible_to_the_user() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let posted = fixture
        .api
        .post_message_as(
            &as_agent(&a),
            request(&fixture, &b, MessageKind::Request, "hi"),
        )
        .unwrap();
    let Posted::Sent(message) = posted else {
        panic!("sent");
    };
    settle(&fixture);

    let seen = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(seen.messages.len(), 1);
    assert_eq!(seen.messages[0].state(), MessageState::Pending);

    fixture
        .api
        .ack_message_as(&as_agent(&b), message.message_id())
        .unwrap();
    let seen = fixture
        .api
        .get_collaboration_as(&user(), fixture.project().project_id())
        .unwrap();
    assert_eq!(seen.messages[0].state(), MessageState::Acked);
}

#[test]
fn the_engine_pauses_while_the_core_drains_and_ends_with_it() {
    let fixture = fixture();
    turn_on(&fixture);
    let a = started(&fixture, "A");
    let b = started(&fixture, "B");
    let shutdown = CorrelationId::generate(&SequentialIds::new("shutdown"));

    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &shutdown)
        .unwrap();
    assert!(
        !fixture.api.collaborators.ended(),
        "draining only pauses it"
    );
    // Nothing is woken while it drains: a round is not asked for.
    fixture
        .api
        .post_message_as(
            &as_agent(&a),
            request(&fixture, &b, MessageKind::Request, "hi"),
        )
        .unwrap_err();
    fixture
        .api
        .advance_lifecycle(CorePhase::Stopped, &shutdown)
        .unwrap();

    assert!(fixture.api.collaborators.ended(), "stopped, and joined");
    fixture.api.collaborators.stop();
}
