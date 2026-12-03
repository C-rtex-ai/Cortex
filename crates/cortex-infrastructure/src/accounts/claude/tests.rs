//! Cases ported from ccswap's `tests/test_oauth.py` and `tests/test_session.py`
//! (MIT, see `third_party/ccswap/LICENSE`), against a simulated provider.

use std::fs;

use cortex_domain::accounts::{AuthState, QuotaFailureKind};

use super::super::testing::{World, cid, now};
use super::*;

const USAGE: &str = r#"{"five_hour":{"utilization":42.0,"resets_at":"2027-01-15T12:00:00Z"},
    "seven_day":{"utilization":7,"resets_at":"2027-01-20T12:00:00.5+00:00"},
    "limits":[{"scope":{"model":{"display_name":"Fable"}},"percent":100}]}"#;
const GRANT: &str =
    r#"{"access_token":"access-2","refresh_token":"refresh-2","expires_in":3600,"scope":"a b"}"#;

fn accounts(world: &World) -> ClaudeAccounts {
    ClaudeAccounts::new(
        world.runtime("claude-code"),
        world.machine(),
        world.http.clone(),
    )
}

/// Writes a sign-in to `directory` whose token ends `seconds` from now.
fn sign_in(directory: &Path, seconds: i64) {
    fs::create_dir_all(directory).unwrap();
    let expires = now().as_unix_millis() + seconds * 1000;
    fs::write(
        directory.join(CREDENTIALS_FILE),
        format!(
            r#"{{"claudeAiOauth":{{"accessToken":"access-1","refreshToken":"refresh-1","expiresAt":{expires},"subscriptionType":"max"}},"other":true}}"#
        ),
    )
    .unwrap();
}

fn stored(directory: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(directory.join(CREDENTIALS_FILE)).unwrap()).unwrap()
}

#[test]
fn the_quota_of_an_account_is_its_two_windows_and_the_model_ones() {
    let world = World::new();
    let home = world.root().join("claude-code/work");
    sign_in(&home, 3600);
    world.http.answer(200, USAGE);

    let reading = accounts(&world)
        .quota(Some(&home), true, now(), &cid())
        .unwrap();

    let windows: Vec<_> = reading
        .windows
        .iter()
        .map(|window| (window.label(), window.used_percent()))
        .collect();
    assert_eq!(
        windows,
        [
            ("5h".to_owned(), 42.0),
            ("Weekly".to_owned(), 7.0),
            ("Fable".to_owned(), 100.0)
        ]
    );
    assert_eq!(
        reading.windows[0].resets_at(),
        Timestamp::parse_rfc3339("2027-01-15T12:00:00Z")
    );
    assert_eq!(reading.plan.as_deref(), Some("max"));
    let sent = world.http.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].url, USAGE_URL);
    assert_eq!(sent[0].authorization.as_deref(), Some("Bearer access-1"));
}

#[test]
fn a_half_reading_is_refused_and_an_absent_window_is_not() {
    let read = |body| parse_usage(body, None, now()).map(|reading| reading.windows.len());
    assert_eq!(
        read(r#"{"five_hour":null,"seven_day":{"utilization":1}}"#).unwrap(),
        1
    );
    assert_eq!(
        read(r#"{"five_hour":{"utilization":null},"seven_day":{"utilization":1}}"#).unwrap(),
        1
    );
    for bad in [
        r#"{"five_hour":{"resets_at":"x"},"seven_day":{"utilization":1}}"#,
        r#"{"five_hour":{"utilization":"9"},"seven_day":{"utilization":1}}"#,
        r#"{"five_hour":{"utilization":-1},"seven_day":{"utilization":1}}"#,
        r#"{"five_hour":3}"#,
        r#"{}"#,
        "<html>",
    ] {
        assert_eq!(
            read(bad).unwrap_err().kind,
            QuotaFailureKind::Unavailable,
            "{bad}"
        );
    }
}

#[test]
fn an_ended_token_is_renewed_and_saved_before_it_is_used() {
    let world = World::new();
    let home = world.root().join("claude-code/work");
    sign_in(&home, 60);
    world.http.answer(200, GRANT);
    world.http.answer(200, USAGE);

    accounts(&world)
        .quota(Some(&home), true, now(), &cid())
        .unwrap();

    let sent = world.http.sent();
    assert_eq!(sent[0].url, TOKEN_URL);
    assert_eq!(sent[0].body.as_ref().unwrap()["refresh_token"], "refresh-1");
    assert_eq!(sent[1].authorization.as_deref(), Some("Bearer access-2"));
    let saved = stored(&home);
    assert_eq!(saved["claudeAiOauth"]["refreshToken"], "refresh-2");
    assert_eq!(saved["claudeAiOauth"]["subscriptionType"], "max");
    assert_eq!(saved["other"], true);
}

#[test]
fn a_token_the_provider_turns_down_is_renewed_once() {
    let world = World::new();
    let home = world.root().join("claude-code/work");
    sign_in(&home, 3600);
    world.http.answer(401, "{}");
    world.http.answer(200, GRANT);
    world.http.answer(401, "{}");

    let failure = accounts(&world)
        .quota(Some(&home), true, now(), &cid())
        .unwrap_err();

    assert_eq!(failure.kind, QuotaFailureKind::Expired);
    assert_eq!(world.http.sent().len(), 3, "no renewal loop");
}

#[test]
fn a_default_or_running_sign_in_is_never_renewed() {
    let world = World::new();
    let default = world.user_home().join(".claude");
    sign_in(&default, -10);
    let home = world.root().join("claude-code/work");
    sign_in(&home, -10);
    let accounts = accounts(&world);

    for (home, may_refresh) in [(None, true), (Some(home.as_path()), false)] {
        let failure = accounts
            .quota(home, may_refresh, now(), &cid())
            .unwrap_err();
        assert_eq!(failure.kind, QuotaFailureKind::Expired);
    }
    assert!(world.http.sent().is_empty());
    assert_eq!(
        stored(&default)["claudeAiOauth"]["refreshToken"],
        "refresh-1"
    );
}

#[test]
fn only_a_rejected_grant_ends_a_sign_in() {
    for (status, body, kind) in [
        (
            400,
            r#"{"error":"invalid_grant"}"#,
            QuotaFailureKind::LoginRequired,
        ),
        (
            401,
            r#"{"error":"invalid_client"}"#,
            QuotaFailureKind::Unavailable,
        ),
        (
            400,
            r#"{"message":"invalid_grant"}"#,
            QuotaFailureKind::Unavailable,
        ),
        (
            500,
            r#"{"error":"invalid_grant"}"#,
            QuotaFailureKind::Unavailable,
        ),
        (429, "", QuotaFailureKind::RateLimited),
    ] {
        let world = World::new();
        let home = world.root().join("claude-code/work");
        sign_in(&home, -10);
        world.http.answer(status, body);

        let failure = accounts(&world)
            .quota(Some(&home), true, now(), &cid())
            .unwrap_err();

        assert_eq!(failure.kind, kind, "{status} {body}");
        assert_eq!(stored(&home)["claudeAiOauth"]["refreshToken"], "refresh-1");
    }
}

#[test]
fn limits_and_refusals_of_the_usage_endpoint_are_told_apart() {
    let world = World::new();
    let home = world.root().join("claude-code/work");
    sign_in(&home, 3600);
    world.http.answer(429, "");
    world.http.answer(
        403,
        r#"{"error":{"details":{"error_code":"oauth_not_allowed_for_organization"}}}"#,
    );
    let accounts = accounts(&world);
    let read = || {
        accounts
            .quota(Some(&home), true, now(), &cid())
            .unwrap_err()
    };

    let limited = read();
    assert_eq!(limited.kind, QuotaFailureKind::RateLimited);
    assert_eq!(limited.retry_after_seconds, Some(120));
    assert!(read().message.contains("organization"));
    assert!(read().message.contains("offline"));
}

#[test]
fn the_probe_tells_the_states_of_a_sign_in_apart() {
    let world = World::new();
    let home = world.root().join("claude-code/work");
    let accounts = accounts(&world);
    let auth = |home| accounts.probe(home, now(), &cid()).auth;
    assert_eq!(auth(Some(&home)), AuthState::SignedOut);
    assert_eq!(auth(None), AuthState::Unknown);
    sign_in(&home, 3600);
    fs::write(
        home.join(STATE_FILE),
        r#"{"oauthAccount":{"emailAddress":"dev@example.com"}}"#,
    )
    .unwrap();

    let probe = accounts.probe(Some(&home), now(), &cid());

    assert_eq!(probe.auth, AuthState::SignedIn);
    assert_eq!(probe.email.as_deref(), Some("dev@example.com"));
    assert_eq!(probe.plan.as_deref(), Some("max"));
    assert!(!probe.fingerprint.unwrap().contains("refresh-1"));
    sign_in(&home, 10);
    assert_eq!(auth(Some(&home)), AuthState::Expired);
}

#[test]
fn a_home_shares_the_setup_but_not_the_login_or_the_status_line() {
    let world = World::new();
    let default = world.user_home().join(".claude");
    sign_in(&default, 3600);
    fs::write(
        default.join(SETTINGS_FILE),
        r#"{"model":"opus","statusLine":{"command":"x"},"apiKeyHelper":"y","env":{"ANTHROPIC_API_KEY":"k","A":"1"}}"#,
    )
    .unwrap();
    fs::write(default.join("CLAUDE.md"), "be brief").unwrap();
    fs::create_dir_all(default.join("skills/mine")).unwrap();
    fs::write(
        world.user_home().join(STATE_FILE),
        r#"{"theme":"light","oauthAccount":{"emailAddress":"me@example.com"},"mcpServers":{"docs":{"command":"docs"}}}"#,
    )
    .unwrap();
    let home = world.root().join("claude-code/work");
    let accounts = accounts(&world);

    accounts.prepare_home(&home, &cid()).unwrap();

    let settings: Value =
        serde_json::from_str(&fs::read_to_string(home.join(SETTINGS_FILE)).unwrap()).unwrap();
    assert_eq!(settings, json!({"model":"opus","env":{"A":"1"}}));
    let state: Value =
        serde_json::from_str(&fs::read_to_string(home.join(STATE_FILE)).unwrap()).unwrap();
    assert_eq!(
        state,
        json!({"hasCompletedOnboarding":true,"theme":"light","mcpServers":{"docs":{"command":"docs"}}})
    );
    assert!(home.join("skills/mine").is_dir() && home.join("CLAUDE.md").is_file());
    assert!(!home.join(CREDENTIALS_FILE).exists());

    // What the account's own sign-in wrote survives the next preparation.
    fs::write(
        home.join(STATE_FILE),
        r#"{"oauthAccount":{"emailAddress":"work@example.com"},"mcpServers":{"own":{}}}"#,
    )
    .unwrap();
    accounts.prepare_home(&home, &cid()).unwrap();
    let state: Value =
        serde_json::from_str(&fs::read_to_string(home.join(STATE_FILE)).unwrap()).unwrap();
    assert_eq!(state["oauthAccount"]["emailAddress"], "work@example.com");
    assert!(state["mcpServers"]["own"].is_object() && state["mcpServers"]["docs"].is_object());

    accounts.remove_home(&home, &cid()).unwrap();
    assert!(default.join("skills/mine").is_dir() && default.join(CREDENTIALS_FILE).exists());
}

#[test]
fn signing_in_opens_claude_in_the_account_home_without_the_keys_cortex_has() {
    let world = World::new();
    world.set_variable("ANTHROPIC_API_KEY", "sk-test");
    let home = world.root().join("claude-code/work");

    accounts(&world).login(&home, &cid()).unwrap();

    let opened = world.window.opened();
    assert_eq!(opened[0].args, ["auth", "login"]);
    assert_eq!(
        opened[0].environment,
        [
            ("CLAUDE_CONFIG_DIR".to_owned(), home.display().to_string()),
            ("ANTHROPIC_API_KEY".to_owned(), String::new()),
        ]
    );
}

/// Asks Anthropic with this machine's own login, as the CLI usage page does;
/// prints the windows only. Run by hand:
/// `cargo test -p cortex-infrastructure the_default_login_of_this_machine -- --ignored --nocapture`.
#[test]
#[ignore = "reads the real login of this machine and asks Anthropic"]
fn the_default_login_of_this_machine_is_read_live() {
    let world = World::new();
    let machine = AccountMachine {
        user_home: std::env::var_os("USERPROFILE").expect("a home").into(),
        variables: std::sync::Arc::new(|name: &str| std::env::var(name).ok()),
        ..world.machine()
    };
    let accounts = ClaudeAccounts::new(
        world.runtime("claude-code"),
        machine,
        std::sync::Arc::new(crate::accounts::HttpsAccounts::default()),
    );
    let real_now = Timestamp::from_unix_millis(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
    );

    let reading = accounts.quota(None, false, real_now, &cid()).unwrap();

    for window in &reading.windows {
        println!(
            "{}: {}% used, resets {:?}",
            window.label(),
            window.used_percent(),
            window.resets_at().map(|at| at.to_rfc3339())
        );
    }
    println!("plan: {:?}", reading.plan);
    assert!(!reading.windows.is_empty());
}
