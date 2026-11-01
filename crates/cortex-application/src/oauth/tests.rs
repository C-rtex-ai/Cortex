//! The authorization server through the Cortex API over the Domain fakes:
//! `FakeClock` moves time, `SequentialSecrets` makes every secret
//! `secret-<n>` (so a test can tell that none of them reached the log).

use std::collections::BTreeMap;

use cortex_domain::agent::InteractionMode;
use cortex_domain::permission::CallerKind;
use cortex_domain::ports::{ClockPort, LogValue};
use serde_json::{Value, json};

use super::*;
use crate::fixture::{Fixture, MCP_ENDPOINT, PUBLIC_URL, USER_TOKEN};
use crate::{CallContext, Caller, CreateAgentRequest};

const REDIRECT: &str = "https://chatgpt.com/connector/oauth/callback";
/// The example of RFC 7636, appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const SECOND: i64 = 1000;
const MINUTE: i64 = 60 * SECOND;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

// ------------------------------------------------------------------- setup --

fn registration(method: Option<&str>) -> ClientRegistration {
    ClientRegistration {
        client_name: Some("ChatGPT".to_owned()),
        redirect_uris: vec![REDIRECT.to_owned()],
        token_endpoint_auth_method: method.map(str::to_owned),
    }
}

fn register(fixture: &Fixture, method: Option<&str>) -> RegisteredClient {
    fixture
        .api
        .register_oauth_client(registration(method))
        .unwrap()
}

fn authorization_request(client: &RegisteredClient) -> AuthorizationRequest {
    AuthorizationRequest {
        client_id: Some(client.client_id.clone()),
        redirect_uri: Some(REDIRECT.to_owned()),
        response_type: Some("code".to_owned()),
        code_challenge: Some(CHALLENGE.to_owned()),
        code_challenge_method: Some("S256".to_owned()),
        state: Some("state-1".to_owned()),
        scope: Some("cortex".to_owned()),
        resource: Some(MCP_ENDPOINT.to_owned()),
    }
}

/// Opens an authorization request and returns what the wait page polls with.
fn begin(fixture: &Fixture, client: &RegisteredClient) -> Secret {
    match fixture
        .api
        .begin_oauth_authorization(authorization_request(client))
        .unwrap()
    {
        AuthorizationStart::Pending { request_id } => request_id,
        other => panic!("expected a pending request: {other:?}"),
    }
}

/// Approval with the code the wait page of `request_id` shows, typed as the
/// user would type it (lowercase, no hyphen).
fn with_code(fixture: &Fixture, request_id: &str) -> AuthorizationDecision {
    let user_code = match fixture.api.oauth_authorization_outcome(request_id) {
        Ok(AuthorizationOutcome::Waiting(waiting)) => {
            waiting.user_code.replace('-', "").to_ascii_lowercase()
        }
        _ => "ABCD-EFGH".to_owned(),
    };
    AuthorizationDecision::Approve { user_code }
}

fn approve(fixture: &Fixture, request_id: &Secret) {
    fixture
        .api
        .decide_oauth_authorization(request_id.expose(), with_code(fixture, request_id.expose()))
        .unwrap();
}

fn outcome(fixture: &Fixture, request_id: &Secret) -> AuthorizationOutcome {
    fixture
        .api
        .oauth_authorization_outcome(request_id.expose())
        .unwrap()
}

fn granted_code(fixture: &Fixture, request_id: &Secret) -> Secret {
    match outcome(fixture, request_id) {
        AuthorizationOutcome::Redirect(ClientRedirect {
            outcome: RedirectOutcome::Granted { code },
            ..
        }) => code,
        other => panic!("expected a code: {other:?}"),
    }
}

/// A request approved by the user, as far as the code.
fn approved_code(fixture: &Fixture, client: &RegisteredClient) -> Secret {
    let request_id = begin(fixture, client);
    approve(fixture, &request_id);
    granted_code(fixture, &request_id)
}

/// How a client authenticates at the token endpoint, as it registered.
fn client_auth(client: &RegisteredClient) -> ClientAuth {
    let id = client.client_id.clone();
    match client.token_endpoint_auth_method {
        ClientAuthMethod::None => ClientAuth {
            client_id: Some(id),
            ..ClientAuth::default()
        },
        ClientAuthMethod::ClientSecretPost => ClientAuth {
            client_id: Some(id),
            client_secret: client.client_secret.clone(),
            basic: None,
        },
        ClientAuthMethod::ClientSecretBasic => ClientAuth {
            client_id: None,
            client_secret: None,
            basic: Some((id, client.client_secret.clone().unwrap())),
        },
    }
}

fn exchange_with(client: ClientAuth, code: &Secret) -> CodeExchange {
    CodeExchange {
        client,
        code: Some(code.clone()),
        redirect_uri: Some(REDIRECT.to_owned()),
        code_verifier: Some(Secret::new(VERIFIER)),
    }
}

fn code_exchange(client: &RegisteredClient, code: &Secret) -> CodeExchange {
    exchange_with(client_auth(client), code)
}

fn refresh_with(client: ClientAuth, token: &Secret) -> RefreshExchange {
    RefreshExchange {
        client,
        refresh_token: Some(token.clone()),
        scope: None,
    }
}

fn refresh(
    fixture: &Fixture,
    client: &RegisteredClient,
    token: &Secret,
) -> Result<IssuedTokens, CortexError> {
    fixture
        .api
        .refresh_oauth_token(refresh_with(client_auth(client), token))
}

/// The whole flow: register, request, approve, exchange.
fn connect(fixture: &Fixture, method: Option<&str>) -> (RegisteredClient, IssuedTokens) {
    let client = register(fixture, method);
    let code = approved_code(fixture, &client);
    let tokens = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code))
        .unwrap();
    (client, tokens)
}

fn authenticate(fixture: &Fixture, token: &Secret) -> Result<CallContext, CortexError> {
    fixture.api.authenticate(Origin::Mcp, Some(token.expose()))
}

fn code_of<T: std::fmt::Debug>(result: Result<T, CortexError>) -> &'static str {
    result.unwrap_err().code()
}

fn events_of(fixture: &Fixture, event_type: &str) -> Vec<Value> {
    fixture
        .bus
        .published()
        .into_iter()
        .filter(|event| event.event_type == event_type)
        .map(|event| event.payload)
        .collect()
}

fn logged(fixture: &Fixture, event: &str) -> Vec<LogRecord> {
    fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == event)
        .collect()
}

fn pending(fixture: &Fixture) -> Vec<PendingAuthorization> {
    fixture.api.pending_oauth_authorizations().unwrap()
}

// -------------------------------------------------------------------- PKCE --

#[test]
fn the_challenge_of_the_rfc_7636_example_is_reproduced() {
    assert_eq!(code_challenge_s256(VERIFIER), CHALLENGE);
    assert!(pkce_matches(CHALLENGE, VERIFIER));
    assert!(!pkce_matches(CHALLENGE, &VERIFIER.replace('d', "e")));
    assert!(!pkce_matches(CHALLENGE, ""));
}

#[test]
fn base64url_encodes_without_padding_and_with_the_url_safe_alphabet() {
    // RFC 4648 section 10, without the padding.
    for (input, expected) in [
        ("", ""),
        ("f", "Zg"),
        ("fo", "Zm8"),
        ("foo", "Zm9v"),
        ("foob", "Zm9vYg"),
        ("fooba", "Zm9vYmE"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(base64url(input.as_bytes()), expected, "{input:?}");
    }
    // 0xfb 0xff is `+/8=` in the standard alphabet.
    assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
    assert_eq!(base64url(&[0xff; 3]), "____");
    assert_eq!(base64url(&Sha256::digest(b"")).len(), 43);
}

#[test]
fn a_verifier_is_43_to_128_characters_of_the_unreserved_set() {
    assert!(is_code_verifier(VERIFIER));
    assert!(is_code_verifier(&"a".repeat(43)));
    assert!(is_code_verifier(&"a".repeat(128)));
    assert!(is_code_verifier(&format!("{}-._~", "a".repeat(40))));
    assert!(!is_code_verifier(&"a".repeat(42)));
    assert!(!is_code_verifier(&"a".repeat(129)));
    assert!(!is_code_verifier(&format!("{}+", "a".repeat(42))));
    assert!(!is_code_verifier(&format!("{} ", "a".repeat(42))));
    assert!(is_code_challenge(CHALLENGE));
    assert!(!is_code_challenge(&CHALLENGE[1..]));
    assert!(!is_code_challenge(&format!("{}=", &CHALLENGE[1..])));
}

// ------------------------------------------------------------ registration --

#[test]
fn a_registration_keeps_its_metadata_and_only_methods_with_a_secret_get_one() {
    let fixture = Fixture::with_mcp();

    let public = register(&fixture, None);
    let post = register(&fixture, Some("client_secret_post"));
    let basic = register(&fixture, Some("client_secret_basic"));
    let none = register(&fixture, Some("none"));

    assert_eq!(public.client_name, "ChatGPT");
    assert_eq!(public.redirect_uris, [REDIRECT]);
    assert_eq!(public.token_endpoint_auth_method, ClientAuthMethod::None);
    assert!(public.client_secret.is_none());
    assert!(none.client_secret.is_none());
    assert_eq!(public.client_id_issued_at, fixture.clock.now());
    assert!(post.client_secret.is_some());
    assert!(basic.client_secret.is_some());
    let ids = [&public, &post, &basic, &none].map(|client| client.client_id.as_str());
    assert!(
        ids.iter()
            .enumerate()
            .all(|(index, id)| !ids[..index].contains(id)),
        "every client has its own id"
    );
    // Nothing is stored for a client nobody approved.
    assert_eq!(fixture.oauth.saves(), 0);
    // Anyone can register: one record every 10 s, then the count left out.
    let registered = logged(&fixture, "oauth.client_registered");
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].level, LogLevel::Info);
    assert_eq!(
        registered[0].fields,
        [
            ("client_id", LogValue::from(public.client_id.as_str())),
            ("token_endpoint_auth_method", LogValue::from("none")),
        ]
    );
    fixture.clock.advance(10_000);
    register(&fixture, None);
    let registered = logged(&fixture, "oauth.client_registered");
    assert_eq!(registered.len(), 2);
    assert_eq!(
        registered[1].fields.last(),
        Some(&("unlogged_registrations", LogValue::from(3_u32)))
    );
}

#[test]
fn a_registration_without_a_name_gets_the_default_and_a_name_is_trimmed() {
    let fixture = Fixture::with_mcp();
    let named = |name: Option<&str>| ClientRegistration {
        client_name: name.map(str::to_owned),
        ..registration(None)
    };
    let long_name = "é".repeat(100);

    let names: Vec<_> = [
        named(None),
        named(Some("   ")),
        named(Some("  Claude  ")),
        named(Some(&long_name)),
    ]
    .into_iter()
    .map(|registration| fixture.api.register_oauth_client(registration).unwrap())
    .map(|client| client.client_name)
    .collect();

    assert_eq!(
        names,
        ["Unnamed client", "Unnamed client", "Claude", &long_name]
    );
}

#[test]
fn a_registration_that_breaks_a_rule_is_refused_with_the_error_of_rfc_7591() {
    let fixture = Fixture::with_mcp();
    let with_uris = |uris: Vec<String>| ClientRegistration {
        redirect_uris: uris,
        ..registration(None)
    };
    let with_name = |name: String| ClientRegistration {
        client_name: Some(name),
        ..registration(None)
    };
    let uri = |text: &str| with_uris(vec![text.to_owned()]);
    let redirect = "oauth.invalid_redirect_uri";
    let metadata = "oauth.invalid_client_metadata";
    let cases: Vec<(ClientRegistration, &str)> = vec![
        (with_uris(vec![]), redirect),
        (
            with_uris((0..6).map(|n| format!("https://c.example/{n}")).collect()),
            redirect,
        ),
        (
            uri(&format!("https://chatgpt.com/{}", "a".repeat(500))),
            redirect,
        ),
        (uri("http://chatgpt.com/cb"), redirect),
        (uri("https://chatgpt.com/cb#fragment"), redirect),
        (uri("javascript:alert(1)"), redirect),
        (
            with_uris(vec![
                "https://ok.example/cb".to_owned(),
                "ftp://x/y".to_owned(),
            ]),
            redirect,
        ),
        (with_name("n".repeat(101)), metadata),
        (with_name("bad\u{7}name".to_owned()), metadata),
        (registration(Some("private_key_jwt")), metadata),
        (registration(Some("")), metadata),
        (registration(Some("None")), metadata),
    ];
    for (case, code) in cases {
        let error = fixture.api.register_oauth_client(case.clone()).unwrap_err();
        assert_eq!(error.code(), code, "{case:?}");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.remediation().is_some());
    }
    assert!(fixture.api.oauth.lock().registered.is_empty());
    // Five URIs of 512 characters are the most that is accepted.
    let largest = ClientRegistration {
        redirect_uris: (0..5)
            .map(|n| format!("https://c.example/{n}{}", "a".repeat(512 - 20)))
            .collect(),
        ..registration(None)
    };
    assert_eq!(
        fixture
            .api
            .register_oauth_client(largest)
            .unwrap()
            .redirect_uris
            .len(),
        5
    );
}

#[test]
fn redirect_uris_are_https_or_loopback_http_without_fragment_or_user_information() {
    for accepted in [
        "https://chatgpt.com/connector/oauth/callback",
        "https://claude.ai/api/mcp/auth_callback",
        "https://example.com",
        "https://example.com?x=1",
        "https://example.com:8443/cb?x=1&y=2",
        "http://127.0.0.1/cb",
        "http://127.0.0.1:53682/callback",
        "http://localhost:3000/cb",
        "http://localhost",
    ] {
        assert_eq!(redirect_uri_problem(accepted), None, "{accepted}");
    }
    for refused in [
        "",
        "example.com/cb",
        "http://example.com/cb",
        "http://127.0.0.1.example.com/cb",
        "http://localhost.evil.example/cb",
        "http://[::1]/cb",
        "https://",
        "https:///cb",
        "https://user@example.com/cb",
        "https://chatgpt.com@evil.example/cb",
        "https://example.com/cb#x",
        "https://example.com:/cb",
        "https://example.com:80a/cb",
        "https://exa mple.com/cb",
        "https://example.com/c b",
        "https://example.com\\cb",
        "https://ex\u{e1}mple.com/cb",
        "https://example..com/cb",
        "HTTPS://example.com/cb",
        "custom-scheme://callback",
    ] {
        assert!(redirect_uri_problem(refused).is_some(), "{refused:?}");
    }
}

/// SEC-003: 32 registrations cannot push out one nobody approved yet; a full
/// table refuses newcomers until a registration has been idle for 10 minutes,
/// and one being authorized then still stays.
#[test]
fn a_full_table_refuses_newcomers_and_only_stale_idle_clients_make_room() {
    let fixture = Fixture::with_mcp();
    let first = register(&fixture, None);
    let second = register(&fixture, None);
    for _ in 0..30 {
        register(&fixture, None);
    }

    let refused = fixture
        .api
        .register_oauth_client(registration(None))
        .unwrap_err();
    assert_eq!(refused.code(), "oauth.temporarily_unavailable");
    assert_eq!(fixture.api.oauth.lock().registered.len(), 32);
    assert!(
        fixture
            .api
            .begin_oauth_authorization(authorization_request(&second))
            .is_ok(),
        "a pending registration survives the flood"
    );

    // Ten minutes on, the first one is being authorized when a newcomer
    // registers: the idle ones leave, the first one stays.
    fixture.clock.advance(10 * MINUTE);
    begin(&fixture, &first);
    register(&fixture, None);

    assert_eq!(fixture.api.oauth.lock().registered.len(), 2);
    assert!(
        fixture
            .api
            .begin_oauth_authorization(authorization_request(&first))
            .is_ok(),
        "a client with a request in progress stays"
    );
}

// ----------------------------------------------------------- authorization --

#[test]
fn an_unknown_client_or_a_redirect_uri_it_did_not_register_is_an_error_not_a_redirect() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request = |change: &dyn Fn(&mut AuthorizationRequest)| {
        let mut request = authorization_request(&client);
        change(&mut request);
        fixture.api.begin_oauth_authorization(request)
    };

    for result in [
        request(&|r| r.client_id = None),
        request(&|r| r.client_id = Some(String::new())),
        request(&|r| r.client_id = Some("nobody".to_owned())),
        request(&|r| r.redirect_uri = Some("https://evil.example/cb".to_owned())),
        request(&|r| r.redirect_uri = Some(format!("{REDIRECT}/"))),
        request(&|r| r.redirect_uri = Some(REDIRECT.to_uppercase())),
    ] {
        let error = result.unwrap_err();
        assert_eq!(error.code(), "oauth.unknown_client");
        assert_eq!(error.category(), ErrorCategory::User);
        assert!(error.remediation().is_some());
    }
    assert!(pending(&fixture).is_empty());
}

#[test]
fn a_request_without_a_redirect_uri_uses_the_only_one_the_client_registered() {
    let fixture = Fixture::with_mcp();
    let one = register(&fixture, None);
    let two = fixture
        .api
        .register_oauth_client(ClientRegistration {
            redirect_uris: vec![REDIRECT.to_owned(), "https://claude.ai/cb".to_owned()],
            ..registration(None)
        })
        .unwrap();
    let without = |client: &RegisteredClient| AuthorizationRequest {
        redirect_uri: None,
        ..authorization_request(client)
    };

    let started = fixture
        .api
        .begin_oauth_authorization(without(&one))
        .unwrap();
    let ambiguous = fixture.api.begin_oauth_authorization(without(&two));

    let AuthorizationStart::Pending { request_id } = started else {
        panic!("{started:?}");
    };
    assert_eq!(code_of(ambiguous), "oauth.unknown_client");
    approve(&fixture, &request_id);
    let code = granted_code(&fixture, &request_id);
    // The token request need not repeat what the request never said.
    let mut exchange = code_exchange(&one, &code);
    exchange.redirect_uri = None;
    assert!(fixture.api.exchange_oauth_code(exchange).is_ok());
}

#[test]
fn a_fault_in_the_request_sends_the_browser_back_with_the_rfc_error_and_the_state() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let refused = |change: &dyn Fn(&mut AuthorizationRequest)| {
        let mut request = authorization_request(&client);
        change(&mut request);
        match fixture.api.begin_oauth_authorization(request).unwrap() {
            AuthorizationStart::Refused(redirect) => redirect,
            other => panic!("{other:?}"),
        }
    };
    let error_of = |redirect: &ClientRedirect| match redirect.outcome {
        RedirectOutcome::Failed { error } => error,
        RedirectOutcome::Granted { .. } => panic!("a code for a refused request"),
    };
    let cases: Vec<(&str, ClientRedirect)> = vec![
        (
            "unsupported_response_type",
            refused(&|r| r.response_type = Some("token".to_owned())),
        ),
        (
            "unsupported_response_type",
            refused(&|r| r.response_type = None),
        ),
        ("invalid_request", refused(&|r| r.code_challenge = None)),
        (
            "invalid_request",
            refused(&|r| r.code_challenge = Some("short".to_owned())),
        ),
        (
            "invalid_request",
            refused(&|r| r.code_challenge_method = Some("plain".to_owned())),
        ),
        (
            "invalid_request",
            refused(&|r| r.code_challenge_method = None),
        ),
        (
            "invalid_target",
            refused(&|r| r.resource = Some("https://other.example/mcp".to_owned())),
        ),
        (
            "invalid_scope",
            refused(&|r| r.scope = Some("cortex admin".to_owned())),
        ),
        (
            "invalid_request",
            refused(&|r| r.state = Some("s".repeat(2049))),
        ),
    ];
    for (expected, redirect) in &cases {
        assert_eq!(error_of(redirect), *expected);
        assert_eq!(redirect.redirect_uri, REDIRECT);
    }
    assert_eq!(cases[0].1.state.as_deref(), Some("state-1"));
    assert_eq!(cases[8].1.state, None, "an oversized state is not echoed");
    let stateless = refused(&|r| {
        r.state = None;
        r.scope = Some("nope".to_owned());
    });
    assert_eq!(stateless.state, None);
    assert!(pending(&fixture).is_empty());
}

#[test]
fn an_absent_resource_scope_or_state_is_fine_and_the_scope_may_repeat() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let changes: [fn(&mut AuthorizationRequest); 5] = [
        |r| r.resource = None,
        |r| r.scope = None,
        |r| r.scope = Some(String::new()),
        |r| r.scope = Some("cortex cortex".to_owned()),
        |r| r.state = None,
    ];
    for change in changes {
        let mut request = authorization_request(&client);
        change(&mut request);
        let started = fixture.api.begin_oauth_authorization(request).unwrap();
        assert!(matches!(started, AuthorizationStart::Pending { .. }));
    }
}

#[test]
fn the_resource_is_the_mcp_url_public_or_local_and_any_other_is_refused() {
    let fixture = Fixture::with_public_mcp();
    let client = register(&fixture, None);
    let with_resource = |resource: &str| AuthorizationRequest {
        resource: Some(resource.to_owned()),
        ..authorization_request(&client)
    };

    for accepted in [
        format!("{PUBLIC_URL}/mcp"),
        format!("{PUBLIC_URL}/mcp/"),
        MCP_ENDPOINT.to_owned(),
    ] {
        let start = fixture
            .api
            .begin_oauth_authorization(with_resource(&accepted))
            .unwrap();
        assert!(
            matches!(start, AuthorizationStart::Pending { .. }),
            "{accepted}"
        );
    }
    for refused in [
        "https://other.example/mcp".to_owned(),
        format!("{PUBLIC_URL}/other"),
    ] {
        let start = fixture
            .api
            .begin_oauth_authorization(with_resource(&refused))
            .unwrap();
        assert!(
            matches!(
                start,
                AuthorizationStart::Refused(ClientRedirect {
                    outcome: RedirectOutcome::Failed {
                        error: "invalid_target"
                    },
                    ..
                })
            ),
            "{refused}"
        );
    }
}

#[test]
fn a_valid_request_waits_for_the_user_and_the_window_is_told() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);

    let request_id = begin(&fixture, &client);

    let AuthorizationOutcome::Waiting(waiting) = outcome(&fixture, &request_id) else {
        panic!("a request nobody decided waits");
    };
    assert_eq!(waiting.client_name, "ChatGPT");
    assert_eq!(waiting.redirect_host, "chatgpt.com");
    assert_eq!(waiting.expires_at.as_unix_millis(), 1_000 + 5 * MINUTE);
    let code = &waiting.user_code;
    assert_eq!(code.len(), 9);
    assert_eq!(code.as_bytes()[4], b'-');
    let waiting_list = pending(&fixture);
    assert_eq!(waiting_list.len(), 1);
    assert!(waiting_list[0].request_id.matches(request_id.expose()));
    assert_eq!(waiting_list[0].client_id, client.client_id);
    assert_eq!(waiting_list[0].client_name, "ChatGPT");
    assert_eq!(waiting_list[0].redirect_host, "chatgpt.com");
    assert_eq!(waiting_list[0].requested_at.as_unix_millis(), 1_000);
    assert_eq!(waiting_list[0].expires_at, waiting.expires_at);
    assert_eq!(
        events_of(&fixture, "mcp.authorization_requested"),
        [json!({
            "request_id": request_id.expose(),
            "client_id": client.client_id,
            "client_name": "ChatGPT",
            "redirect_host": "chatgpt.com",
            "requested_at": 1_000,
            "expires_at": 1_000 + 5 * MINUTE,
        })]
    );
    // Nothing is connected, stored or logged as approved yet.
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
    assert_eq!(fixture.oauth.saves(), 0);
}

#[test]
fn the_redirect_host_keeps_the_port() {
    let fixture = Fixture::with_mcp();
    let client = fixture
        .api
        .register_oauth_client(ClientRegistration {
            redirect_uris: vec!["http://127.0.0.1:53682/callback?x=1".to_owned()],
            ..registration(None)
        })
        .unwrap();

    let started = fixture
        .api
        .begin_oauth_authorization(AuthorizationRequest {
            redirect_uri: Some("http://127.0.0.1:53682/callback?x=1".to_owned()),
            ..authorization_request(&client)
        })
        .unwrap();

    assert!(matches!(started, AuthorizationStart::Pending { .. }));
    assert_eq!(pending(&fixture)[0].redirect_host, "127.0.0.1:53682");
}

#[test]
fn user_codes_use_the_unambiguous_alphabet_and_vary() {
    let fixture = Fixture::with_mcp();
    assert_eq!(USER_CODE_ALPHABET.len(), 31);
    let codes: Vec<String> = (0..200).map(|_| fixture.api.new_user_code()).collect();

    for code in &codes {
        assert_eq!(code.len(), 9, "{code}");
        assert_eq!(code.as_bytes()[4], b'-', "{code}");
        assert!(
            code.bytes()
                .filter(|byte| *byte != b'-')
                .all(|byte| USER_CODE_ALPHABET.contains(&byte)),
            "{code}"
        );
        assert!(!code.contains(['0', '1', 'I', 'L', 'O']), "{code}");
    }
    let distinct: std::collections::HashSet<_> = codes.iter().collect();
    assert_eq!(distinct.len(), codes.len());
}

#[test]
fn approving_returns_the_browser_with_a_code_and_the_state_and_connects_the_client() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, Some("client_secret_post"));
    let request_id = begin(&fixture, &client);
    fixture.clock.advance(10 * SECOND);

    approve(&fixture, &request_id);

    let AuthorizationOutcome::Redirect(redirect) = outcome(&fixture, &request_id) else {
        panic!("a decided request redirects");
    };
    assert_eq!(redirect.redirect_uri, REDIRECT);
    assert_eq!(redirect.state.as_deref(), Some("state-1"));
    assert!(matches!(redirect.outcome, RedirectOutcome::Granted { .. }));
    assert!(pending(&fixture).is_empty());
    let clients = fixture.api.oauth_clients().unwrap();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].client_id, client.client_id);
    assert_eq!(clients[0].client_name, "ChatGPT");
    assert_eq!(clients[0].redirect_hosts, ["chatgpt.com"]);
    assert_eq!(clients[0].authorized_at.as_unix_millis(), 11_000);
    let stored = fixture.oauth.records();
    assert_eq!(stored.clients.len(), 1);
    assert_eq!(stored.clients[0].client_id, client.client_id);
    assert!(stored.clients[0].client_secret.is_some());
    assert_eq!(
        events_of(&fixture, "mcp.authorization_decided"),
        [json!({
            "request_id": request_id.expose(),
            "client_id": client.client_id,
            "approved": true,
        })]
    );
    let approved = logged(&fixture, "oauth.authorization_approved");
    assert_eq!(approved.len(), 1);
    assert_eq!(approved[0].level, LogLevel::Info);
    assert_eq!(approved[0].module, "application.oauth");
    assert_eq!(
        approved[0].fields,
        [("client_id", LogValue::from(client.client_id.as_str()))]
    );
    // The client is no longer in the list of those nobody approved.
    assert!(fixture.api.oauth.lock().registered.is_empty());
}

#[test]
fn denying_returns_the_browser_with_access_denied_and_connects_nothing() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);

    fixture
        .api
        .decide_oauth_authorization(request_id.expose(), AuthorizationDecision::Deny)
        .unwrap();

    let AuthorizationOutcome::Redirect(redirect) = outcome(&fixture, &request_id) else {
        panic!("a decided request redirects");
    };
    assert_eq!(redirect.redirect_uri, REDIRECT);
    assert_eq!(redirect.state.as_deref(), Some("state-1"));
    assert!(matches!(
        redirect.outcome,
        RedirectOutcome::Failed {
            error: "access_denied"
        }
    ));
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
    assert_eq!(fixture.oauth.saves(), 0);
    assert!(pending(&fixture).is_empty());
    assert_eq!(
        events_of(&fixture, "mcp.authorization_decided"),
        [json!({
            "request_id": request_id.expose(),
            "client_id": client.client_id,
            "approved": false,
        })]
    );
    let denied = logged(&fixture, "oauth.authorization_denied");
    assert_eq!(denied.len(), 1);
    assert_eq!(denied[0].level, LogLevel::Info);
    // A denial cannot be turned into an approval.
    assert_eq!(
        code_of(fixture.api.decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose())
        )),
        "oauth.request_not_found"
    );
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
}

#[test]
fn a_request_nobody_decides_expires_after_five_minutes() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);

    fixture.clock.advance(5 * MINUTE - 1);
    assert!(matches!(
        outcome(&fixture, &request_id),
        AuthorizationOutcome::Waiting(_)
    ));
    assert_eq!(pending(&fixture).len(), 1);

    fixture.clock.advance(1);
    assert!(matches!(
        outcome(&fixture, &request_id),
        AuthorizationOutcome::Unknown
    ));
    assert!(pending(&fixture).is_empty());
    let error = fixture
        .api
        .decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose()),
        )
        .unwrap_err();
    assert_eq!(error.code(), "oauth.request_not_found");
    assert!(error.remediation().is_some());
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
}

#[test]
fn an_unknown_request_id_is_unknown_to_the_wait_page_and_to_the_window() {
    let fixture = Fixture::with_mcp();

    assert!(matches!(
        fixture.api.oauth_authorization_outcome("nope").unwrap(),
        AuthorizationOutcome::Unknown
    ));
    assert_eq!(
        code_of(
            fixture
                .api
                .decide_oauth_authorization("nope", with_code(&fixture, "nope"))
        ),
        "oauth.request_not_found"
    );
}

#[test]
fn a_decision_can_be_delivered_again_until_its_code_expires() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);
    fixture.clock.advance(4 * MINUTE);
    approve(&fixture, &request_id);

    let first = granted_code(&fixture, &request_id);
    fixture.clock.advance(2 * MINUTE - 1);
    let again = granted_code(&fixture, &request_id);
    assert!(first.matches(again.expose()), "the same code every time");

    fixture.clock.advance(1);
    assert!(matches!(
        outcome(&fixture, &request_id),
        AuthorizationOutcome::Unknown
    ));
}

// --------------------------------------------------------------- the token --

#[test]
fn a_code_is_exchanged_once_and_only_for_120_seconds() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);
    approve(&fixture, &request_id);
    let code = granted_code(&fixture, &request_id);

    let tokens = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code))
        .unwrap();
    let again = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code));

    assert_eq!(tokens.expires_in_secs, 3600);
    assert_eq!(tokens.scope, "cortex");
    assert_eq!(code_of(again), "oauth.invalid_grant");
    assert!(
        matches!(
            outcome(&fixture, &request_id),
            AuthorizationOutcome::Unknown
        ),
        "the request is gone with its code"
    );

    let code = approved_code(&fixture, &client);
    fixture.clock.advance(2 * MINUTE - 1);
    // A moment before it expires it still works...
    let still_good = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code));
    assert!(still_good.is_ok());
    // ... and a moment later it does not.
    let code = approved_code(&fixture, &client);
    fixture.clock.advance(2 * MINUTE);
    assert_eq!(
        code_of(
            fixture
                .api
                .exchange_oauth_code(code_exchange(&client, &code))
        ),
        "oauth.invalid_grant"
    );
}

#[test]
fn a_code_nobody_issued_is_an_invalid_grant_and_a_missing_one_an_invalid_request() {
    let fixture = Fixture::with_mcp();
    let (client, _) = connect(&fixture, None);

    for code in ["secret-1", &"0".repeat(64)] {
        let exchange = code_exchange(&client, &Secret::new(code));
        assert_eq!(
            code_of(fixture.api.exchange_oauth_code(exchange)),
            "oauth.invalid_grant"
        );
    }
    for missing in [None, Some(Secret::new(""))] {
        let mut exchange = code_exchange(&client, &Secret::new("x"));
        exchange.code = missing;
        assert_eq!(
            code_of(fixture.api.exchange_oauth_code(exchange)),
            "oauth.invalid_request"
        );
    }
}

#[test]
fn the_verifier_must_match_the_challenge_and_a_wrong_one_spends_the_code() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let code = approved_code(&fixture, &client);

    // A verifier that is not even well formed does not touch the code.
    for malformed in [None, Some("short"), Some(&*"a b".repeat(20))] {
        let mut exchange = code_exchange(&client, &code);
        exchange.code_verifier = malformed.map(Secret::new);
        assert_eq!(
            code_of(fixture.api.exchange_oauth_code(exchange)),
            "oauth.invalid_request"
        );
    }
    // One that is well formed and wrong spends it.
    let mut wrong = code_exchange(&client, &code);
    wrong.code_verifier = Some(Secret::new("x".repeat(43)));
    assert_eq!(
        code_of(fixture.api.exchange_oauth_code(wrong)),
        "oauth.invalid_grant"
    );
    assert_eq!(
        code_of(
            fixture
                .api
                .exchange_oauth_code(code_exchange(&client, &code))
        ),
        "oauth.invalid_grant",
        "the right verifier comes too late"
    );
    assert!(fixture.api.oauth.lock().access_tokens.is_empty());
}

#[test]
fn the_code_is_bound_to_its_client_and_to_the_redirect_uri() {
    let fixture = Fixture::with_mcp();
    let (other, _) = connect(&fixture, None);
    let client = register(&fixture, None);
    // The other client is connected, so it authenticates, but the code is not
    // its own.
    let code = approved_code(&fixture, &client);
    let stolen = fixture
        .api
        .exchange_oauth_code(code_exchange(&other, &code));
    assert_eq!(code_of(stolen), "oauth.invalid_grant");
    assert_eq!(
        code_of(
            fixture
                .api
                .exchange_oauth_code(code_exchange(&client, &code))
        ),
        "oauth.invalid_grant",
        "the attempt spent it"
    );

    for redirect_uri in [None, Some("https://chatgpt.com/other"), Some("")] {
        let code = approved_code(&fixture, &client);
        let mut exchange = code_exchange(&client, &code);
        exchange.redirect_uri = redirect_uri.map(str::to_owned);
        assert_eq!(
            code_of(fixture.api.exchange_oauth_code(exchange)),
            "oauth.invalid_grant",
            "{redirect_uri:?}"
        );
    }
}

#[test]
fn each_client_authenticates_as_it_registered_and_only_so() {
    let fixture = Fixture::with_mcp();
    let public = register(&fixture, None);
    let post = register(&fixture, Some("client_secret_post"));
    let basic = register(&fixture, Some("client_secret_basic"));
    let secret_of = |client: &RegisteredClient| client.client_secret.clone().unwrap();
    let wrong = Secret::new("not-the-secret");
    let by_post = |client: &RegisteredClient, secret: Secret| ClientAuth {
        client_id: Some(client.client_id.clone()),
        client_secret: Some(secret),
        basic: None,
    };
    let by_basic = |client: &RegisteredClient, secret: Secret| ClientAuth {
        client_id: None,
        client_secret: None,
        basic: Some((client.client_id.clone(), secret)),
    };
    let nobody = ClientAuth {
        client_id: Some("nobody".to_owned()),
        ..ClientAuth::default()
    };

    for (client, attempts) in [
        (
            &public,
            vec![
                (by_post(&public, secret_of(&post)), "oauth.invalid_client"),
                (by_basic(&public, secret_of(&post)), "oauth.invalid_client"),
                (nobody.clone(), "oauth.invalid_client"),
                (ClientAuth::default(), "oauth.invalid_request"),
            ],
        ),
        (
            &post,
            vec![
                (by_post(&post, wrong.clone()), "oauth.invalid_client"),
                (by_post(&post, secret_of(&basic)), "oauth.invalid_client"),
                (by_basic(&post, secret_of(&post)), "oauth.invalid_client"),
                (client_auth(&public_for(&post)), "oauth.invalid_client"),
                (
                    ClientAuth {
                        basic: Some((post.client_id.clone(), secret_of(&post))),
                        ..by_post(&post, secret_of(&post))
                    },
                    "oauth.invalid_request",
                ),
            ],
        ),
        (
            &basic,
            vec![
                (by_basic(&basic, wrong.clone()), "oauth.invalid_client"),
                (by_post(&basic, secret_of(&basic)), "oauth.invalid_client"),
                (
                    ClientAuth {
                        client_id: Some(post.client_id.clone()),
                        ..by_basic(&basic, secret_of(&basic))
                    },
                    "oauth.invalid_request",
                ),
            ],
        ),
    ] {
        let code = approved_code(&fixture, client);
        // Failing to authenticate leaves the code alone...
        for (auth, expected) in attempts {
            let error = fixture
                .api
                .exchange_oauth_code(exchange_with(auth, &code))
                .unwrap_err();
            assert_eq!(
                error.code(),
                expected,
                "{:?}",
                client.token_endpoint_auth_method
            );
            assert_eq!(error.category(), ErrorCategory::User);
        }
        // ... so the client that does authenticate can still use it.
        assert!(
            fixture
                .api
                .exchange_oauth_code(code_exchange(client, &code))
                .is_ok(),
            "{:?}",
            client.token_endpoint_auth_method
        );
    }
    // The id may also be repeated in the form next to `Authorization: Basic`.
    let code = approved_code(&fixture, &basic);
    let mut both = code_exchange(&basic, &code);
    both.client.client_id = Some(basic.client_id.clone());
    assert!(fixture.api.exchange_oauth_code(both).is_ok());
}

/// A client with the id of `client` that presents no secret.
fn public_for(client: &RegisteredClient) -> RegisteredClient {
    RegisteredClient {
        token_endpoint_auth_method: ClientAuthMethod::None,
        client_secret: None,
        ..client.clone()
    }
}

#[test]
fn a_client_nobody_approved_cannot_use_the_token_endpoint() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, Some("client_secret_post"));

    let error = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &Secret::new("secret-9")))
        .unwrap_err();
    let refresh = refresh(&fixture, &client, &Secret::new("secret-9"));

    assert_eq!(error.code(), "oauth.invalid_client");
    assert_eq!(code_of(refresh), "oauth.invalid_client");
}

// ------------------------------------------------------------ access tokens --

#[test]
fn an_access_token_authenticates_the_client_and_expires_after_an_hour() {
    let fixture = Fixture::with_mcp();
    let (client, tokens) = connect(&fixture, None);

    let context = authenticate(&fixture, &tokens.access_token).unwrap();

    assert_eq!(context.origin(), Origin::Mcp);
    let expected = Caller::Client {
        client_id: client.client_id.clone(),
    };
    assert_eq!(context.caller(), &expected);
    assert_eq!(context.caller().kind(), CallerKind::User);
    assert_eq!(
        context.caller().describe(),
        format!("client:{}", client.client_id)
    );
    // Neither the refresh token nor the code is a credential.
    assert_eq!(
        code_of(authenticate(&fixture, &tokens.refresh_token)),
        "auth.credential_invalid"
    );
    fixture.clock.advance(HOUR - 1);
    assert!(authenticate(&fixture, &tokens.access_token).is_ok());
    assert!(
        fixture
            .api
            .authenticate(Origin::Mcp, Some(USER_TOKEN))
            .is_ok()
    );
    fixture.clock.advance(1);
    assert_eq!(
        code_of(authenticate(&fixture, &tokens.access_token)),
        "auth.credential_invalid"
    );
    assert!(fixture.api.oauth.lock().access_tokens.is_empty());
}

#[test]
fn a_client_caller_may_do_what_the_user_may_and_is_named_in_the_log() {
    let fixture = Fixture::with_mcp();
    let project = fixture.api.create_project("Cortex", &fixture.root).unwrap();
    let (client, tokens) = connect(&fixture, None);
    let context = authenticate(&fixture, &tokens.access_token).unwrap();

    assert_eq!(fixture.api.list_projects_as(&context).unwrap().len(), 1);
    let agent = fixture
        .api
        .create_agent_as(
            &context,
            CreateAgentRequest {
                display_name: "Coder".to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: crate::fixture::RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            },
        )
        .unwrap();
    fixture
        .api
        .start_agent_as(&context, agent.agent_id())
        .unwrap();
    fixture
        .api
        .stop_agent_as(&context, agent.agent_id())
        .unwrap();

    let granted = logged(&fixture, "permission.granted");
    assert_eq!(granted.len(), 3);
    for record in &granted {
        assert!(record.fields.contains(&("origin", LogValue::from("mcp"))));
        assert!(record.fields.contains(&(
            "caller",
            LogValue::from(format!("client:{}", client.client_id))
        )));
    }
    // A failure is attributed to the client too.
    let missing = cortex_domain::ids::AgentId::from_string("missing");
    fixture.api.get_agent_as(&context, &missing).unwrap_err();
    let failure = fixture.log.failures().pop().unwrap();
    assert!(failure.fields.contains(&(
        "caller",
        LogValue::from(format!("client:{}", client.client_id))
    )));
}

#[test]
fn a_token_whose_client_was_removed_from_the_store_is_no_longer_good() {
    let fixture = Fixture::with_mcp();
    let (_, tokens) = connect(&fixture, None);
    assert!(authenticate(&fixture, &tokens.access_token).is_ok());

    fixture
        .api
        .oauth
        .lock()
        .durable
        .as_mut()
        .unwrap()
        .clients
        .clear();

    assert!(authenticate(&fixture, &tokens.access_token).is_err());
}

#[test]
fn at_most_256_access_tokens_are_kept_and_the_oldest_leaves() {
    let fixture = Fixture::with_mcp();
    let (client, first) = connect(&fixture, Some("client_secret_post"));
    let mut latest = first.clone();
    let mut second = None;
    for _ in 0..255 {
        latest = refresh(&fixture, &client, &latest.refresh_token).unwrap();
        second.get_or_insert_with(|| latest.access_token.clone());
    }
    // 256 tokens: the one of the code exchange and 255 of refreshes.
    assert!(authenticate(&fixture, &first.access_token).is_ok());
    assert_eq!(fixture.api.oauth.lock().access_tokens.len(), 256);

    let newest = refresh(&fixture, &client, &latest.refresh_token).unwrap();

    assert_eq!(fixture.api.oauth.lock().access_tokens.len(), 256);
    assert_eq!(
        code_of(authenticate(&fixture, &first.access_token)),
        "auth.credential_invalid"
    );
    assert!(authenticate(&fixture, &second.unwrap()).is_ok());
    assert!(authenticate(&fixture, &newest.access_token).is_ok());
}

#[test]
fn a_client_has_one_request_waiting_and_a_full_table_refuses_instead_of_evicting() {
    let fixture = Fixture::with_mcp();
    let mine = register(&fixture, None);
    let replaced = begin(&fixture, &mine);
    let current = begin(&fixture, &mine);
    assert!(matches!(
        outcome(&fixture, &replaced),
        AuthorizationOutcome::Unknown
    ));
    assert_eq!(pending(&fixture).len(), 1, "one request waits per client");
    approve(&fixture, &current);
    for _ in 0..15 {
        let other = register(&fixture, None);
        begin(&fixture, &other);
    }
    assert_eq!(fixture.api.oauth.lock().requests.len(), 16);

    let late = register(&fixture, None);
    let refused = fixture
        .api
        .begin_oauth_authorization(authorization_request(&late))
        .unwrap();

    assert!(matches!(
        refused,
        AuthorizationStart::Refused(ClientRedirect {
            outcome: RedirectOutcome::Failed {
                error: "temporarily_unavailable"
            },
            ..
        })
    ));
    assert_eq!(pending(&fixture).len(), 15, "nobody else's request left");
    assert!(
        matches!(
            outcome(&fixture, &current),
            AuthorizationOutcome::Redirect(_)
        ),
        "the approved request keeps its code"
    );
}

#[test]
fn approval_needs_the_code_of_the_browser_page_and_a_wrong_one_changes_nothing() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);

    let wrong = fixture.api.decide_oauth_authorization(
        request_id.expose(),
        AuthorizationDecision::Approve {
            user_code: "ZZZZ-ZZZZ".to_owned(),
        },
    );

    assert_eq!(code_of(wrong), "oauth.code_mismatch");
    assert!(matches!(
        outcome(&fixture, &request_id),
        AuthorizationOutcome::Waiting(_)
    ));
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
    // The code as the user types it: any case, with or without the hyphen.
    fixture
        .api
        .decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose()),
        )
        .unwrap();
    assert_eq!(fixture.api.oauth_clients().unwrap().len(), 1);
}

#[test]
fn a_name_with_invisible_or_reordering_characters_or_no_letter_is_refused() {
    let fixture = Fixture::with_mcp();
    for name in [
        "\u{202e}TPGtahC",
        "Chat\u{200b}GPT",
        "\u{200b}\u{200b}",
        "---",
        "\u{feff}x",
    ] {
        let refused = fixture.api.register_oauth_client(ClientRegistration {
            client_name: Some(name.to_owned()),
            ..registration(None)
        });
        assert_eq!(
            code_of(refused),
            "oauth.invalid_client_metadata",
            "{name:?}"
        );
    }
}

#[test]
fn an_empty_client_secret_is_no_secret_for_a_public_client() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let code = approved_code(&fixture, &client);
    let mut exchange = code_exchange(&client, &code);
    exchange.client.client_secret = Some(Secret::new(""));

    assert!(fixture.api.exchange_oauth_code(exchange).is_ok());
}

// ----------------------------------------------------------------- refresh --

#[test]
fn a_refresh_token_is_traded_for_new_tokens_and_is_spent() {
    let fixture = Fixture::with_mcp();
    let (client, first) = connect(&fixture, Some("client_secret_post"));
    fixture.clock.advance(10 * MINUTE);

    let second = refresh(&fixture, &client, &first.refresh_token).unwrap();

    assert!(!second.refresh_token.matches(first.refresh_token.expose()));
    assert!(!second.access_token.matches(first.access_token.expose()));
    assert_eq!(second.expires_in_secs, 3600);
    assert_eq!(second.scope, "cortex");
    assert!(authenticate(&fixture, &second.access_token).is_ok());
    assert!(
        authenticate(&fixture, &first.access_token).is_ok(),
        "an access token lives until it expires"
    );
    let stored = fixture.oauth.records();
    assert_eq!(stored.refresh_tokens.len(), 1);
    assert!(
        stored.refresh_tokens[0]
            .token
            .matches(second.refresh_token.expose())
    );
    assert_eq!(
        stored.refresh_tokens[0].expires_at.as_unix_millis(),
        1_000 + 10 * MINUTE + 30 * DAY
    );
    let grants: Vec<_> = logged(&fixture, "oauth.token_issued")
        .into_iter()
        .map(|record| (record.level, record.fields))
        .collect();
    let issued = |grant: &str| {
        (
            LogLevel::Info,
            vec![
                ("client_id", LogValue::from(client.client_id.as_str())),
                ("grant", LogValue::from(grant)),
            ],
        )
    };
    assert_eq!(
        grants,
        [issued("authorization_code"), issued("refresh_token")]
    );
}

#[test]
fn a_spent_refresh_token_that_comes_again_revokes_every_token_of_the_client() {
    let fixture = Fixture::with_mcp();
    let (client, first) = connect(&fixture, Some("client_secret_basic"));
    let second = refresh(&fixture, &client, &first.refresh_token).unwrap();
    assert!(authenticate(&fixture, &second.access_token).is_ok());

    let reuse = refresh(&fixture, &client, &first.refresh_token).unwrap_err();

    assert_eq!(reuse.code(), "oauth.invalid_grant");
    assert!(reuse.remediation().unwrap().contains("again"));
    for access in [&first.access_token, &second.access_token] {
        assert_eq!(
            code_of(authenticate(&fixture, access)),
            "auth.credential_invalid"
        );
    }
    assert!(fixture.oauth.records().refresh_tokens.is_empty());
    assert_eq!(
        code_of(refresh(&fixture, &client, &second.refresh_token)),
        "oauth.invalid_grant",
        "the live token of the chain is gone with the rest"
    );
    // The client itself stays approved: it can authorize again.
    assert_eq!(fixture.api.oauth_clients().unwrap().len(), 1);
    let code = approved_code(&fixture, &client);
    assert!(
        fixture
            .api
            .exchange_oauth_code(code_exchange(&client, &code))
            .is_ok()
    );
}

#[test]
fn a_spent_token_shown_by_another_client_or_an_unknown_one_revokes_nothing() {
    let fixture = Fixture::with_mcp();
    let (client, first) = connect(&fixture, None);
    let (other, _) = connect(&fixture, None);
    let second = refresh(&fixture, &client, &first.refresh_token).unwrap();

    let by_other = refresh(&fixture, &other, &first.refresh_token);
    let unknown = refresh(&fixture, &client, &Secret::new("secret-999"));
    let live_of_another = refresh(&fixture, &other, &second.refresh_token);

    for result in [by_other, unknown, live_of_another] {
        assert_eq!(code_of(result), "oauth.invalid_grant");
    }
    assert!(authenticate(&fixture, &second.access_token).is_ok());
    assert!(
        refresh(&fixture, &client, &second.refresh_token).is_ok(),
        "the token a stranger tried is still the client's"
    );
}

#[test]
fn a_refresh_token_is_good_for_30_days() {
    let fixture = Fixture::with_mcp();
    let (client, tokens) = connect(&fixture, None);
    fixture.clock.advance(30 * DAY - 1);
    let renewed = refresh(&fixture, &client, &tokens.refresh_token).unwrap();

    fixture.clock.advance(30 * DAY - 1);
    assert!(refresh(&fixture, &client, &renewed.refresh_token).is_ok());

    let (client, tokens) = connect(&fixture, None);
    fixture.clock.advance(30 * DAY);
    assert_eq!(
        code_of(refresh(&fixture, &client, &tokens.refresh_token)),
        "oauth.invalid_grant"
    );
}

#[test]
fn a_refresh_request_needs_its_token_and_may_only_ask_for_the_known_scope() {
    let fixture = Fixture::with_mcp();
    let (client, tokens) = connect(&fixture, None);
    let with_scope = |scope: Option<&str>| RefreshExchange {
        scope: scope.map(str::to_owned),
        ..refresh_with(client_auth(&client), &tokens.refresh_token)
    };

    assert_eq!(
        code_of(fixture.api.refresh_oauth_token(RefreshExchange {
            refresh_token: None,
            ..with_scope(None)
        })),
        "oauth.invalid_request"
    );
    assert_eq!(
        code_of(
            fixture
                .api
                .refresh_oauth_token(with_scope(Some("cortex admin")))
        ),
        "oauth.invalid_scope"
    );
    let renewed = fixture
        .api
        .refresh_oauth_token(with_scope(Some("cortex")))
        .unwrap();
    assert!(refresh(&fixture, &client, &renewed.refresh_token).is_ok());
}

// ------------------------------------------------------------------ revoke --

#[test]
fn revoking_a_client_ends_its_tokens_and_its_requests_and_is_announced() {
    let fixture = Fixture::with_mcp();
    let (client, tokens) = connect(&fixture, Some("client_secret_post"));
    let (other, other_tokens) = connect(&fixture, None);
    let open = begin(&fixture, &client);

    fixture.api.revoke_oauth_client(&client.client_id).unwrap();

    assert_eq!(
        code_of(authenticate(&fixture, &tokens.access_token)),
        "auth.credential_invalid"
    );
    assert_eq!(
        code_of(refresh(&fixture, &client, &tokens.refresh_token)),
        "oauth.invalid_client"
    );
    assert!(matches!(
        outcome(&fixture, &open),
        AuthorizationOutcome::Unknown
    ));
    assert_eq!(
        code_of(
            fixture
                .api
                .begin_oauth_authorization(authorization_request(&client))
        ),
        "oauth.unknown_client"
    );
    let remaining = fixture.api.oauth_clients().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].client_id, other.client_id);
    let stored = fixture.oauth.records();
    assert_eq!(stored.clients.len(), 1);
    assert_eq!(stored.refresh_tokens.len(), 1);
    assert_eq!(stored.refresh_tokens[0].client_id, other.client_id);
    // Another client is not touched.
    assert!(authenticate(&fixture, &other_tokens.access_token).is_ok());
    assert!(refresh(&fixture, &other, &other_tokens.refresh_token).is_ok());
    assert_eq!(
        events_of(&fixture, "mcp.client_revoked"),
        [json!({ "client_id": client.client_id })]
    );
    let revoked = logged(&fixture, "oauth.client_revoked");
    assert_eq!(revoked.len(), 1);
    assert_eq!(revoked[0].level, LogLevel::Info);
    assert_eq!(
        revoked[0].fields,
        [("client_id", LogValue::from(client.client_id.as_str()))]
    );
}

#[test]
fn revoking_a_client_that_is_not_connected_is_not_found() {
    let fixture = Fixture::with_mcp();
    let unapproved = register(&fixture, None);
    let (connected, _) = connect(&fixture, None);
    fixture
        .api
        .revoke_oauth_client(&connected.client_id)
        .unwrap();

    for id in [
        "nobody",
        unapproved.client_id.as_str(),
        connected.client_id.as_str(),
    ] {
        let error = fixture.api.revoke_oauth_client(id).unwrap_err();
        assert_eq!(error.code(), "oauth.client_not_found", "{id}");
        assert!(error.remediation().is_some());
    }
    assert!(events_of(&fixture, "mcp.client_revoked").len() == 1);
}

// ------------------------------------------------------------- persistence --

#[test]
fn approved_clients_and_refresh_tokens_survive_a_restart_but_access_tokens_do_not() {
    let first = Fixture::with_mcp();
    let (client, tokens) = connect(&first, Some("client_secret_basic"));
    let second = Fixture::restarted(first.oauth.clone());

    assert_eq!(
        code_of(authenticate(&second, &tokens.access_token)),
        "auth.credential_invalid"
    );
    let clients = second.api.oauth_clients().unwrap();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].client_id, client.client_id);
    let renewed = refresh(&second, &client, &tokens.refresh_token).unwrap();
    assert!(authenticate(&second, &renewed.access_token).is_ok());
    // A client that was only registered is forgotten, a connected one is not.
    let forgotten = register(&first, None);
    let third = Fixture::restarted(first.oauth.clone());
    assert_eq!(
        code_of(
            third
                .api
                .begin_oauth_authorization(authorization_request(&forgotten))
        ),
        "oauth.unknown_client"
    );
    assert!(
        third
            .api
            .begin_oauth_authorization(authorization_request(&client))
            .is_ok()
    );
}

#[test]
fn a_connected_client_that_asks_again_keeps_its_date_and_its_secret() {
    let fixture = Fixture::with_mcp();
    let (client, _) = connect(&fixture, Some("client_secret_post"));
    fixture.clock.advance(DAY);

    let code = approved_code(&fixture, &client);
    let tokens = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code))
        .unwrap();

    let clients = fixture.api.oauth_clients().unwrap();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].authorized_at.as_unix_millis(), 1_000);
    assert!(authenticate(&fixture, &tokens.access_token).is_ok());
    assert_eq!(fixture.oauth.records().refresh_tokens.len(), 2);
}

#[test]
fn a_store_that_cannot_be_read_fails_what_needs_it_and_is_read_again() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);
    fixture.oauth.fail_loads(true);

    let approve_error = fixture
        .api
        .decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose()),
        )
        .unwrap_err();
    let list_error = fixture.api.oauth_clients().unwrap_err();
    let revoke_error = fixture.api.revoke_oauth_client("any").unwrap_err();

    for error in [approve_error, list_error, revoke_error] {
        assert_eq!(error.code(), "mcp.oauth_record_invalid");
        assert!(error.remediation().unwrap().contains("mcp_oauth.json"));
    }
    // What needs no stored record still works, and nothing was decided.
    assert_eq!(pending(&fixture).len(), 1);
    assert!(authenticate(&fixture, &Secret::new("nope")).is_err());
    fixture.oauth.fail_loads(false);
    approve(&fixture, &request_id);
    assert_eq!(fixture.api.oauth_clients().unwrap().len(), 1);
}

#[test]
fn a_store_that_cannot_be_written_approves_nothing_and_issues_nothing() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, Some("client_secret_post"));
    let request_id = begin(&fixture, &client);
    fixture.oauth.fail_saves(true);

    let error = fixture
        .api
        .decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose()),
        )
        .unwrap_err();

    assert_eq!(error.code(), "storage.write_failed");
    assert_eq!(pending(&fixture).len(), 1, "still waiting");
    assert!(fixture.api.oauth_clients().unwrap().is_empty());
    assert_eq!(fixture.api.oauth.lock().registered.len(), 1);
    assert!(events_of(&fixture, "mcp.authorization_decided").is_empty());
    assert!(logged(&fixture, "oauth.authorization_approved").is_empty());
    fixture.oauth.fail_saves(false);
    approve(&fixture, &request_id);

    // A connected client that cannot have its refresh token stored gets no
    // token, and its code is spent.
    let code = granted_code(&fixture, &request_id);
    fixture.oauth.fail_saves(true);
    assert_eq!(
        code_of(
            fixture
                .api
                .exchange_oauth_code(code_exchange(&client, &code))
        ),
        "storage.write_failed"
    );
    assert!(fixture.api.oauth.lock().access_tokens.is_empty());
    assert!(fixture.oauth.records().refresh_tokens.is_empty());
    fixture.oauth.fail_saves(false);
    assert_eq!(
        code_of(
            fixture
                .api
                .exchange_oauth_code(code_exchange(&client, &code))
        ),
        "oauth.invalid_grant"
    );

    // A revocation that cannot be stored changes nothing.
    let (other, tokens) = connect(&fixture, None);
    fixture.oauth.fail_saves(true);
    assert_eq!(
        code_of(fixture.api.revoke_oauth_client(&other.client_id)),
        "storage.write_failed"
    );
    assert!(authenticate(&fixture, &tokens.access_token).is_ok());
    assert!(events_of(&fixture, "mcp.client_revoked").is_empty());
}

// ------------------------------------------------------------------- logs --

#[test]
fn the_failures_of_the_endpoints_share_the_throttle_of_refused_credentials() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let bad_registration = ClientRegistration::default();

    let first = fixture
        .api
        .register_oauth_client(bad_registration.clone())
        .unwrap_err();
    fixture
        .api
        .exchange_oauth_code(CodeExchange::default())
        .unwrap_err();
    fixture
        .api
        .refresh_oauth_token(RefreshExchange::default())
        .unwrap_err();
    fixture.api.authenticate(Origin::Mcp, None).unwrap_err();
    fixture
        .api
        .begin_oauth_authorization(AuthorizationRequest {
            response_type: None,
            ..authorization_request(&client)
        })
        .unwrap();

    let failures = fixture.log.failures();
    assert_eq!(failures.len(), 1, "one record for the whole burst");
    assert_eq!(failures[0].level, LogLevel::Warn);
    assert_eq!(
        failures[0].fields,
        [
            ("operation", LogValue::from("register_oauth_client")),
            ("code", LogValue::from("oauth.invalid_redirect_uri")),
            ("message", LogValue::from(first.message())),
            ("origin", LogValue::from("mcp")),
        ]
    );

    fixture.clock.advance(10 * SECOND);
    fixture
        .api
        .exchange_oauth_code(CodeExchange::default())
        .unwrap_err();
    let failures = fixture.log.failures();
    assert_eq!(failures.len(), 2);
    assert_eq!(
        failures[1].fields[0].1,
        LogValue::from("exchange_oauth_code")
    );
    assert_eq!(
        failures[1].fields.last(),
        Some(&("unlogged_refusals", LogValue::from(4_u32)))
    );

    // A refused authorization request is logged under the same throttle, with
    // the error the browser was sent away with.
    fixture.clock.advance(10 * SECOND);
    fixture
        .api
        .begin_oauth_authorization(AuthorizationRequest {
            response_type: None,
            ..authorization_request(&client)
        })
        .unwrap();
    let failures = fixture.log.failures();
    assert_eq!(failures.len(), 3);
    assert_eq!(
        failures[2].fields[1],
        ("code", LogValue::from("oauth.authorization_refused"))
    );
    assert!(
        matches!(&failures[2].fields[2].1, LogValue::Text(text) if text.contains("unsupported_response_type"))
    );
}

#[test]
fn the_use_cases_of_the_window_log_each_failure_like_any_desktop_use_case() {
    let fixture = Fixture::with_mcp();

    fixture
        .api
        .decide_oauth_authorization("a", with_code(&fixture, "a"))
        .unwrap_err();
    fixture
        .api
        .decide_oauth_authorization("b", AuthorizationDecision::Deny)
        .unwrap_err();
    fixture.api.revoke_oauth_client("c").unwrap_err();

    let failures = fixture.log.failures();
    assert_eq!(failures.len(), 3);
    for (record, operation) in failures.iter().zip([
        "decide_oauth_authorization",
        "decide_oauth_authorization",
        "revoke_oauth_client",
    ]) {
        assert_eq!(record.fields[0], ("operation", LogValue::from(operation)));
        assert_eq!(
            record.fields.len(),
            3,
            "the desktop's records have no origin or caller"
        );
    }
}

#[test]
fn nothing_secret_reaches_a_log_record_an_event_or_a_debug_print() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, Some("client_secret_post"));
    let request_id = begin(&fixture, &client);
    let waiting = pending(&fixture);
    approve(&fixture, &request_id);
    let code = granted_code(&fixture, &request_id);
    let first = fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &code))
        .unwrap();
    let second = refresh(&fixture, &client, &first.refresh_token).unwrap();
    refresh(&fixture, &client, &first.refresh_token).unwrap_err();
    fixture
        .api
        .exchange_oauth_code(code_exchange(&client, &Secret::new("secret-777")))
        .unwrap_err();
    fixture.clock.advance(10 * SECOND);
    fixture
        .api
        .exchange_oauth_code(exchange_with(
            by_post_with(&client, "wrong-secret-value"),
            &code,
        ))
        .unwrap_err();
    fixture.api.revoke_oauth_client(&client.client_id).unwrap();

    // Every secret is `secret-<n>`, and so is what the clients send.
    for record in fixture.log.records() {
        let shown = format!("{record:?}");
        assert!(!shown.contains("secret-"), "{shown}");
        assert!(!shown.contains("wrong-secret-value"), "{shown}");
    }
    let secrets = [
        client.client_secret.as_ref().unwrap(),
        &code,
        &first.access_token,
        &first.refresh_token,
        &second.access_token,
        &second.refresh_token,
    ];
    for event in fixture.bus.published() {
        let shown = event.payload.to_string();
        for secret in secrets {
            assert!(!shown.contains(secret.expose()), "{shown}");
        }
    }
    let shown = format!(
        "{client:?} {waiting:?} {first:?} {second:?} {:?} {:?} {:?}",
        authorization_request(&client),
        code_exchange(&client, &code),
        refresh_with(client_auth(&client), &first.refresh_token),
    );
    for secret in secrets {
        assert!(!shown.contains(secret.expose()), "{shown}");
    }
    assert!(!shown.contains(request_id.expose()));
}

fn by_post_with(client: &RegisteredClient, secret: &str) -> ClientAuth {
    ClientAuth {
        client_id: Some(client.client_id.clone()),
        client_secret: Some(Secret::new(secret)),
        basic: None,
    }
}

#[test]
fn the_use_cases_of_a_stopped_core_are_refused() {
    let fixture = Fixture::with_mcp();
    let client = register(&fixture, None);
    let request_id = begin(&fixture, &client);
    let correlation_id = CorrelationId::generate(fixture.api.ids.as_ref());
    fixture
        .api
        .advance_lifecycle(
            cortex_domain::lifecycle::CorePhase::Draining,
            &correlation_id,
        )
        .unwrap();

    assert_eq!(
        code_of(fixture.api.register_oauth_client(registration(None))),
        "core.not_ready"
    );
    assert_eq!(
        code_of(fixture.api.decide_oauth_authorization(
            request_id.expose(),
            with_code(&fixture, request_id.expose())
        )),
        "core.not_ready"
    );
    // Reads still work while draining.
    assert_eq!(pending(&fixture).len(), 1);
}
