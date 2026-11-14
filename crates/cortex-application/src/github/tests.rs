use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cortex_domain::github::{
    BRANCH_NOT_FOUND, GitHubAuthorization, GitHubLinkRepository, HeadComparison, NOT_CONFIGURED,
    RATE_LIMITED, REMOTE_MISMATCH, REPOSITORY_NOT_ACCESSIBLE, SERVICE_FAILED,
};
use cortex_domain::local_repository::{
    ChangeKind, ChangedFile, LocalGitHubRemote, RepositoryChanges,
};
use cortex_domain::testing::{
    FakeClock, FakeGitHub, FakeRepo, InMemoryGitHubTokens, SequentialIds,
};

use super::*;
use crate::fixture::{Fixture, RecordingLog};
use crate::repository_view::INVALID_LINK;

const ACCESS: &str = "ghu_ACCESS0123456789abcdefABCDEF";
const REFRESH: &str = "ghr_REFRESH0123456789abcdefABCDEF";
const NEW_ACCESS: &str = "ghu_NEWACCESS0123456789abcdefAB";
const NEW_REFRESH: &str = "ghr_NEWREFRESH0123456789abcdefAB";

#[derive(Default)]
struct FakeBrowser(Mutex<Vec<String>>);

impl BrowserPort for FakeBrowser {
    fn open(&self, url: &str, _: &CorrelationId) -> Result<(), CortexError> {
        self.0.lock().unwrap().push(url.to_owned());
        Ok(())
    }
}

struct Harness {
    service: Arc<GitHubService>,
    api: Arc<FakeGitHub>,
    store: Arc<InMemoryGitHubTokens>,
    clock: Arc<FakeClock>,
    browser: Arc<FakeBrowser>,
    log: Arc<RecordingLog>,
}

fn harness() -> Harness {
    let (api, store) = (
        Arc::new(FakeGitHub::default()),
        Arc::new(InMemoryGitHubTokens::default()),
    );
    let clock = Arc::new(FakeClock::new(1_000_000));
    let browser = Arc::new(FakeBrowser::default());
    let log = Arc::new(RecordingLog::default());
    let ticking = Arc::clone(&clock);
    let service = Arc::new(GitHubService::new(GitHubDeps {
        api: api.clone(),
        store: store.clone(),
        browser: browser.clone(),
        clock: clock.clone(),
        ids: Arc::new(SequentialIds::new("corr")),
        log: log.clone(),
        pause: Arc::new(move |step| ticking.advance(step.as_millis() as i64)),
        app_slug: "cortex-test".to_owned(),
    }));
    Harness {
        service,
        api,
        store,
        clock,
        browser,
        log,
    }
}

/// A person who connected in an earlier run: the authorization is sealed in the store.
fn connected(access_expires_in_secs: Option<i64>) -> Harness {
    let h = harness();
    h.store.put(GitHubAuthorization {
        login: "octocat".to_owned(),
        access_token: Secret::new(ACCESS),
        refresh_token: Some(Secret::new(REFRESH)),
        access_expires_at: access_expires_in_secs
            .map(|secs| Timestamp::from_unix_millis(1_000_000 + secs * 1000)),
        refresh_expires_at: None,
    });
    h
}

fn repo(id: u64, name: &str) -> RemoteRepository {
    RemoteRepository {
        id,
        full_name: name.to_owned(),
        private: id.is_multiple_of(2),
        default_branch: "main".to_owned(),
        html_url: format!("https://github.com/{name}"),
    }
}

fn branch(name: &str, head: &str) -> RemoteBranch {
    RemoteBranch {
        name: name.to_owned(),
        head: head.to_owned(),
    }
}

fn connect(h: &Harness) -> GitHubView {
    h.api.push_poll(Ok(PollOutcome::Granted(FakeGitHub::grant(
        ACCESS,
        Some(REFRESH),
    ))));
    h.service.begin_connect().unwrap();
    h.service.finish_connect().unwrap()
}

// ------------------------------------------------- separation from login --

#[test]
fn nothing_is_asked_of_github_until_the_person_starts_a_connection() {
    let h = harness();
    let view = h.service.status().unwrap();
    assert_eq!(view.state, GitHubState::NotConnected);
    assert!(view.login.is_none() && !view.remembered);
    assert!(h.api.calls().is_empty() && h.browser.0.lock().unwrap().is_empty());
    // A person who signed in with GitHub has no repository access: listing is refused and asks nothing.
    assert_eq!(h.service.repositories().unwrap_err().code(), NOT_CONNECTED);
    assert_eq!(
        h.service.branches("acme/widgets").unwrap_err().code(),
        NOT_CONNECTED
    );
    assert!(h.api.calls().is_empty());
}

#[test]
fn the_consent_names_the_one_read_only_permission_and_where_to_revoke() {
    let view = harness().service.status().unwrap();
    assert_eq!(view.permissions, vec![("metadata", "read")]);
    assert!(!view.writes);
    assert_eq!(
        view.revoke_url,
        "https://github.com/settings/apps/authorizations"
    );
}

// ------------------------------------------------------------- connecting --

#[test]
fn a_connection_shows_the_code_opens_github_and_keeps_the_authorization_sealed() {
    let h = harness();
    h.api.push_poll(Ok(PollOutcome::Pending));
    h.api.push_poll(Ok(PollOutcome::SlowDown));
    h.api.push_poll(Ok(PollOutcome::Granted(FakeGitHub::grant(
        ACCESS,
        Some(REFRESH),
    ))));

    let prompt = h.service.begin_connect().unwrap();
    assert_eq!(prompt.user_code, "WDJB-MJHT");
    assert_eq!(
        *h.browser.0.lock().unwrap(),
        vec!["https://github.com/login/device"]
    );
    // Nothing is kept before the person finishes.
    assert!(h.store.kept().is_none());
    assert_eq!(h.service.status().unwrap().state, GitHubState::NotConnected);

    let started = h.clock.now().as_unix_millis();
    let view = h.service.finish_connect().unwrap();

    assert_eq!(view.state, GitHubState::Connected);
    assert_eq!(view.login.as_deref(), Some("octocat"));
    assert!(view.remembered);
    let kept = h.store.kept().unwrap();
    assert_eq!(kept.access_token.expose(), ACCESS);
    assert_eq!(
        kept.refresh_token.as_ref().map(Secret::expose),
        Some(REFRESH)
    );
    // 5 s, 5 s (then slow_down), 10 s: the pace GitHub asked for.
    assert_eq!(h.clock.now().as_unix_millis() - started, 20_000);
    assert_eq!(h.api.calls_of("poll"), 3);
}

#[test]
fn a_second_connection_while_one_waits_is_refused_and_the_first_is_not_disturbed() {
    let h = harness();
    h.service.begin_connect().unwrap();
    assert_eq!(h.service.begin_connect().unwrap_err().code(), IN_PROGRESS);
    assert_eq!(h.browser.0.lock().unwrap().len(), 1);
}

#[test]
fn cancelling_ends_the_wait_keeps_nothing_and_allows_a_new_connection() {
    let h = harness();
    h.service.begin_connect().unwrap();
    assert!(h.service.cancel());
    assert_eq!(h.service.finish_connect().unwrap_err().code(), CANCELLED);
    assert!(!h.service.cancel(), "nothing waits any more");
    assert!(h.store.kept().is_none());
    assert_eq!(h.service.status().unwrap().state, GitHubState::NotConnected);
    h.service.begin_connect().unwrap();
}

#[test]
fn a_code_nobody_enters_expires_and_a_refusal_at_github_is_a_cancellation() {
    let h = harness();
    h.service.begin_connect().unwrap();
    assert_eq!(h.service.finish_connect().unwrap_err().code(), CODE_EXPIRED);
    assert!(h.api.calls_of("poll") >= 100);
    assert!(h.store.kept().is_none());

    let h = harness();
    h.api.push_poll(Err(CANCELLED));
    h.service.begin_connect().unwrap();
    assert_eq!(h.service.finish_connect().unwrap_err().code(), CANCELLED);
}

#[test]
fn a_build_without_a_github_app_says_so_and_opens_nothing() {
    let h = harness();
    h.api.fail_device_code(NOT_CONFIGURED);
    assert_eq!(
        h.service.begin_connect().unwrap_err().code(),
        NOT_CONFIGURED
    );
    assert!(h.browser.0.lock().unwrap().is_empty());
    assert!(!h.service.cancel());
}

#[test]
fn a_few_polls_without_network_are_waited_out_and_many_end_the_connection() {
    let h = harness();
    h.api.push_poll(Err(UNREACHABLE));
    h.api.push_poll(Err(UNREACHABLE));
    h.api
        .push_poll(Ok(PollOutcome::Granted(FakeGitHub::grant(ACCESS, None))));
    h.service.begin_connect().unwrap();
    assert_eq!(
        h.service.finish_connect().unwrap().state,
        GitHubState::Connected
    );

    let h = harness();
    for _ in 0..3 {
        h.api.push_poll(Err(UNREACHABLE));
    }
    h.service.begin_connect().unwrap();
    let failure = h.service.finish_connect().unwrap_err();
    assert_eq!(failure.code(), UNREACHABLE);
    assert!(h.store.kept().is_none());
}

#[test]
fn where_the_vault_cannot_seal_the_connection_lasts_until_cortex_closes() {
    let h = harness();
    h.store.refuse_saves();
    let view = connect(&h);
    assert_eq!(view.state, GitHubState::Connected);
    assert!(!view.remembered);
    assert!(h.store.kept().is_none());
}

#[test]
fn a_connection_whose_login_cannot_be_read_is_not_kept() {
    let h = harness();
    h.api.set_login(Err(PERMISSION_MISSING));
    h.api.push_poll(Ok(PollOutcome::Granted(FakeGitHub::grant(
        ACCESS,
        Some(REFRESH),
    ))));
    h.service.begin_connect().unwrap();
    assert_eq!(
        h.service.finish_connect().unwrap_err().code(),
        PERMISSION_MISSING
    );
    assert!(h.store.kept().is_none());
}

// ------------------------------------------ disconnecting and reconnecting --

#[test]
fn disconnecting_clears_the_sealed_copy_and_a_new_authorization_is_needed_to_list_again() {
    let h = harness();
    connect(&h);
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    assert_eq!(h.service.repositories().unwrap().repositories.len(), 1);

    let view = h.service.disconnect().unwrap();

    assert_eq!(view.state, GitHubState::NotConnected);
    assert!(h.store.kept().is_none());
    let before = h.api.calls().len();
    assert_eq!(h.service.repositories().unwrap_err().code(), NOT_CONNECTED);
    assert_eq!(
        h.api.calls().len(),
        before,
        "a disconnected service asks GitHub nothing"
    );

    // Reauthorizing works from scratch.
    assert_eq!(connect(&h).state, GitHubState::Connected);
    assert_eq!(h.service.repositories().unwrap().repositories.len(), 1);
    // Disconnecting twice is fine, and asks nothing remote.
    h.service.disconnect().unwrap();
    h.service.disconnect().unwrap();
    assert_eq!(h.api.calls_of("refresh"), 0);
}

#[test]
fn disconnecting_cancels_a_connection_that_is_waiting() {
    let h = harness();
    h.service.begin_connect().unwrap();
    h.service.disconnect().unwrap();
    assert_eq!(h.service.finish_connect().unwrap_err().code(), CANCELLED);
}

// ---------------------------------------------------------------- tokens --

#[test]
fn a_token_about_to_expire_is_renewed_before_it_is_used_and_the_new_pair_is_kept() {
    let h = connected(Some(30));
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    h.api
        .push_refresh(Ok(FakeGitHub::grant(NEW_ACCESS, Some(NEW_REFRESH))));

    h.service.repositories().unwrap();

    let calls = h.api.calls();
    assert_eq!(calls[0].operation, "refresh");
    assert_eq!(calls[0].token, REFRESH);
    assert!(calls.iter().skip(1).all(|call| call.token == NEW_ACCESS));
    let kept = h.store.kept().unwrap();
    assert_eq!(kept.access_token.expose(), NEW_ACCESS);
    assert_eq!(
        kept.refresh_token.as_ref().map(Secret::expose),
        Some(NEW_REFRESH)
    );
    assert_eq!(kept.login, "octocat");
}

#[test]
fn a_refresh_github_refuses_ends_the_authorization_with_a_clear_way_out() {
    let h = connected(Some(30));
    h.api.push_refresh(Err(AUTHORIZATION_EXPIRED));

    assert_eq!(
        h.service.repositories().unwrap_err().code(),
        AUTHORIZATION_EXPIRED
    );

    assert!(h.store.kept().is_none());
    let view = h.service.status().unwrap();
    assert_eq!(view.state, GitHubState::Expired);
    // It says "expired", not "never connected", and asks nothing more of GitHub.
    let calls = h.api.calls().len();
    assert_eq!(
        h.service.branches("acme/widgets").unwrap_err().code(),
        AUTHORIZATION_EXPIRED
    );
    assert_eq!(h.api.calls().len(), calls);
    // Connecting again is the way out.
    assert_eq!(connect(&h).state, GitHubState::Connected);
}

#[test]
fn offline_a_token_due_for_renewal_is_tried_as_it_is_and_nothing_is_lost() {
    let h = connected(Some(30));
    h.api.push_refresh(Err(UNREACHABLE));
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);

    let list = h.service.repositories().unwrap();

    assert_eq!(list.repositories.len(), 1);
    assert_eq!(h.api.calls()[1].token, ACCESS);
    assert_eq!(
        h.store
            .kept()
            .unwrap()
            .refresh_token
            .as_ref()
            .map(Secret::expose),
        Some(REFRESH)
    );
    assert_eq!(h.service.status().unwrap().state, GitHubState::Connected);
}

#[test]
fn a_token_github_rejects_is_renewed_once_and_the_call_repeated() {
    let h = connected(None);
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    h.api.fail_next(AUTHORIZATION_EXPIRED);
    h.api
        .push_refresh(Ok(FakeGitHub::grant(NEW_ACCESS, Some(NEW_REFRESH))));

    assert_eq!(h.service.repositories().unwrap().repositories.len(), 1);

    assert_eq!(h.api.calls_of("refresh"), 1);
    let installations: Vec<_> = h
        .api
        .calls()
        .into_iter()
        .filter(|call| call.operation == "installations")
        .collect();
    assert_eq!(installations.len(), 2);
    assert_eq!(
        (
            installations[0].token.as_str(),
            installations[1].token.as_str()
        ),
        (ACCESS, NEW_ACCESS)
    );
}

#[test]
fn a_token_that_never_expires_and_is_rejected_ends_the_authorization() {
    let h = harness();
    h.store.put(GitHubAuthorization {
        login: "octocat".to_owned(),
        access_token: Secret::new(ACCESS),
        refresh_token: None,
        access_expires_at: None,
        refresh_expires_at: None,
    });
    h.api.fail_next(AUTHORIZATION_EXPIRED);
    assert_eq!(
        h.service.repositories().unwrap_err().code(),
        AUTHORIZATION_EXPIRED
    );
    assert_eq!(h.service.status().unwrap().state, GitHubState::Expired);
    assert!(h.store.kept().is_none());
}

#[test]
fn no_log_record_holds_a_token_or_a_device_code() {
    let h = connected(Some(30));
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    h.api
        .push_refresh(Ok(FakeGitHub::grant(NEW_ACCESS, Some(NEW_REFRESH))));
    h.service.repositories().unwrap();
    h.service.disconnect().unwrap();
    connect(&h);

    let logged = format!("{:?}", h.log.records());
    for secret in [
        ACCESS,
        REFRESH,
        NEW_ACCESS,
        NEW_REFRESH,
        "fake-device-code-0123456789",
        "WDJB-MJHT",
    ] {
        assert!(!logged.contains(secret), "{secret} in the log");
    }
    assert!(logged.contains("github.connect_succeeded") && logged.contains("github.disconnected"));
}

// ------------------------------------------------------------------ lists --

#[test]
fn repositories_come_from_every_usable_installation_page_by_page_without_repeats() {
    let h = connected(None);
    h.api.set_page_size(2);
    h.api.add_installation(
        1,
        &[("metadata", "read")],
        vec![
            repo(11, "zeta/last"),
            repo(12, "acme/Beta"),
            repo(13, "acme/alpha"),
        ],
    );
    // Only `contents` was granted here: it is not used.
    h.api
        .add_installation(2, &[("contents", "read")], vec![repo(20, "other/hidden")]);
    h.api.add_installation(
        3,
        &[("metadata", "read"), ("contents", "read")],
        vec![repo(13, "acme/alpha"), repo(30, "mid/one")],
    );

    let list = h.service.repositories().unwrap();

    let names: Vec<_> = list
        .repositories
        .iter()
        .map(|r| r.full_name.as_str())
        .collect();
    assert_eq!(
        names,
        vec!["acme/alpha", "acme/Beta", "mid/one", "zeta/last"]
    );
    assert_eq!(list.installations, 3);
    assert!(!list.truncated);
    assert!(
        h.api.calls_of("installations") >= 2,
        "two pages of installations"
    );
}

#[test]
fn an_app_without_the_permission_or_without_an_installation_is_told_apart() {
    let h = connected(None);
    let empty = h.service.repositories().unwrap();
    assert!(empty.repositories.is_empty());
    assert_eq!(
        empty.installations, 0,
        "the App is not installed anywhere yet"
    );

    h.api
        .add_installation(1, &[("contents", "read")], vec![repo(10, "acme/widgets")]);
    assert_eq!(
        h.service.repositories().unwrap_err().code(),
        PERMISSION_MISSING
    );
}

#[test]
fn a_limit_is_reported_once_the_connection_stays_and_nothing_retries_by_itself() {
    let h = connected(None);
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    h.api.fail_next(RATE_LIMITED);

    assert_eq!(h.service.repositories().unwrap_err().code(), RATE_LIMITED);

    assert_eq!(h.api.calls_of("installations"), 1);
    assert_eq!(h.service.status().unwrap().state, GitHubState::Connected);
    // The retry is the person's: it works once the limit is over.
    assert_eq!(h.service.repositories().unwrap().repositories.len(), 1);
}

#[test]
fn branches_are_listed_and_a_private_repository_without_access_is_named() {
    let h = connected(None);
    h.api.set_page_size(1);
    h.api.set_branches(
        "acme/widgets",
        vec![branch("main", "aaa"), branch("dev", "bbb")],
    );

    let list = h.service.branches("acme/widgets").unwrap();
    assert_eq!(list.branches.len(), 2);
    assert_eq!(
        h.service.branches("acme/private").unwrap_err().code(),
        REPOSITORY_NOT_ACCESSIBLE
    );
    assert_eq!(h.service.branch("acme/widgets", "dev").unwrap().head, "bbb");
    assert_eq!(
        h.service.branch("acme/widgets", "gone").unwrap_err().code(),
        BRANCH_NOT_FOUND
    );
}

// ------------------------------------------------- project link and status --

fn changes(branch: &str, head: &str) -> RepositoryChanges {
    RepositoryChanges {
        branch: Some(branch.to_owned()),
        head: Some(head.to_owned()),
        files: vec![ChangedFile {
            path: "src/lib.rs".to_owned(),
            original_path: None,
            kind: ChangeKind::Modified,
            staged: false,
            unstaged: true,
        }],
        ..RepositoryChanges::default()
    }
}

fn with_repo(fixture: &Fixture, head: &str) -> ProjectId {
    let project = fixture.project();
    fixture.local_repository.set(
        project.root_path().to_path_buf(),
        FakeRepo {
            changes: changes("feature/x", head),
            remotes: vec![LocalGitHubRemote {
                name: "origin".to_owned(),
                full_name: "acme/widgets".to_owned(),
            }],
            ..FakeRepo::default()
        },
    );
    project.project_id().clone()
}

#[test]
fn a_link_needs_a_remote_of_the_folder_that_points_to_the_repository() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");

    let wrong = fixture
        .api
        .set_github_link(&id, 7, "other/repo", "main")
        .unwrap_err();
    assert_eq!(wrong.code(), REMOTE_MISMATCH);
    assert_eq!(fixture.api.github_link(&id).unwrap(), None);

    let link = fixture
        .api
        .set_github_link(&id, 7, "Acme/Widgets", "main")
        .unwrap();
    assert_eq!(link.branch, "main");
    assert_eq!(fixture.api.github_link(&id).unwrap(), Some(link));

    fixture.api.clear_github_link(&id).unwrap();
    assert_eq!(fixture.api.github_link(&id).unwrap(), None);
    // The local repository is as it was.
    assert!(fixture.api.repository_changes(&id).is_ok());
}

#[test]
fn names_that_could_not_be_a_repository_or_a_branch_are_refused_before_anything_is_read() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");
    for (name, branch) in [
        ("../x", "main"),
        ("acme/widgets", ""),
        ("acme/widgets", "bad\nbranch"),
        ("acme", "main"),
    ] {
        assert_eq!(
            fixture
                .api
                .set_github_link(&id, 7, name, branch)
                .unwrap_err()
                .code(),
            INVALID_LINK,
            "{name:?} {branch:?}"
        );
    }
}

#[test]
fn a_folder_that_is_not_a_repository_cannot_be_linked() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let failure = fixture
        .api
        .set_github_link(project.project_id(), 7, "acme/widgets", "main")
        .unwrap_err();
    assert_eq!(failure.code(), "repository.not_a_repository");
}

#[test]
fn removing_a_project_forgets_its_link_and_never_the_connection() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");
    fixture
        .api
        .set_github_link(&id, 7, "acme/widgets", "main")
        .unwrap();
    assert!(
        fixture
            .github_links
            .get(&id, &CorrelationId::generate(&SequentialIds::new("c")))
            .unwrap()
            .is_some()
    );

    fixture.api.remove_project(&id).unwrap();

    assert!(
        fixture
            .github_links
            .get(&id, &CorrelationId::generate(&SequentialIds::new("c")))
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_project_status_compares_git_head_with_the_remote_tip_and_keeps_both_sources_apart() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");
    fixture
        .api
        .set_github_link(&id, 7, "acme/widgets", "main")
        .unwrap();
    let h = connected(None);

    // Not connected: the link and the local state are shown, GitHub is not asked.
    let status = harness().service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(status.remote, RemoteCheck::NotConnected));
    assert_eq!(status.local_branch.as_deref(), Some("feature/x"));
    assert_eq!(
        status.link.as_ref().map(|l| l.branch.as_str()),
        Some("main")
    );

    // Same commit.
    h.api
        .set_branches("acme/widgets", vec![branch("main", "abc1234def56789")]);
    let status = h.service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(
        status.remote,
        RemoteCheck::Checked {
            comparison: HeadComparison::Same,
            ..
        }
    ));
    // The branch Git has (`feature/x`) is not the branch GitHub was asked about (`main`).
    assert_ne!(status.local_branch, status.link.map(|l| l.branch));

    // The remote moved.
    h.api
        .set_branches("acme/widgets", vec![branch("main", "ffff000")]);
    let status = h.service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(
        status.remote,
        RemoteCheck::Checked {
            comparison: HeadComparison::Differs,
            ..
        }
    ));

    // The branch was removed: the local state still shows, and the remote check names the reason.
    h.api
        .set_branches("acme/widgets", vec![branch("dev", "abc")]);
    let status = h.service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(&status.remote, RemoteCheck::Failed(f) if f.code() == BRANCH_NOT_FOUND));
    assert_eq!(status.local_head.as_deref(), Some("abc1234"));

    // GitHub failing never hides uncommitted changes: they come from Git alone.
    h.api.fail_next(RATE_LIMITED);
    let status = h.service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(&status.remote, RemoteCheck::Failed(f) if f.code() == RATE_LIMITED));
    assert!(!fixture.api.repository_changes(&id).unwrap().is_clean());
}

#[test]
fn a_project_without_a_link_asks_github_nothing() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");
    let h = connected(None);
    let status = h.service.project_status(&fixture.api, &id).unwrap();
    assert!(matches!(status.remote, RemoteCheck::NotLinked));
    assert!(h.api.calls().is_empty());
}

#[test]
fn a_local_failure_is_reported_apart_from_the_remote_answer() {
    let fixture = Fixture::new();
    let project = fixture.project();
    let id = project.project_id().clone();
    fixture.local_repository.set(
        project.root_path().to_path_buf(),
        FakeRepo {
            error: Some("repository.git_missing"),
            ..FakeRepo::default()
        },
    );
    let status = connected(None)
        .service
        .project_status(&fixture.api, &id)
        .unwrap();
    assert_eq!(
        status.local_error.as_ref().map(CortexError::code),
        Some("repository.git_missing")
    );
    assert!(status.local_head.is_none());
}

#[test]
fn history_and_diff_come_from_the_local_repository_only() {
    let fixture = Fixture::new();
    let id = with_repo(&fixture, "abc1234");
    let h = connected(None);

    assert!(fixture.api.repository_history(&id).unwrap().is_empty());
    assert_eq!(
        fixture.api.repository_diff(&id, "src/lib.rs").unwrap().path,
        "src/lib.rs"
    );
    assert_eq!(
        fixture
            .api
            .repository_diff(&id, "not/changed.rs")
            .unwrap_err()
            .code(),
        "repository.path_not_changed"
    );
    assert!(h.api.calls().is_empty() && h.service.status().is_ok());
}

#[test]
fn only_named_github_pages_open_and_the_install_page_needs_an_app() {
    let h = harness();
    h.service.open_page(GitHubPage::Install).unwrap();
    h.service.open_page(GitHubPage::Revoke).unwrap();
    assert_eq!(
        *h.browser.0.lock().unwrap(),
        vec![
            "https://github.com/apps/cortex-test/installations/new",
            "https://github.com/settings/apps/authorizations"
        ]
    );
    // Opening a page asks GitHub's API nothing and needs no connection.
    assert!(h.api.calls().is_empty());

    let without_app = GitHubService::new(GitHubDeps {
        api: h.api.clone(),
        store: h.store.clone(),
        browser: h.browser.clone(),
        clock: h.clock.clone(),
        ids: Arc::new(SequentialIds::new("corr")),
        log: h.log.clone(),
        pause: Arc::new(|_| {}),
        app_slug: String::new(),
    });
    assert_eq!(
        without_app
            .open_page(GitHubPage::Install)
            .unwrap_err()
            .code(),
        NOT_CONFIGURED
    );
    assert_eq!(h.browser.0.lock().unwrap().len(), 2);
}

#[test]
fn a_token_github_still_refuses_after_a_renewal_ends_the_authorization_for_good() {
    let h = connected(None);
    h.api
        .add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    h.api.fail_next(AUTHORIZATION_EXPIRED);
    h.api.fail_next(AUTHORIZATION_EXPIRED);
    h.api
        .push_refresh(Ok(FakeGitHub::grant(NEW_ACCESS, Some(NEW_REFRESH))));

    assert_eq!(
        h.service.repositories().unwrap_err().code(),
        AUTHORIZATION_EXPIRED
    );

    assert_eq!(h.service.status().unwrap().state, GitHubState::Expired);
    assert!(h.store.kept().is_none());
    // No later call spends another single-use refresh token.
    assert_eq!(
        h.service.repositories().unwrap_err().code(),
        AUTHORIZATION_EXPIRED
    );
    assert_eq!(h.api.calls_of("refresh"), 1);
}

#[test]
fn a_disconnect_that_comes_while_the_login_is_read_keeps_nothing() {
    let h = harness();
    let service = Arc::clone(&h.service);
    h.api.on_login(move || {
        service.cancel();
    });
    h.api.push_poll(Ok(PollOutcome::Granted(FakeGitHub::grant(
        ACCESS,
        Some(REFRESH),
    ))));
    h.service.begin_connect().unwrap();

    assert_eq!(h.service.finish_connect().unwrap_err().code(), CANCELLED);

    assert!(h.store.kept().is_none());
    assert_eq!(h.service.status().unwrap().state, GitHubState::NotConnected);
}

#[test]
fn a_connection_that_ends_only_clears_its_own_slot() {
    let device = || DeviceCode {
        device_code: Secret::new("fake-device-code-0123456789"),
        user_code: "WDJB-MJHT".to_owned(),
        verification_uri: "https://github.com/login/device".to_owned(),
        interval: Duration::from_secs(5),
        expires_in: Duration::from_secs(900),
    };
    let (mine, newer) = (
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
    );
    let slot = Mutex::new(Some(Pending {
        device: device(),
        expires_at: Timestamp::from_unix_millis(1),
        cancelled: Arc::clone(&newer),
    }));

    drop(PendingEnds(&slot, mine));
    assert!(
        slot.lock().unwrap().is_some(),
        "a later connection's slot stays"
    );

    drop(PendingEnds(&slot, newer));
    assert!(slot.lock().unwrap().is_none());
}

#[test]
fn an_authorization_that_cannot_be_written_leaves_no_spent_refresh_token_behind() {
    struct FailingStore(InMemoryGitHubTokens);
    impl GitHubTokenStore for FailingStore {
        fn load(&self, cid: &CorrelationId) -> Result<Option<GitHubAuthorization>, CortexError> {
            self.0.load(cid)
        }
        fn save(&self, _: &GitHubAuthorization, cid: &CorrelationId) -> Result<(), CortexError> {
            Err(cortex_domain::github::error(SERVICE_FAILED, cid))
        }
        fn clear(&self, cid: &CorrelationId) -> Result<(), CortexError> {
            self.0.clear(cid)
        }
    }
    let store = Arc::new(FailingStore(InMemoryGitHubTokens::default()));
    store.0.put(GitHubAuthorization {
        login: "octocat".to_owned(),
        access_token: Secret::new(ACCESS),
        refresh_token: Some(Secret::new(REFRESH)),
        access_expires_at: Some(Timestamp::from_unix_millis(1_000_000 + 30_000)),
        refresh_expires_at: None,
    });
    let api = Arc::new(FakeGitHub::default());
    api.add_installation(1, &[("metadata", "read")], vec![repo(10, "acme/widgets")]);
    api.push_refresh(Ok(FakeGitHub::grant(NEW_ACCESS, Some(NEW_REFRESH))));
    let service = GitHubService::new(GitHubDeps {
        api: api.clone(),
        store: store.clone(),
        browser: Arc::new(FakeBrowser::default()),
        clock: Arc::new(FakeClock::new(1_000_000)),
        ids: Arc::new(SequentialIds::new("corr")),
        log: Arc::new(RecordingLog::default()),
        pause: Arc::new(|_| {}),
        app_slug: String::new(),
    });

    service.repositories().unwrap();

    // The renewal worked and this run goes on; the record holding the spent refresh token is gone.
    assert!(store.0.kept().is_none());
    assert_eq!(service.status().unwrap().state, GitHubState::Connected);
}
