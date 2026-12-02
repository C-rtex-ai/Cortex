use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use cortex_domain::agent::AgentRole;
use cortex_domain::ids::{AgentId, SessionId};
use cortex_domain::lifecycle::CorePhase;
use cortex_domain::testing::SequentialIds;

use super::*;
use crate::context::Origin;
use crate::fixture::Fixture;

fn agent(id: &str, role: AgentRole) -> CallContext {
    CallContext::new(
        Origin::Mcp,
        Caller::Agent {
            agent_id: AgentId::from_string(id),
            session_id: SessionId::from_string(format!("{id}-session")),
        },
    )
    .with_agent_role(role)
}

fn orchestrator() -> CallContext {
    agent("agt_orch", AgentRole::Orchestrator)
}

fn installed() -> Fixture {
    let fixture = Fixture::new();
    fixture.browser.installed.store(true, Ordering::SeqCst);
    fixture
}

#[test]
fn the_orchestrator_opens_a_session_it_owns_and_navigates() {
    let fixture = installed();
    let (session, page) = fixture
        .api
        .browser_open_as(&orchestrator(), Some("https://example.com"))
        .unwrap();
    assert_eq!(session.owner.agent_id.as_str(), "agt_orch");
    assert_eq!(session.owner.session_id.as_str(), "agt_orch-session");
    assert_eq!(page.as_deref(), Some(r#"navigate {"url":"https://example.com"}"#));

    let snapshot = fixture
        .api
        .browser_action_as(&orchestrator(), &session.session_id, "snapshot", json!({}))
        .unwrap();
    assert_eq!(snapshot, "snapshot {}");
    assert_eq!(fixture.api.browser_sessions_as(&orchestrator()).unwrap().len(), 1);
    assert_eq!(fixture.api.browser_view().unwrap().sessions.len(), 1);

    fixture.api.browser_close_as(&orchestrator(), &session.session_id).unwrap();
    assert!(fixture.api.browser_view().unwrap().sessions.is_empty());
}

#[test]
fn a_worker_may_not_browse_and_the_user_has_no_session_to_own() {
    let fixture = installed();
    let error = fixture
        .api
        .browser_open_as(&agent("agt_worker", AgentRole::Worker), None)
        .unwrap_err();
    assert_eq!(error.code(), "permission.denied");
    let user = CallContext::new(Origin::Mcp, Caller::User);
    assert_eq!(fixture.api.browser_open_as(&user, None).unwrap_err().code(), "browser.agent_only");
    assert_eq!(fixture.api.browser_fetch_as(&user, "https://example.com").unwrap(), "# https://example.com");
    assert!(fixture.browser.sessions().is_empty());
}

#[test]
fn addresses_actions_and_other_agents_sessions_are_checked() {
    let fixture = installed();
    let me = orchestrator();
    for url in ["file:///C:/secret.txt", "javascript:alert(1)", "https://"] {
        assert_eq!(fixture.api.browser_open_as(&me, Some(url)).unwrap_err().code(), "browser.invalid_url");
        assert_eq!(fixture.api.browser_fetch_as(&me, url).unwrap_err().code(), "browser.invalid_url");
    }
    let (session, _) = fixture.api.browser_open_as(&me, None).unwrap();
    let id = session.session_id.as_str();
    let refused = |action: &str, arguments: Value| {
        fixture
            .api
            .browser_action_as(&me, id, action, arguments)
            .unwrap_err()
            .code()
            .to_owned()
    };
    assert_eq!(refused("evaluate", json!({ "expression": "1" })), "browser.unknown_action");
    assert_eq!(refused("navigate", json!({ "url": "file:///x" })), "browser.invalid_url");
    assert_eq!(refused("snapshot", json!("text")), "browser.invalid_arguments");

    let other = agent("agt_other", AgentRole::Orchestrator);
    let error = fixture.api.browser_action_as(&other, id, "snapshot", json!({})).unwrap_err();
    assert_eq!(error.code(), "browser.unknown_session");
    assert_eq!(fixture.api.browser_close_as(&other, id).unwrap_err().code(), "browser.unknown_session");
    assert!(fixture.api.browser_sessions_as(&other).unwrap().is_empty());
    assert!(fixture.browser.calls.lock().unwrap().is_empty(), "nothing reached Obscura");
}

#[test]
fn at_most_max_sessions_are_open() {
    let fixture = installed();
    for _ in 0..MAX_SESSIONS {
        fixture.api.browser_open_as(&orchestrator(), None).unwrap();
    }
    let error = fixture.api.browser_open_as(&orchestrator(), None).unwrap_err();
    assert_eq!(error.code(), "browser.too_many_sessions");
}

#[test]
fn draining_closes_every_session() {
    let fixture = installed();
    fixture.api.browser_open_as(&orchestrator(), None).unwrap();
    let correlation_id = CorrelationId::generate(&SequentialIds::new("drain"));
    fixture.api.advance_lifecycle(CorePhase::Draining, &correlation_id).unwrap();
    assert!(fixture.browser.closed_all.load(Ordering::SeqCst));
    assert!(fixture.browser.sessions().is_empty());
    let error = fixture.api.browser_open_as(&orchestrator(), None).unwrap_err();
    assert_eq!(error.code(), "core.not_ready");
}

#[test]
fn the_install_runs_as_the_setup_job_and_shows_its_progress() {
    let fixture = Fixture::new();
    let view = fixture.api.browser_view().unwrap();
    assert!(!view.install.installed);
    assert_eq!(view.install.version, "0.2.8");
    assert_eq!(view.max_sessions, MAX_SESSIONS);

    fixture.api.install_browser().unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while fixture.api.browser_view().unwrap().installing {
        assert!(Instant::now() < deadline, "the install did not end");
        std::thread::sleep(Duration::from_millis(10));
    }
    let view = fixture.api.browser_view().unwrap();
    assert!(view.install.installed);
    let task = view.task.unwrap();
    assert_eq!((task.state, task.done_bytes, task.total_bytes), ("installed", 10, 10));
}
