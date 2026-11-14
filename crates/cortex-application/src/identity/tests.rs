//! The account service over hand-written fakes: the browser attempt and its callbacks, linking and removing
//! sign-in methods, renewal of the session, signing out, and what never reaches a log.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicUsize;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cortex_domain::identity::{Avatar, LinkedIdentity, LoopbackCallback, ProviderAvailability};
use cortex_domain::testing::{FakeClock, SequentialIds};

use super::*;
use crate::fixture::{RecordingLog, SequentialSecrets};

/// The first attempt's state and verifier: the service asks for the state first.
const STATE: &str = "secret-1";
const VERIFIER: &str = "secret-2";
const NOW: i64 = 1_800_000_000_000;
const USER: &str = "user-7f3a";
const NAME: &str = "Ada Lovelace";
const EMAIL: &str = "ada@example.com";
const CODE: &str = "the-auth-code";
const AVATAR: &str = "https://lh3.googleusercontent.com/a/photo=s96-c";

fn callback(query: &str) -> String {
    format!("{CALLBACK_PATH}{STATE}?{query}")
}

fn identity(id: &str, provider: Provider) -> LinkedIdentity {
    LinkedIdentity {
        identity_id: id.to_owned(),
        provider,
        email: Some(EMAIL.to_owned()),
    }
}

struct FakeProvider {
    calls: Mutex<Vec<String>>,
    availability: Mutex<ProviderAvailability>,
    user_id: Mutex<&'static str>,
    identities: Mutex<Vec<LinkedIdentity>>,
    failures: Mutex<HashMap<&'static str, &'static str>>,
    /// A call that waits here until the test lets it go on.
    gates: Mutex<HashMap<&'static str, mpsc::Receiver<()>>>,
    grants: AtomicUsize,
}

impl FakeProvider {
    fn fail(&self, call: &'static str, code: &'static str) {
        lock(&self.failures).insert(call, code);
    }

    /// Holds the next `call` until the returned sender sends.
    fn gate(&self, call: &'static str) -> mpsc::Sender<()> {
        let (open, wait) = mpsc::channel();
        lock(&self.gates).insert(call, wait);
        open
    }

    fn calls(&self) -> Vec<String> {
        lock(&self.calls).clone()
    }

    fn called(&self, call: &str) -> bool {
        self.calls()
            .iter()
            .any(|recorded| recorded.starts_with(call))
    }

    fn outcome(
        &self,
        call: &'static str,
        detail: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        lock(&self.calls).push(format!("{call} {detail}"));
        let gate = lock(&self.gates).remove(call);
        if let Some(wait) = gate {
            wait.recv().unwrap();
        }
        match lock(&self.failures).get(call) {
            Some(&code) => Err(CortexError::new(
                code,
                ErrorCategory::Integration,
                "fake",
                correlation_id,
            )),
            None => Ok(()),
        }
    }

    fn grant(&self) -> TokenGrant {
        let n = self.grants.fetch_add(1, Ordering::SeqCst) + 1;
        TokenGrant {
            access_token: Secret::new(format!("access-{n}")),
            refresh_token: Secret::new(format!("refresh-{n}")),
            expires_in_secs: 3600,
            user_id: lock(&self.user_id).to_string(),
        }
    }
}

impl IdentityProviderPort for FakeProvider {
    fn availability(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<ProviderAvailability, CortexError> {
        self.outcome("availability", "", correlation_id)?;
        Ok(*lock(&self.availability))
    }

    fn sign_in_url(&self, provider: Provider, redirect_uri: &str, code_challenge: &str) -> String {
        lock(&self.calls).push("sign_in_url".to_owned());
        format!(
            "https://auth.example/authorize?provider={}&redirect_to={redirect_uri}&code_challenge={code_challenge}",
            provider.as_str()
        )
    }

    fn link_url(
        &self,
        access_token: &Secret,
        provider: Provider,
        redirect_uri: &str,
        code_challenge: &str,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.outcome("link_url", access_token.expose(), correlation_id)?;
        Ok(format!(
            "https://auth.example/link?provider={}&redirect_to={redirect_uri}&code_challenge={code_challenge}",
            provider.as_str()
        ))
    }

    fn exchange(
        &self,
        code: &Secret,
        verifier: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError> {
        let detail = format!("{} {}", code.expose(), verifier.expose());
        self.outcome("exchange", &detail, correlation_id)?;
        Ok(self.grant())
    }

    fn refresh(
        &self,
        refresh_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<TokenGrant, CortexError> {
        self.outcome("refresh", refresh_token.expose(), correlation_id)?;
        Ok(self.grant())
    }

    fn profile(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<Profile, CortexError> {
        self.outcome("profile", access_token.expose(), correlation_id)?;
        Ok(Profile {
            user_id: lock(&self.user_id).to_string(),
            display_name: Some(NAME.to_owned()),
            email: Some(EMAIL.to_owned()),
            identities: lock(&self.identities).clone(),
            avatar_url: Some(AVATAR.to_owned()),
        })
    }

    fn unlink(
        &self,
        access_token: &Secret,
        identity_id: &str,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.outcome("unlink", access_token.expose(), correlation_id)?;
        lock(&self.identities).retain(|identity| identity.identity_id != identity_id);
        Ok(())
    }

    fn sign_out(
        &self,
        access_token: &Secret,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        self.outcome("sign_out", access_token.expose(), correlation_id)
    }
}

/// The requests the loopback listener receives, in order; once they run out it either times out at once or, when
/// holding, waits for the attempt to be cancelled.
#[derive(Default)]
struct Script {
    targets: Mutex<VecDeque<String>>,
    answers: Mutex<Vec<CallbackPage>>,
    hold: AtomicBool,
}

impl Script {
    fn push(&self, targets: &[String]) {
        lock(&self.targets).extend(targets.iter().cloned());
    }

    fn answers(&self) -> Vec<CallbackPage> {
        lock(&self.answers).clone()
    }
}

struct FakeLoopback(Arc<Script>);

impl LoopbackPort for FakeLoopback {
    fn listen(&self, _: &CorrelationId) -> Result<Box<dyn LoopbackCallback>, CortexError> {
        Ok(Box::new(FakeCallback(Arc::clone(&self.0))))
    }
}

struct FakeCallback(Arc<Script>);

impl LoopbackCallback for FakeCallback {
    fn redirect_base(&self) -> String {
        "http://127.0.0.1:49152".to_owned()
    }

    fn next(
        &mut self,
        _deadline: Instant,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<String>, CortexError> {
        let started = Instant::now();
        loop {
            if let Some(target) = lock(&self.0.targets).pop_front() {
                return Ok(Some(target));
            }
            if !self.0.hold.load(Ordering::SeqCst) || cancelled() {
                return Ok(None);
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "never cancelled"
            );
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn answer(&mut self, page: CallbackPage) {
        lock(&self.0.answers).push(page);
    }
}

/// Fetches pictures that are `PNG`, or fails with `failure` when it is set; counts the fetches.
#[derive(Default)]
struct FakeAvatars {
    fetches: Mutex<Vec<String>>,
    failure: Mutex<Option<&'static str>>,
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

impl AvatarPort for FakeAvatars {
    fn fetch(&self, url: &str, correlation_id: &CorrelationId) -> Result<Avatar, CortexError> {
        lock(&self.fetches).push(url.to_owned());
        match *lock(&self.failure) {
            Some(code) => Err(CortexError::new(
                code,
                ErrorCategory::Integration,
                "fake",
                correlation_id,
            )),
            None => Ok(Avatar {
                mime: "image/png",
                bytes: PNG.to_vec(),
            }),
        }
    }
}

#[derive(Default)]
struct FakeBrowser(Mutex<Vec<String>>);

impl FakeBrowser {
    fn opened(&self) -> Vec<String> {
        lock(&self.0).clone()
    }
}

impl BrowserPort for FakeBrowser {
    fn open(&self, url: &str, _: &CorrelationId) -> Result<(), CortexError> {
        lock(&self.0).push(url.to_owned());
        Ok(())
    }
}

#[derive(Default)]
struct FakeStore {
    session: Mutex<Option<Session>>,
    /// The error code each of `load`, `save` and `clear` fails with.
    failures: Mutex<HashMap<&'static str, &'static str>>,
    clears: AtomicUsize,
}

impl FakeStore {
    fn kept(&self) -> Option<Session> {
        lock(&self.session).clone()
    }

    fn fail(&self, call: &'static str, code: &'static str) {
        lock(&self.failures).insert(call, code);
    }

    fn outcome(&self, call: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        match lock(&self.failures).get(call) {
            Some(&code) => Err(CortexError::new(
                code,
                ErrorCategory::Integration,
                "fake",
                correlation_id,
            )),
            None => Ok(()),
        }
    }
}

impl SessionStore for FakeStore {
    fn load(&self, correlation_id: &CorrelationId) -> Result<Option<Session>, CortexError> {
        self.outcome("load", correlation_id)?;
        Ok(self.kept())
    }

    fn save(&self, session: &Session, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.outcome("save", correlation_id)?;
        *lock(&self.session) = Some(session.clone());
        Ok(())
    }

    fn clear(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        self.clears.fetch_add(1, Ordering::SeqCst);
        self.outcome("clear", correlation_id)?;
        *lock(&self.session) = None;
        Ok(())
    }
}

struct Harness {
    provider: Arc<FakeProvider>,
    store: Arc<FakeStore>,
    browser: Arc<FakeBrowser>,
    loopback: Arc<Script>,
    avatars: Arc<FakeAvatars>,
    log: Arc<RecordingLog>,
    service: Arc<IdentityService>,
}

/// Both providers on, and an account `USER` whose only method is Google.
fn harness() -> Harness {
    let provider = Arc::new(FakeProvider {
        calls: Mutex::default(),
        availability: Mutex::new(ProviderAvailability {
            google: true,
            github: true,
        }),
        user_id: Mutex::new(USER),
        identities: Mutex::new(vec![identity("g-1", Provider::Google)]),
        failures: Mutex::default(),
        gates: Mutex::default(),
        grants: AtomicUsize::new(0),
    });
    let store = Arc::new(FakeStore::default());
    let browser = Arc::new(FakeBrowser::default());
    let loopback = Arc::new(Script::default());
    let avatars = Arc::new(FakeAvatars::default());
    let log = Arc::new(RecordingLog::default());
    let service = Arc::new(IdentityService::new(IdentityDeps {
        provider: provider.clone(),
        store: store.clone(),
        browser: browser.clone(),
        loopback: Arc::new(FakeLoopback(Arc::clone(&loopback))),
        avatars: avatars.clone(),
        secrets: Arc::new(SequentialSecrets::default()),
        clock: Arc::new(FakeClock::new(NOW)),
        ids: Arc::new(SequentialIds::new("cid")),
        log: log.clone(),
    }));
    Harness {
        provider,
        store,
        browser,
        loopback,
        avatars,
        log,
        service,
    }
}

impl Harness {
    /// A session kept from an earlier run, whose access token has `left_millis` to live.
    fn signed_in(&self, left_millis: i64, identities: Vec<LinkedIdentity>) {
        *lock(&self.store.session) = Some(Session {
            access_token: Secret::new("old-access"),
            refresh_token: Secret::new("old-refresh"),
            expires_at: Timestamp::from_unix_millis(NOW + left_millis),
            profile: Profile {
                user_id: USER.to_owned(),
                display_name: Some(NAME.to_owned()),
                email: Some(EMAIL.to_owned()),
                identities,
                avatar_url: Some(AVATAR.to_owned()),
            },
        });
    }

    fn events(&self) -> Vec<&'static str> {
        self.log
            .records()
            .iter()
            .map(|record| record.event)
            .collect()
    }

    /// No log field carries a token, a code, the state, the verifier, a URL or anything about the person.
    fn assert_logs_are_clean(&self) {
        let records = self.log.records();
        assert!(!records.is_empty());
        for record in records {
            for (name, value) in &record.fields {
                let text = format!("{value:?}");
                for leak in [
                    "access", "refresh", CODE, "secret-", "http", USER, NAME, EMAIL, "g-1",
                ] {
                    assert!(!text.contains(leak), "{} {name}={text}", record.event);
                }
            }
        }
    }
}

const HOUR: i64 = 3_600_000;

fn wait_until(condition: impl Fn() -> bool) {
    let started = Instant::now();
    while !condition() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "timed out waiting"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_sign_in_keeps_the_session_and_the_browser_gets_the_challenge_but_never_the_verifier() {
    let h = harness();
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    let account = h.service.sign_in(Provider::GitHub).unwrap();

    assert_eq!(account.state, AccountState::SignedIn);
    assert!(account.remembered && !account.expired);
    assert_eq!(account.profile.as_ref().unwrap().user_id, USER);
    let opened = h.browser.opened();
    assert_eq!(opened.len(), 1);
    assert!(opened[0].contains(&format!("code_challenge={}", code_challenge_s256(VERIFIER))));
    assert!(opened[0].contains(&format!("http://127.0.0.1:49152{CALLBACK_PATH}{STATE}")));
    assert!(!opened[0].contains(VERIFIER));
    assert!(
        h.provider
            .calls()
            .contains(&format!("exchange {CODE} {VERIFIER}"))
    );
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    assert_eq!(h.loopback.answers(), [CallbackPage::Done]);
    assert_eq!(
        h.events(),
        ["identity.sign_in_started", "identity.sign_in_succeeded"]
    );
    assert!(!format!("{account:?}").contains("access-1"));
    h.assert_logs_are_clean();
}

#[test]
fn requests_that_are_not_the_callback_are_answered_not_found_and_the_real_one_still_signs_in() {
    let h = harness();
    h.loopback.push(&[
        "/favicon.ico".to_owned(),
        format!("{CALLBACK_PATH}{}?code=forged", "f".repeat(64)),
        callback(&format!("code={CODE}")),
    ]);

    h.service.sign_in(Provider::Google).unwrap();

    assert_eq!(
        h.loopback.answers(),
        [
            CallbackPage::NotFound,
            CallbackPage::NotFound,
            CallbackPage::Done
        ]
    );
    let exchanges: Vec<String> = h
        .provider
        .calls()
        .into_iter()
        .filter(|call| call.starts_with("exchange"))
        .collect();
    assert_eq!(exchanges, [format!("exchange {CODE} {VERIFIER}")]);
}

#[test]
fn a_callback_with_the_wrong_state_is_never_exchanged_and_the_attempt_times_out() {
    let h = harness();
    h.loopback
        .push(&[format!("{CALLBACK_PATH}secret-9?code=forged")]);

    let error = h.service.sign_in(Provider::Google).unwrap_err();

    assert_eq!(error.code(), "auth.timed_out");
    assert!(!h.provider.called("exchange"));
    assert!(h.store.kept().is_none());
    assert_eq!(
        h.events(),
        ["identity.sign_in_started", "identity.sign_in_failed"]
    );
}

#[test]
fn cancelling_ends_the_attempt_and_a_second_attempt_meanwhile_is_refused() {
    let h = harness();
    h.loopback.hold.store(true, Ordering::SeqCst);
    assert!(!h.service.cancel());

    let service = Arc::clone(&h.service);
    let waiting = thread::spawn(move || service.sign_in(Provider::Google));
    wait_until(|| !h.browser.opened().is_empty());

    assert_eq!(
        h.service.sign_in(Provider::GitHub).unwrap_err().code(),
        "auth.in_progress"
    );
    assert_eq!(
        h.service.link(Provider::GitHub).unwrap_err().code(),
        "auth.not_signed_in"
    );
    assert!(h.service.cancel());
    assert_eq!(
        waiting.join().unwrap().unwrap_err().code(),
        "auth.cancelled"
    );
    assert!(!h.service.cancel());
    assert_eq!(h.browser.opened().len(), 1);
    assert!(h.events().contains(&"identity.sign_in_cancelled"));
}

#[test]
fn a_provider_the_service_has_turned_off_is_refused_before_any_browser_opens() {
    let h = harness();
    lock(&h.provider.availability).github = false;

    let error = h.service.sign_in(Provider::GitHub).unwrap_err();

    assert_eq!(error.code(), "auth.provider_unavailable");
    assert!(h.browser.opened().is_empty());
}

#[test]
fn declining_at_the_provider_is_a_cancellation() {
    let h = harness();
    h.loopback.push(&[callback(
        "error=access_denied&error_description=The+user+denied",
    )]);

    let error = h.service.sign_in(Provider::Google).unwrap_err();

    assert_eq!(error.code(), "auth.cancelled");
    assert_eq!(h.loopback.answers(), [CallbackPage::Failed]);
    assert!(!h.provider.called("exchange"));
}

#[test]
fn a_failed_sign_in_keeps_the_session_already_there_and_a_successful_one_replaces_it() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("exchange", "auth.service_failed");
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    assert_eq!(
        h.service.sign_in(Provider::Google).unwrap_err().code(),
        "auth.service_failed"
    );
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "old-access");

    lock(&h.provider.failures).clear();
    *lock(&h.provider.user_id) = "user-other";
    h.loopback
        .push(&[format!("{CALLBACK_PATH}secret-3?code={CODE}")]);
    let account = h.service.sign_in(Provider::Google).unwrap();
    assert_eq!(account.profile.unwrap().user_id, "user-other");
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
}

#[test]
fn linking_a_provider_account_that_belongs_to_another_account_keeps_the_session() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.loopback.push(&[callback(
        "error=server_error&error_code=identity_already_exists",
    )]);

    let error = h.service.link(Provider::GitHub).unwrap_err();

    assert_eq!(error.code(), "auth.identity_in_use");
    assert!(h.provider.called("link_url old-access"));
    let account = h.service.status().unwrap();
    assert_eq!(account.state, AccountState::SignedIn);
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "old-access");
}

#[test]
fn linking_that_comes_back_with_another_account_is_rejected_and_keeps_the_session() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    *lock(&h.provider.user_id) = "user-other";
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    let error = h.service.link(Provider::GitHub).unwrap_err();

    assert_eq!(error.code(), "auth.account_mismatch");
    assert!(h.provider.called("sign_out access-1"));
    let kept = h.store.kept().unwrap();
    assert_eq!(
        (kept.access_token.expose(), kept.profile.user_id.as_str()),
        ("old-access", USER)
    );
    h.assert_logs_are_clean();
}

#[test]
fn linking_adds_the_method_to_the_same_account() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    lock(&h.provider.identities).push(identity("h-1", Provider::GitHub));
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    let account = h.service.link(Provider::GitHub).unwrap();

    assert_eq!(account.profile.unwrap().identities.len(), 2);
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    assert!(h.events().contains(&"identity.linked"));
}

#[test]
fn linking_a_provider_already_linked_is_refused_without_a_browser() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);

    let error = h.service.link(Provider::Google).unwrap_err();

    assert_eq!(error.code(), "auth.already_linked");
    assert!(h.browser.opened().is_empty());
}

#[test]
fn the_last_method_cannot_be_removed_and_the_service_is_not_asked() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);

    assert_eq!(
        h.service.unlink("g-1").unwrap_err().code(),
        "auth.last_method"
    );
    assert_eq!(
        h.service.unlink("x-9").unwrap_err().code(),
        "auth.identity_not_found"
    );
    assert!(!h.provider.called("unlink"));
}

#[test]
fn removing_a_method_refreshes_the_profile() {
    let h = harness();
    let both = vec![
        identity("g-1", Provider::Google),
        identity("h-1", Provider::GitHub),
    ];
    h.signed_in(HOUR, both.clone());
    *lock(&h.provider.identities) = both;

    let account = h.service.unlink("h-1").unwrap();

    assert_eq!(
        account.profile.unwrap().identities,
        [identity("g-1", Provider::Google)]
    );
    assert_eq!(h.store.kept().unwrap().profile.identities.len(), 1);
    assert!(h.events().contains(&"identity.unlinked"));
}

#[test]
fn a_session_about_to_expire_is_renewed_when_read() {
    let h = harness();
    h.signed_in(30_000, vec![identity("g-1", Provider::Google)]);

    let account = h.service.status().unwrap();

    assert_eq!(account.state, AccountState::SignedIn);
    assert!(h.provider.called("refresh old-refresh"));
    let kept = h.store.kept().unwrap();
    assert_eq!(kept.refresh_token.expose(), "refresh-1");
    assert_eq!(kept.expires_at.as_unix_millis(), NOW + HOUR);
}

#[test]
fn a_renewal_the_service_refuses_signs_out_and_says_so_once() {
    let h = harness();
    h.signed_in(-1, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("refresh", "auth.session_expired");

    let account = h.service.status().unwrap();

    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedOut, true)
    );
    assert!(h.store.kept().is_none());
    let again = h.service.status().unwrap();
    assert_eq!(
        (again.state, again.expired),
        (AccountState::SignedOut, false)
    );
    assert!(h.events().contains(&"identity.session_expired"));
}

#[test]
fn a_renewal_that_cannot_reach_the_service_keeps_the_session() {
    let h = harness();
    h.signed_in(-1, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("refresh", "auth.unreachable");

    let account = h.service.status().unwrap();

    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedIn, false)
    );
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "old-access");
}

#[test]
fn signing_out_removes_the_session_even_when_the_service_fails() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("sign_out", "auth.unreachable");

    let account = h.service.sign_out().unwrap();

    assert_eq!(account.state, AccountState::SignedOut);
    assert!(h.provider.called("sign_out old-access"));
    assert!(h.store.kept().is_none());
    assert_eq!(h.store.clears.load(Ordering::SeqCst), 1);
    let record = h.log.records().pop().unwrap();
    assert_eq!(record.event, "identity.signed_out");
    assert!(format!("{:?}", record.fields).contains("auth.unreachable"));
    h.assert_logs_are_clean();
}

#[test]
fn a_session_the_store_cannot_keep_lasts_for_this_run_only() {
    // auth.not_saved: the store has nowhere to keep it (no data directory).
    for code in ["auth.vault_unavailable", "auth.not_saved"] {
        let h = harness();
        h.store.fail("save", code);
        h.loopback.push(&[callback(&format!("code={CODE}"))]);

        let account = h.service.sign_in(Provider::Google).unwrap();

        assert_eq!(
            (account.state, account.remembered),
            (AccountState::SignedIn, false),
            "{code}"
        );
        assert!(h.store.kept().is_none());
        let again = h.service.status().unwrap();
        assert_eq!(
            (again.state, again.remembered),
            (AccountState::SignedIn, false),
            "{code}"
        );
        assert!(h.events().contains(&"identity.session_not_remembered"));
        h.assert_logs_are_clean();
    }
}

#[test]
fn a_session_the_service_rejects_while_unlinking_is_ended_here() {
    let h = harness();
    let both = vec![
        identity("g-1", Provider::Google),
        identity("h-1", Provider::GitHub),
    ];
    h.signed_in(HOUR, both.clone());
    *lock(&h.provider.identities) = both;
    h.provider.fail("unlink", "auth.session_expired");

    assert_eq!(
        h.service.unlink("h-1").unwrap_err().code(),
        "auth.session_expired"
    );

    assert!(h.store.kept().is_none());
    let account = h.service.status().unwrap();
    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedOut, true)
    );
    assert!(!h.service.status().unwrap().expired);
    assert!(h.events().contains(&"identity.session_expired"));
}

#[test]
fn a_session_the_service_rejects_when_reread_after_unlinking_is_ended_here() {
    let h = harness();
    let both = vec![
        identity("g-1", Provider::Google),
        identity("h-1", Provider::GitHub),
    ];
    h.signed_in(HOUR, both.clone());
    *lock(&h.provider.identities) = both;
    h.provider.fail("profile", "auth.session_expired");

    assert_eq!(
        h.service.unlink("h-1").unwrap_err().code(),
        "auth.session_expired"
    );

    assert!(h.store.kept().is_none());
    let account = h.service.status().unwrap();
    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedOut, true)
    );
}

#[test]
fn a_session_the_service_rejects_while_linking_is_ended_here_without_a_browser() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("link_url", "auth.session_expired");

    assert_eq!(
        h.service.link(Provider::GitHub).unwrap_err().code(),
        "auth.session_expired"
    );

    assert!(h.browser.opened().is_empty());
    assert!(h.store.kept().is_none());
    let account = h.service.status().unwrap();
    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedOut, true)
    );
    assert!(h.events().contains(&"identity.session_expired"));
}

#[test]
fn a_sign_in_after_the_session_ended_is_not_reported_as_expired() {
    let h = harness();
    h.signed_in(-1, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("refresh", "auth.session_expired");
    assert_eq!(
        h.service.link(Provider::GitHub).unwrap_err().code(),
        "auth.session_expired"
    );
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    h.service.sign_in(Provider::Google).unwrap();

    let account = h.service.status().unwrap();
    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedIn, false)
    );
}

#[test]
fn cancelling_before_the_browser_opens_never_opens_it() {
    for call in ["availability", "link_url"] {
        let h = harness();
        h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
        let open = h.provider.gate(call);
        let service = Arc::clone(&h.service);
        let waiting = thread::spawn(move || {
            if call == "link_url" {
                service.link(Provider::GitHub)
            } else {
                service.sign_in(Provider::GitHub)
            }
        });
        wait_until(|| h.provider.called(call));

        assert!(h.service.cancel());
        open.send(()).unwrap();

        assert_eq!(
            waiting.join().unwrap().unwrap_err().code(),
            "auth.cancelled",
            "{call}"
        );
        assert!(h.browser.opened().is_empty(), "{call}");
        assert!(h.events().contains(&"identity.sign_in_cancelled"));
        assert_eq!(h.store.kept().unwrap().access_token.expose(), "old-access");
    }
}

#[test]
fn a_sign_out_whose_record_cannot_be_removed_still_signs_out_this_run() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.store.fail("clear", "storage.remove_failed");

    assert_eq!(
        h.service.sign_out().unwrap_err().code(),
        "storage.remove_failed"
    );

    assert_eq!(h.service.status().unwrap().state, AccountState::SignedOut);
    assert!(h.events().contains(&"identity.signed_out"));
}

#[test]
fn a_saved_session_that_cannot_be_read_does_not_block_signing_in_again() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.store.fail("load", "auth.session_unreadable");

    let account = h.service.status().unwrap();

    assert_eq!(
        (account.state, account.expired),
        (AccountState::SignedOut, false)
    );
    assert_eq!(h.store.clears.load(Ordering::SeqCst), 0);
    assert!(h.events().contains(&"identity.session_unreadable"));
    h.loopback.push(&[callback(&format!("code={CODE}"))]);
    assert_eq!(
        h.service.sign_in(Provider::Google).unwrap().state,
        AccountState::SignedIn
    );
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    h.assert_logs_are_clean();
}

#[test]
fn switching_accounts_keeps_the_new_session_and_revokes_the_old_one() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    *lock(&h.provider.user_id) = "user-other";
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    // Not read before signing in: the kept session is still found and revoked.
    let account = h.service.sign_in(Provider::GitHub).unwrap();

    assert_eq!(account.profile.unwrap().user_id, "user-other");
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    assert!(h.provider.called("sign_out old-access"));
    assert!(!h.provider.called("sign_out access-1"));
    assert_eq!(
        h.events(),
        ["identity.sign_in_started", "identity.sign_in_succeeded"]
    );
}

#[test]
fn switching_away_from_an_expired_session_renews_it_before_revoking_it() {
    let h = harness();
    h.signed_in(-HOUR, vec![identity("g-1", Provider::Google)]);
    *lock(&h.provider.user_id) = "user-other";
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    let account = h.service.sign_in(Provider::GitHub).unwrap();

    assert_eq!(account.profile.unwrap().user_id, "user-other");
    // access-1 is the new session; access-2 is the old one renewed only to be revoked.
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    assert!(h.provider.called("refresh old-refresh"));
    assert!(h.provider.called("sign_out access-2"));
    assert!(!h.provider.called("sign_out old-access"));
    assert!(
        !h.events()
            .contains(&"identity.previous_session_not_revoked")
    );
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    h.assert_logs_are_clean();
}

#[test]
fn an_old_session_the_service_will_not_revoke_does_not_fail_the_switch() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.service.status().unwrap();
    h.provider.fail("sign_out", "auth.session_expired");
    h.loopback.push(&[callback(&format!("code={CODE}"))]);

    let account = h.service.sign_in(Provider::Google).unwrap();

    assert_eq!(account.state, AccountState::SignedIn);
    assert_eq!(h.store.kept().unwrap().access_token.expose(), "access-1");
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    let revoke = h
        .log
        .records()
        .into_iter()
        .find(|record| record.event == "identity.previous_session_not_revoked")
        .unwrap();
    assert_eq!(
        format!("{:?}", revoke.fields)
            .matches("auth.session_expired")
            .count(),
        1
    );
    h.assert_logs_are_clean();
}

#[test]
fn the_picture_is_a_data_uri_fetched_once_and_none_when_signed_out() {
    let signed_out = harness();
    assert_eq!(signed_out.service.avatar().unwrap(), None);
    assert!(lock(&signed_out.avatars.fetches).is_empty());

    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);

    let uri = h.service.avatar().unwrap().unwrap();

    assert_eq!(uri, "data:image/png;base64,iVBORw0KGgo=");
    assert_eq!(h.service.avatar().unwrap().as_deref(), Some(uri.as_str()));
    assert_eq!(*lock(&h.avatars.fetches), [AVATAR]);
}

#[test]
fn a_picture_that_cannot_be_fetched_is_none_and_logged_by_code_only() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    *lock(&h.avatars.failure) = Some("auth.avatar_unavailable");

    assert_eq!(h.service.avatar().unwrap(), None);
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    assert_eq!(h.events(), ["identity.avatar_unavailable"]);
    assert!(format!("{:?}", h.log.records()[0].fields).contains("auth.avatar_unavailable"));
    h.assert_logs_are_clean();

    // Not cached: the next call tries again.
    *lock(&h.avatars.failure) = None;
    assert!(h.service.avatar().unwrap().is_some());
    assert_eq!(lock(&h.avatars.fetches).len(), 2);
}

#[test]
fn base64_matches_rfc_4648() {
    for (bytes, text) in [
        (&b""[..], ""),
        (b"f", "Zg=="),
        (b"fo", "Zm8="),
        (b"foo", "Zm9v"),
        (b"foob", "Zm9vYg=="),
        (b"fooba", "Zm9vYmE="),
        (b"foobar", "Zm9vYmFy"),
        (b"\xff\xfe\xfd", "//79"),
    ] {
        assert_eq!(base64(bytes), text);
    }
}

#[test]
fn a_profile_kept_by_an_older_build_is_read_again_once_per_run_and_kept() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    let mut older = lock(&h.store.session).clone().unwrap();
    older.profile.avatar_url = None;
    *lock(&h.store.session) = Some(older);

    let account = h.service.status().unwrap();
    assert_eq!(account.state, AccountState::SignedIn);
    assert_eq!(
        h.store.kept().unwrap().profile.avatar_url.as_deref(),
        Some(AVATAR),
        "the picture the service has now is kept"
    );
    assert!(h.service.avatar().unwrap().is_some());

    h.service.status().unwrap();
    let reads = h
        .provider
        .calls()
        .iter()
        .filter(|call| call.starts_with("profile"))
        .count();
    assert_eq!(reads, 1, "read once per run");
}

#[test]
fn offline_the_kept_profile_stays_and_it_is_not_read_again_on_every_status() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("profile", "auth.unreachable");

    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    let reads = h
        .provider
        .calls()
        .iter()
        .filter(|call| call.starts_with("profile"))
        .count();
    assert_eq!(reads, 1);
}

#[test]
fn a_session_the_service_rejects_when_the_profile_is_read_again_signs_out() {
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    h.provider.fail("profile", "auth.session_expired");

    let account = h.service.status().unwrap();
    assert_eq!(account.state, AccountState::SignedOut);
    assert!(account.expired);
    assert!(h.store.kept().is_none());
}

/// Signing out and disconnecting GitHub are different authorizations: each leaves the other as it was.
#[test]
fn signing_out_leaves_the_github_connection_and_disconnecting_it_leaves_the_account() {
    use cortex_domain::github::GitHubAuthorization;
    use cortex_domain::testing::{FakeGitHub, InMemoryGitHubTokens};

    use crate::github::{GitHubDeps, GitHubService, GitHubState};

    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    let tokens = Arc::new(InMemoryGitHubTokens::default());
    tokens.put(GitHubAuthorization {
        login: "octocat".to_owned(),
        access_token: Secret::new("ghu_ACCESS0123456789abcdefABCDEF"),
        refresh_token: None,
        access_expires_at: None,
        refresh_expires_at: None,
    });
    let github = GitHubService::new(GitHubDeps {
        api: Arc::new(FakeGitHub::default()),
        store: tokens.clone(),
        browser: Arc::new(FakeBrowser::default()),
        clock: Arc::new(FakeClock::new(NOW)),
        ids: Arc::new(SequentialIds::new("gh")),
        log: Arc::new(RecordingLog::default()),
        pause: Arc::new(|_| {}),
        app_slug: String::new(),
    });
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    assert_eq!(github.status().unwrap().state, GitHubState::Connected);

    h.service.sign_out().unwrap();
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedOut);
    assert_eq!(github.status().unwrap().state, GitHubState::Connected);
    assert!(tokens.kept().is_some());

    // The other way round, with a fresh account (the first one is signed out now).
    let h = harness();
    h.signed_in(HOUR, vec![identity("g-1", Provider::Google)]);
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    github.disconnect().unwrap();
    assert_eq!(github.status().unwrap().state, GitHubState::NotConnected);
    assert_eq!(h.service.status().unwrap().state, AccountState::SignedIn);
    assert!(h.store.kept().is_some());
}
