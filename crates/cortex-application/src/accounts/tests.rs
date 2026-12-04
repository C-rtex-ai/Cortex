//! Accounts through the real Core components over a simulated provider and the
//! fake runtime: nothing here signs in, asks a provider or spends quota.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::ids::TaskId;
use cortex_domain::lifecycle::AgentState;
use cortex_domain::ports::ClockPort;
use cortex_domain::task::TaskState;
use cortex_domain::testing::{FakeTurns, SequentialIds};
use cortex_domain::usage::UsageWindow;

use super::*;
use crate::fixture::{ACCOUNT_RUNTIME, Fixture, RUNTIME};
use crate::{CreateObjectiveRequest, CreateTaskRequest, TaskView};

const PATIENCE: Duration = Duration::from_secs(5);
const LIMIT: &str = "You've hit your usage limit";

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("accounts-test"))
}

/// Adds an account called `label` and returns its id.
fn add(fixture: &Fixture, label: &str) -> String {
    let view = fixture.api.add_account(ACCOUNT_RUNTIME, label).unwrap();
    view.accounts
        .iter()
        .find(|view| view.account.label == label)
        .unwrap()
        .account
        .account_id
        .clone()
}

fn default_id() -> String {
    default_account_id(ACCOUNT_RUNTIME)
}

fn of<'a>(view: &'a CliAccountsView, account_id: &str) -> &'a CliAccountView {
    view.accounts
        .iter()
        .find(|view| view.account.account_id == account_id)
        .unwrap()
}

/// From now on the provider says the 5-hour window of `account` is `used` %
/// spent and resets in an hour.
fn used(fixture: &Fixture, account: &str, used: f64) {
    let now = fixture.clock.now();
    let reading = UsageReading {
        windows: vec![UsageWindow::new(used, Some(300), Some(later(now, 3600))).unwrap()],
        amounts: Vec::new(),
        plan: None,
        consumption: None,
        balance_usd: None,
        policy: None,
        observed_at: now,
    };
    // The simulated provider knows the default login by its home: none.
    let known_as = if account == default_id() {
        "default"
    } else {
        account
    };
    fixture
        .account_driver
        .tell(known_as, |told| told.quota = Ok(reading));
}

fn agent(fixture: &Fixture, turns: FakeTurns) -> Agent {
    fixture.runtimes.fake(ACCOUNT_RUNTIME).set_turns(turns);
    fixture.agent_on(ACCOUNT_RUNTIME)
}

fn start(fixture: &Fixture, turns: FakeTurns) -> Agent {
    let agent = agent(fixture, turns);
    fixture.api.start_agent(agent.agent_id()).unwrap()
}

/// The account each start of a session was given, oldest first.
fn started_on(fixture: &Fixture) -> Vec<String> {
    fixture
        .runtimes
        .fake(ACCOUNT_RUNTIME)
        .environments()
        .iter()
        .map(|environment| {
            environment
                .iter()
                .find(|(name, _)| name == "ACCOUNT_HOME")
                .map_or_else(default_id, |(_, value)| value.clone())
        })
        .collect()
}

fn task(fixture: &Fixture) -> TaskId {
    let view = fixture
        .api
        .create_objective(CreateObjectiveRequest {
            project_id: fixture.project().project_id().clone(),
            title: "Ship it".to_owned(),
            tasks: vec![CreateTaskRequest {
                model: None,
                key: "a".to_owned(),
                title: "Task a".to_owned(),
                description: "Do a.".to_owned(),
                task_type: None,
                priority: None,
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                max_retries: None,
            }],
        })
        .unwrap();
    view.tasks[0].task.task_id().clone()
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

fn wait_agent(fixture: &Fixture, agent: &Agent, state: AgentState) {
    let deadline = Instant::now() + PATIENCE;
    while fixture.api.get_agent(agent.agent_id()).unwrap().state() != state {
        assert!(
            Instant::now() < deadline,
            "the agent never became {state:?}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn nothing_changes_for_a_runtime_until_an_account_is_added() {
    let fixture = Fixture::new();

    start(&fixture, FakeTurns::Complete);
    fixture.api.account_round(&cid());

    assert!(fixture.runtimes.fake(ACCOUNT_RUNTIME).environments()[0].is_empty());
    assert!(fixture.account_driver.reads.lock().unwrap().is_empty());
    let view = fixture.api.list_accounts().unwrap();
    assert!(view.accounts.is_empty());
    assert_eq!(view.runtimes, [ACCOUNT_RUNTIME]);
}

#[test]
fn accounts_are_added_beside_the_default_login_and_removed_again() {
    let fixture = Fixture::new();

    let work = add(&fixture, "Work");

    let view = fixture.api.list_accounts().unwrap();
    assert_eq!(view.accounts.len(), 2);
    assert!(of(&view, &default_id()).account.home.is_none());
    assert!(
        of(&view, &work)
            .account
            .home
            .as_ref()
            .unwrap()
            .ends_with(&work)
    );
    assert_eq!(
        *fixture.account_driver.logins.lock().unwrap(),
        [work.clone()]
    );

    for (runtime, label, code) in [
        (ACCOUNT_RUNTIME, "work", "accounts.invalid_label"),
        (ACCOUNT_RUNTIME, "  ", "accounts.invalid_label"),
        (RUNTIME, "Other", "accounts.unsupported_runtime"),
    ] {
        let error = fixture.api.add_account(runtime, label).unwrap_err();
        assert_eq!(error.code(), code, "{label}");
    }
    let error = fixture.api.remove_account(&default_id()).unwrap_err();
    assert_eq!(error.code(), "accounts.default_login");
    let error = fixture.api.sign_in_account(&default_id()).unwrap_err();
    assert_eq!(error.code(), "accounts.default_login");

    let view = fixture.api.remove_account(&work).unwrap();

    assert!(view.accounts.is_empty(), "the default login is alone again");
    assert_eq!(*fixture.account_driver.removed.lock().unwrap(), [work]);
}

#[test]
fn simultaneous_sessions_spread_over_the_accounts() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    let home = add(&fixture, "Home");

    let agents: Vec<_> = (0..3)
        .map(|_| start(&fixture, FakeTurns::Complete))
        .collect();

    assert_eq!(
        started_on(&fixture),
        [default_id(), work.clone(), home.clone()]
    );
    let view = fixture.api.list_accounts().unwrap();
    for (account, agent) in [default_id(), work.clone(), home].iter().zip(&agents) {
        assert_eq!(of(&view, account).agents, [agent.agent_id().clone()]);
    }
    let error = fixture.api.remove_account(&work).unwrap_err();
    assert_eq!(error.code(), "accounts.in_use");
}

#[test]
fn the_selected_account_takes_new_sessions_while_it_has_room() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();

    start(&fixture, FakeTurns::Complete);
    start(&fixture, FakeTurns::Complete);
    used(&fixture, &work, 95.0);
    used(&fixture, &default_id(), 20.0);
    let view = fixture.api.refresh_accounts(None).unwrap();
    start(&fixture, FakeTurns::Complete);

    assert!(of(&view, &work).selected && of(&view, &default_id()).next);
    assert_eq!(of(&view, &work).headroom_pct, Some(5.0));
    assert_eq!(started_on(&fixture), [work.clone(), work, default_id()]);
}

#[test]
fn a_quota_read_never_renews_the_default_or_a_running_sign_in() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    let spare = add(&fixture, "Spare");
    fixture.api.select_account(&work).unwrap();
    start(&fixture, FakeTurns::Complete);
    used(&fixture, &work, 40.0);

    let view = fixture.api.refresh_accounts(None).unwrap();

    assert_eq!(
        *fixture.account_driver.reads.lock().unwrap(),
        [
            ("default".to_owned(), false),
            (work.clone(), false),
            (spare.clone(), true)
        ]
    );
    assert_eq!(of(&view, &work).headroom_pct, Some(60.0));
    assert!(of(&view, &work).resets_at.is_some());
    assert_eq!(of(&view, &spare).quota_error.as_deref(), Some("not told"));
}

#[test]
fn an_idle_agent_leaves_an_account_before_it_reaches_the_limit() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();
    let agent = start(&fixture, FakeTurns::Complete);
    used(&fixture, &work, 95.0);
    used(&fixture, &default_id(), 10.0);

    fixture.api.account_round(&cid());

    wait_agent(&fixture, &agent, AgentState::Ready);
    assert_eq!(started_on(&fixture), [work.clone(), default_id()]);
    let view = fixture.api.list_accounts().unwrap();
    assert_eq!(of(&view, &default_id()).agents, [agent.agent_id().clone()]);
    assert!(of(&view, &default_id()).selected && !of(&view, &work).selected);
    // Nothing left to gain: it stays where it is.
    fixture.api.account_round(&cid());
    assert_eq!(started_on(&fixture).len(), 2);
}

#[test]
fn a_running_turn_is_not_interrupted_to_switch() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();
    let agent = start(&fixture, FakeTurns::Hold);
    let task = task(&fixture);
    wait_for(&fixture, &task, |view| {
        view.task.status() == TaskState::Running
    });
    used(&fixture, &work, 99.0);
    used(&fixture, &default_id(), 10.0);

    fixture.api.account_round(&cid());

    assert_eq!(started_on(&fixture), [work.clone()]);
    fixture.runtimes.fake(ACCOUNT_RUNTIME).sessions()[0].complete_turn("done");
    wait_for(&fixture, &task, |view| {
        view.task.status() == TaskState::Completed
    });
    wait_agent(&fixture, &agent, AgentState::Ready);
    fixture.api.account_round(&cid());
    wait_agent(&fixture, &agent, AgentState::Ready);
    assert_eq!(started_on(&fixture), [work, default_id()]);
}

#[test]
fn a_task_that_hits_the_limit_is_retried_on_another_account() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();
    let agent = start(&fixture, FakeTurns::Fail(LIMIT.to_owned()));
    let task = task(&fixture);
    wait_for(&fixture, &task, |view| {
        view.executions.len() == 1 && view.task.status() == TaskState::Ready
    });
    wait_agent(&fixture, &agent, AgentState::Ready);

    fixture
        .runtimes
        .fake(ACCOUNT_RUNTIME)
        .set_turns(FakeTurns::Complete);
    fixture.api.account_round(&cid());
    fixture.clock.advance(120_000);
    fixture.api.dispatcher.wake();

    let view = wait_for(&fixture, &task, |view| {
        view.task.status() == TaskState::Completed
    });
    assert_eq!(view.executions.len(), 2);
    assert_eq!(started_on(&fixture), [work.clone(), default_id()]);
    assert!(
        fixture
            .bus
            .published()
            .iter()
            .any(|event| event.payload["recovery"] == "switch_account"),
        "the failure says what Cortex does about it"
    );
    let accounts = fixture.api.list_accounts().unwrap();
    let reason = of(&accounts, &work).unavailable_reason.clone().unwrap();
    assert!(reason.starts_with("its limit is used up"), "{reason}");
    assert!(of(&accounts, &work).resets_at.is_some());
}

#[test]
fn with_every_account_spent_the_orchestrator_is_told_why() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    start(&fixture, FakeTurns::Complete);
    used(&fixture, &default_id(), 100.0);
    used(&fixture, &work, 100.0);

    let view = fixture.api.refresh_accounts(None).unwrap();
    let late = agent(&fixture, FakeTurns::Complete);
    let error = fixture.api.start_agent(late.agent_id()).unwrap_err();
    let task = task(&fixture);

    assert_eq!(error.code(), "accounts.none_available");
    assert!(
        error
            .message()
            .contains("\"Work\" its limit is used up until")
    );
    for account in &view.accounts {
        assert!(account.unavailable_reason.is_some() && account.resets_at.is_some());
        assert!(!account.next);
    }
    let waiting = wait_for(&fixture, &task, |view| {
        view.waiting
            .as_ref()
            .is_some_and(|waiting| !waiting.excluded.is_empty())
    });
    assert!(waiting.executions.is_empty());
    let excluded = waiting.waiting.unwrap().excluded;
    assert!(
        excluded
            .iter()
            .any(|exclusion| exclusion.message.contains("its limit is used up")),
        "{excluded:?}"
    );
}

#[test]
fn a_refused_sign_in_leaves_the_rotation_until_it_is_signed_in_again() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();
    fixture.account_driver.tell(&work, |told| {
        told.quota = Err(QuotaFailure::new(
            QuotaFailureKind::LoginRequired,
            "refused",
        ));
    });

    let view = fixture.api.refresh_accounts(Some(&work)).unwrap();
    start(&fixture, FakeTurns::Complete);

    assert_eq!(
        of(&view, &work).unavailable_reason.as_deref(),
        Some("the provider refused its sign-in: sign it in again")
    );
    assert_eq!(started_on(&fixture), [default_id()]);

    fixture.api.sign_in_account(&work).unwrap();
    fixture
        .account_driver
        .tell(&work, |told| told.fingerprint = "second".to_owned());
    used(&fixture, &work, 5.0);
    let view = fixture.api.refresh_accounts(Some(&work)).unwrap();

    assert_eq!(of(&view, &work).unavailable_reason, None);
    assert_eq!(fixture.account_driver.logins.lock().unwrap().len(), 2);
}

#[test]
fn a_pinned_agent_moves_to_its_account_and_waits_when_it_cannot_take_it() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    let agent = start(&fixture, FakeTurns::Complete);

    fixture
        .api
        .pin_account(agent.agent_id(), Some(&work))
        .unwrap();
    fixture.api.account_round(&cid());

    wait_agent(&fixture, &agent, AgentState::Ready);
    assert_eq!(started_on(&fixture), [default_id(), work.clone()]);

    fixture.api.stop_agent(agent.agent_id()).unwrap();
    wait_agent(&fixture, &agent, AgentState::Stopped);
    fixture
        .account_driver
        .tell(&work, |told| told.auth = AuthState::SignedOut);
    let error = fixture.api.start_agent(agent.agent_id()).unwrap_err();
    assert_eq!(error.code(), "accounts.pinned_unavailable");
    fixture.api.pin_account(agent.agent_id(), None).unwrap();
    fixture.api.start_agent(agent.agent_id()).unwrap();
    assert_eq!(started_on(&fixture).last(), Some(&default_id()));

    let other = fixture.agent_on(RUNTIME);
    let error = fixture
        .api
        .pin_account(other.agent_id(), Some(&work))
        .unwrap_err();
    assert_eq!(error.code(), "accounts.runtime_mismatch");
    fixture.api.set_account_enabled(&work, false).unwrap();
    let error = fixture.api.select_account(&work).unwrap_err();
    assert_eq!(error.code(), "accounts.disabled");
    let error = fixture
        .api
        .set_account_settings(AccountSettings {
            threshold_pct: 10.0,
            ..AccountSettings::default()
        })
        .unwrap_err();
    assert_eq!(error.code(), "accounts.invalid_settings");
}

#[test]
fn an_agent_sees_every_account_but_only_the_agents_of_its_own_project() {
    let other_root = std::env::temp_dir().join("Cortex Fixture accounts");
    let fixture = Fixture::with_directories(std::slice::from_ref(&other_root));
    add(&fixture, "Work");
    let mine = start(&fixture, FakeTurns::Complete);
    let other = fixture.api.create_project("Other", &other_root).unwrap();
    let stranger = fixture
        .api
        .create_agent(crate::CreateAgentRequest {
            display_name: "Stranger".to_owned(),
            project_id: other.project_id().clone(),
            runtime_id: ACCOUNT_RUNTIME.to_owned(),
            config: Default::default(),
            interaction: InteractionMode::Structured,
            role: Default::default(),
        })
        .unwrap();
    fixture.api.start_agent(stranger.agent_id()).unwrap();
    let caller = CallContext::new(
        crate::Origin::Mcp,
        crate::Caller::Agent {
            agent_id: mine.agent_id().clone(),
            session_id: cortex_domain::ids::SessionId::from_string("session"),
        },
    );

    let view = fixture.api.list_accounts_as(&caller).unwrap();

    assert_eq!(view.accounts.len(), 2);
    let seen: Vec<_> = view
        .accounts
        .iter()
        .flat_map(|account| &account.agents)
        .collect();
    assert_eq!(seen, [mine.agent_id()]);
}

#[test]
fn accounts_and_choices_are_still_there_after_a_restart() {
    let fixture = Fixture::new();
    let work = add(&fixture, "Work");
    fixture.api.select_account(&work).unwrap();
    let agent = start(&fixture, FakeTurns::Complete);
    fixture
        .api
        .pin_account(agent.agent_id(), Some(&work))
        .unwrap();
    let settings = AccountSettings {
        auto_switch: false,
        ..AccountSettings::default()
    };
    fixture.api.set_account_settings(settings).unwrap();

    // The next run of the Core: nothing but the record.
    let restarted = Accounts::new(
        fixture.account_book.clone(),
        vec![Arc::clone(&fixture.account_driver) as Arc<dyn AccountDriver>],
        "accounts".into(),
    );
    let agents = [fixture.api.get_agent(agent.agent_id()).unwrap()];
    let view = restarted
        .view(&agents, fixture.clock.now(), &cid())
        .unwrap();

    assert_eq!(view.settings, settings);
    assert!(of(&view, &work).selected);
    assert_eq!(of(&view, &work).pinned, [agent.agent_id().clone()]);
    assert_eq!(of(&view, &work).agents, [agent.agent_id().clone()]);
}
