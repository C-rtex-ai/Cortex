//! Remote access to the MCP server through OAuth 2.1 (ADR 0010), over real
//! HTTP against the production composition root: discovery, dynamic client
//! registration, the authorization request approved through the desktop's
//! use case, the token endpoint with PKCE and refresh, and the bearer on
//! `/mcp`.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cortex_application::AuthorizationDecision;
use cortex_bootstrap::{BootOptions, RunningCore, start_with};
use cortex_domain::runtime::AgentRuntime;
use cortex_domain::testing::FakeRuntime;
use serde_json::{Value, json};

const RUNTIME: &str = "test-runtime";
/// RFC 7636 appendix B.
const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
const CHALLENGE: &str = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
const REDIRECT: &str = "https://client.example/callback";
const PUBLIC: &str = "https://cortex-tunnel.example";

struct Setup {
    root: tempfile::TempDir,
}

impl Setup {
    fn new(mcp: Value) -> Self {
        let setup = Self {
            root: tempfile::tempdir().unwrap(),
        };
        fs::create_dir_all(setup.data_dir()).unwrap();
        fs::write(
            setup.data_dir().join("config.json"),
            json!({"schema_version": 1, "mcp": mcp}).to_string(),
        )
        .unwrap();
        setup
    }

    fn data_dir(&self) -> PathBuf {
        self.root.path().join("Cortex Data")
    }

    fn boot(&self) -> Server {
        let fake: Arc<dyn AgentRuntime> = Arc::new(FakeRuntime::new(RUNTIME));
        let core = start_with(
            BootOptions {
                data_dir: Some(self.data_dir()),
            },
            move |_| vec![fake],
        )
        .unwrap();
        let port = core
            .mcp_endpoint()
            .expect("the MCP server runs")
            .trim_start_matches("http://127.0.0.1:")
            .trim_end_matches("/mcp")
            .parse()
            .unwrap();
        Server { core, port }
    }

    fn log(&self) -> String {
        fs::read_to_string(self.data_dir().join("logs").join("cortex.log")).unwrap()
    }
}

struct Server {
    core: RunningCore,
    port: u16,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.core.shutdown();
    }
}

struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or_else(|_| panic!("not JSON: {}", self.body))
    }

    fn location(&self) -> &str {
        assert_eq!(self.status, 302, "{}", self.body);
        self.header("location").expect("a redirect has a Location")
    }
}

impl Server {
    /// One request; `host` defaults to the local endpoint.
    fn send(
        &self,
        method: &str,
        target: &str,
        host: Option<&str>,
        headers: &[(&str, &str)],
        body: Option<(&str, &str)>,
    ) -> Reply {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let host = host.map_or_else(|| format!("127.0.0.1:{}", self.port), str::to_owned);
        let mut request = format!("{method} {target} HTTP/1.1\r\nHost: {host}\r\n");
        for (name, value) in headers {
            request.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some((content_type, body)) = body {
            request.push_str(&format!(
                "Content-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            ));
        } else {
            request.push_str("\r\n");
        }
        stream.write_all(request.as_bytes()).unwrap();
        let mut raw = Vec::new();
        stream.read_to_end(&mut raw).unwrap();
        let text = String::from_utf8(raw).unwrap();
        let (head, body) = text.split_once("\r\n\r\n").unwrap();
        let mut lines = head.split("\r\n");
        let status = lines
            .next()
            .unwrap()
            .split(' ')
            .nth(1)
            .unwrap()
            .parse()
            .unwrap();
        let headers = lines
            .map(|line| {
                let (name, value) = line.split_once(':').unwrap();
                (name.to_owned(), value.trim().to_owned())
            })
            .collect();
        Reply {
            status,
            headers,
            body: body.to_owned(),
        }
    }

    fn get(&self, target: &str) -> Reply {
        self.send("GET", target, None, &[], None)
    }

    fn register(&self, metadata: Value) -> Reply {
        self.send(
            "POST",
            "/register",
            None,
            &[],
            Some(("application/json", &metadata.to_string())),
        )
    }

    fn token(&self, form: &str, headers: &[(&str, &str)]) -> Reply {
        self.send(
            "POST",
            "/token",
            None,
            headers,
            Some(("application/x-www-form-urlencoded", form)),
        )
    }

    fn mcp(&self, token: &str, method: &str) -> Reply {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": {}});
        self.send(
            "POST",
            "/mcp",
            None,
            &[("Authorization", &format!("Bearer {token}"))],
            Some(("application/json", &body.to_string())),
        )
    }

    fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The user's decision; approving types the code the browser page of
    /// `request_id` shows, as the user reads it there.
    fn decision(&self, request_id: &str, approve: bool) -> AuthorizationDecision {
        if !approve {
            return AuthorizationDecision::Deny;
        }
        let page = self.get(&format!("/authorize/wait?request={request_id}"));
        let code = page
            .body
            .split("class=\"code\"")
            .nth(1)
            .and_then(|rest| rest.split('>').nth(1))
            .and_then(|rest| rest.split('<').next())
            .expect("the wait page shows a code")
            .to_owned();
        AuthorizationDecision::Approve { user_code: code }
    }

    /// Registers a public client, runs the authorization request and approves
    /// (or denies) it through the desktop's use case; returns the client id
    /// and the redirect the browser follows.
    fn authorize(&self, approve: bool) -> (String, String) {
        let client = self
            .register(json!({"client_name": "Test client", "redirect_uris": [REDIRECT]}))
            .json();
        let client_id = client["client_id"].as_str().unwrap().to_owned();
        let wait = self.start_authorization(&client_id);
        let pending = self.core.api().pending_oauth_authorizations().unwrap();
        assert_eq!(pending.len(), 1);
        self.core
            .api()
            .decide_oauth_authorization(
                pending[0].request_id.expose(),
                self.decision(pending[0].request_id.expose(), approve),
            )
            .unwrap();
        let back = self.get(&wait).location().to_owned();
        (client_id, back)
    }

    /// `GET /authorize` for `client_id`; returns where it sends the browser.
    fn start_authorization(&self, client_id: &str) -> String {
        let query = format!(
            "response_type=code&client_id={client_id}&redirect_uri={}&code_challenge={CHALLENGE}\
             &code_challenge_method=S256&state=st%20ate&scope=cortex",
            encode(REDIRECT)
        );
        let reply = self.get(&format!("/authorize?{query}"));
        let wait = reply.location().to_owned();
        assert!(wait.starts_with("/authorize/wait?request="), "{wait}");
        wait
    }

    /// Exchanges the code of `redirect` for tokens.
    fn exchange(&self, client_id: &str, redirect: &str) -> Value {
        let code = param(redirect, "code").expect("an approved request carries a code");
        let reply = self.token(
            &format!(
                "grant_type=authorization_code&code={}&redirect_uri={}&client_id={client_id}\
                 &code_verifier={VERIFIER}",
                encode(&code),
                encode(REDIRECT)
            ),
            &[],
        );
        assert_eq!(reply.status, 200, "{}", reply.body);
        assert_eq!(reply.header("cache-control"), Some("no-store"));
        reply.json()
    }
}

fn encode(text: &str) -> String {
    text.bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

/// A query parameter of `url`, decoded.
fn param(url: &str, name: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        (key == name).then(|| {
            let bytes = value.as_bytes();
            let mut decoded = Vec::new();
            let mut index = 0;
            while index < bytes.len() {
                if bytes[index] == b'%' {
                    let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap();
                    decoded.push(u8::from_str_radix(hex, 16).unwrap());
                    index += 3;
                } else {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            }
            String::from_utf8(decoded).unwrap()
        })
    })
}

// ---------------------------------------------------------------- the flow --

#[test]
fn a_client_goes_from_the_challenge_to_a_tool_call_once_the_user_approves() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();
    let base = server.base();

    // Discovery, as an MCP client does it from the 401.
    let refused = server.mcp("not-a-token", "tools/list");
    assert_eq!(refused.status, 401);
    let challenge = refused.header("www-authenticate").unwrap();
    assert!(
        challenge.ends_with(", error=\"invalid_token\""),
        "{challenge}"
    );
    let metadata_url = challenge
        .split("resource_metadata=\"")
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap();
    let resource = server.get(metadata_url.trim_start_matches(&base)).json();
    assert_eq!(resource["resource"], format!("{base}/mcp"));
    assert_eq!(resource["authorization_servers"], json!([base]));
    let issuer = server.get("/.well-known/oauth-authorization-server").json();
    assert_eq!(issuer["issuer"], base);
    assert_eq!(issuer["token_endpoint"], format!("{base}/token"));
    assert_eq!(issuer["registration_endpoint"], format!("{base}/register"));
    assert_eq!(issuer["code_challenge_methods_supported"], json!(["S256"]));

    // Registration gives an id, and nothing else: the client is not trusted.
    let registered =
        server.register(json!({"client_name": "Test client", "redirect_uris": [REDIRECT]}));
    assert_eq!(registered.status, 201, "{}", registered.body);
    let client_id = registered.json()["client_id"].as_str().unwrap().to_owned();
    assert_eq!(registered.json()["token_endpoint_auth_method"], "none");
    assert!(server.core.api().oauth_clients().unwrap().is_empty());

    // The browser waits on a page that shows the code of the window.
    let wait = server.start_authorization(&client_id);
    let pending = server.core.api().pending_oauth_authorizations().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].client_name, "Test client");
    assert_eq!(pending[0].redirect_host, "client.example");
    let page = server.get(&wait);
    assert_eq!(page.status, 200);
    assert!(
        page.header("content-type")
            .unwrap()
            .starts_with("text/html")
    );
    assert!(
        page.header("content-security-policy")
            .unwrap()
            .contains("default-src 'none'")
    );
    let shown = match server.decision(pending[0].request_id.expose(), true) {
        AuthorizationDecision::Approve { user_code } => user_code,
        AuthorizationDecision::Deny => unreachable!(),
    };
    assert_eq!(shown.len(), 9);
    assert_eq!(shown.as_bytes()[4], b'-');
    assert!(page.body.contains("http-equiv=\"refresh\""));

    // Approval needs the code of the browser page: the window does not show it.
    let wrong = server.core.api().decide_oauth_authorization(
        pending[0].request_id.expose(),
        AuthorizationDecision::Approve {
            user_code: "ZZZZ-ZZZZ".to_owned(),
        },
    );
    assert_eq!(wrong.unwrap_err().code(), "oauth.code_mismatch");
    assert_eq!(server.get(&wait).status, 200, "still waiting");

    // Approval in the window sends the browser back with a code and the state.
    server
        .core
        .api()
        .decide_oauth_authorization(
            pending[0].request_id.expose(),
            server.decision(pending[0].request_id.expose(), true),
        )
        .unwrap();
    let back = server.get(&wait).location().to_owned();
    assert!(back.starts_with(&format!("{REDIRECT}?code=")), "{back}");
    assert_eq!(param(&back, "state").as_deref(), Some("st ate"));
    assert_eq!(server.core.api().oauth_clients().unwrap().len(), 1);

    // The code with its verifier buys the tokens, once.
    let tokens = server.exchange(&client_id, &back);
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "cortex");
    let access = tokens["access_token"].as_str().unwrap().to_owned();
    let refresh = tokens["refresh_token"].as_str().unwrap().to_owned();
    let code = param(&back, "code").unwrap();
    let again = server.token(
        &format!(
            "grant_type=authorization_code&code={}&redirect_uri={}&client_id={client_id}\
             &code_verifier={VERIFIER}",
            encode(&code),
            encode(REDIRECT)
        ),
        &[],
    );
    assert_eq!(again.status, 400);
    assert_eq!(again.json()["error"], "invalid_grant");

    // The access token is a bearer of the user's power on /mcp.
    let listed = server.mcp(&access, "tools/list");
    assert_eq!(listed.status, 200, "{}", listed.body);
    assert!(listed.json()["result"]["tools"].as_array().unwrap().len() >= 8);

    // A refresh rotates; presenting the spent one revokes the chain.
    let refreshed = server.token(
        &format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"),
        &[],
    );
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    let next = refreshed.json()["refresh_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(next, refresh);
    let reused = server.token(
        &format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"),
        &[],
    );
    assert_eq!(reused.json()["error"], "invalid_grant");
    let after_reuse = server.token(
        &format!("grant_type=refresh_token&refresh_token={next}&client_id={client_id}"),
        &[],
    );
    assert_eq!(
        after_reuse.json()["error"],
        "invalid_grant",
        "the chain is revoked"
    );

    // Nothing secret reached the log; the decisions did.
    let log = setup.log();
    for secret in [&access, &refresh, &next, &code] {
        assert!(!log.contains(secret.as_str()));
    }
    for event in [
        "oauth.client_registered",
        "oauth.authorization_approved",
        "oauth.token_issued",
    ] {
        assert!(log.contains(event), "{event}");
    }
}

#[test]
fn a_denied_request_goes_back_with_access_denied_and_no_client_is_connected() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();

    let (_, back) = server.authorize(false);

    assert_eq!(param(&back, "error").as_deref(), Some("access_denied"));
    assert_eq!(param(&back, "state").as_deref(), Some("st ate"));
    assert_eq!(param(&back, "code"), None);
    assert!(server.core.api().oauth_clients().unwrap().is_empty());
}

#[test]
fn an_unknown_client_or_return_address_gets_a_page_and_is_never_redirected() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();
    let client_id = server.register(json!({"redirect_uris": [REDIRECT]})).json()["client_id"]
        .as_str()
        .unwrap()
        .to_owned();

    for (client, redirect) in [
        ("unknown-client", REDIRECT),
        (client_id.as_str(), "https://evil.example/callback"),
        (client_id.as_str(), "https://client.example/callback/"),
    ] {
        let reply = server.get(&format!(
            "/authorize?response_type=code&client_id={client}&redirect_uri={}\
             &code_challenge={CHALLENGE}&code_challenge_method=S256",
            encode(redirect)
        ));
        assert_eq!(reply.status, 400, "{client} {redirect}");
        assert_eq!(reply.header("location"), None);
        assert!(
            reply
                .header("content-type")
                .unwrap()
                .starts_with("text/html")
        );
    }
    assert!(
        server
            .core
            .api()
            .pending_oauth_authorizations()
            .unwrap()
            .is_empty()
    );

    // A known client and address with a bad request goes back with the error.
    let plain = server.get(&format!(
        "/authorize?response_type=code&client_id={client_id}&redirect_uri={}\
         &code_challenge={CHALLENGE}&code_challenge_method=plain&state=s",
        encode(REDIRECT)
    ));
    assert_eq!(
        param(plain.location(), "error").as_deref(),
        Some("invalid_request")
    );
}

#[test]
fn a_confidential_client_authenticates_with_basic_and_without_it_is_refused() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();
    let registered = server
        .register(json!({
            "client_name": "Confidential",
            "redirect_uris": [REDIRECT],
            "token_endpoint_auth_method": "client_secret_basic"
        }))
        .json();
    let client_id = registered["client_id"].as_str().unwrap().to_owned();
    let secret = registered["client_secret"].as_str().unwrap().to_owned();
    let wait = server.start_authorization(&client_id);
    let pending = server.core.api().pending_oauth_authorizations().unwrap();
    server
        .core
        .api()
        .decide_oauth_authorization(
            pending[0].request_id.expose(),
            server.decision(pending[0].request_id.expose(), true),
        )
        .unwrap();
    let back = server.get(&wait).location().to_owned();
    let code = param(&back, "code").unwrap();
    let form = format!(
        "grant_type=authorization_code&code={}&redirect_uri={}&code_verifier={VERIFIER}",
        encode(&code),
        encode(REDIRECT)
    );

    // The id alone does not authenticate a client that registered a secret.
    let anonymous = server.token(&format!("{form}&client_id={client_id}"), &[]);
    assert_eq!(anonymous.status, 401);
    assert_eq!(anonymous.json()["error"], "invalid_client");

    let basic = base64(&format!("{}:{}", encode(&client_id), encode(&secret)));
    let accepted = server.token(&form, &[("Authorization", &format!("Basic {basic}"))]);
    assert_eq!(accepted.status, 200, "{}", accepted.body);
}

#[test]
fn revoking_a_client_in_the_window_ends_its_access_at_once() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();
    let (client_id, back) = server.authorize(true);
    let access = server.exchange(&client_id, &back)["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(server.mcp(&access, "tools/list").status, 200);

    server.core.api().revoke_oauth_client(&client_id).unwrap();

    assert_eq!(server.mcp(&access, "tools/list").status, 401);
    assert!(server.core.api().oauth_clients().unwrap().is_empty());
}

#[test]
fn a_restart_keeps_connected_clients_and_refresh_tokens_but_no_access_token() {
    let setup = Setup::new(json!({"port": 0}));
    let (client_id, access, refresh) = {
        let server = setup.boot();
        let (client_id, back) = server.authorize(true);
        let tokens = server.exchange(&client_id, &back);
        (
            client_id,
            tokens["access_token"].as_str().unwrap().to_owned(),
            tokens["refresh_token"].as_str().unwrap().to_owned(),
        )
    };

    let server = setup.boot();

    assert_eq!(server.core.api().oauth_clients().unwrap().len(), 1);
    assert_eq!(server.mcp(&access, "tools/list").status, 401);
    let refreshed = server.token(
        &format!("grant_type=refresh_token&refresh_token={refresh}&client_id={client_id}"),
        &[],
    );
    assert_eq!(refreshed.status, 200, "{}", refreshed.body);
    let access = refreshed.json()["access_token"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(server.mcp(&access, "tools/list").status, 200);
}

#[test]
fn through_a_tunnel_the_public_host_is_the_base_and_other_hosts_are_refused() {
    let setup = Setup::new(json!({"port": 0, "public_url": PUBLIC}));
    let server = setup.boot();
    let public_host = PUBLIC.trim_start_matches("https://");
    assert_eq!(server.core.mcp_public_url(), Some(PUBLIC));

    let metadata = server.send(
        "GET",
        "/.well-known/oauth-authorization-server",
        Some(public_host),
        &[],
        None,
    );
    assert_eq!(metadata.status, 200);
    assert_eq!(metadata.json()["issuer"], PUBLIC);
    assert_eq!(metadata.json()["token_endpoint"], format!("{PUBLIC}/token"));
    // A client on this machine reads the metadata of the URL it connected to.
    let local = server.get("/.well-known/oauth-authorization-server").json();
    assert_eq!(local["issuer"], server.base());

    // The 401 of a client from another origin (ChatGPT's backend) is not a 403.
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}).to_string();
    let from_chatgpt = server.send(
        "POST",
        "/mcp",
        Some(public_host),
        &[("Origin", "https://chatgpt.com")],
        Some(("application/json", &body)),
    );
    assert_eq!(from_chatgpt.status, 401);
    assert!(
        from_chatgpt
            .header("www-authenticate")
            .unwrap()
            .contains(&format!("{PUBLIC}/.well-known/oauth-protected-resource"))
    );

    let elsewhere = server.send(
        "GET",
        "/.well-known/oauth-protected-resource",
        Some("evil.example"),
        &[],
        None,
    );
    assert_eq!(elsewhere.status, 403);

    // The resource of a request must be this one.
    let client_id = server.register(json!({"redirect_uris": [REDIRECT]})).json()["client_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let wrong_target = server.get(&format!(
        "/authorize?response_type=code&client_id={client_id}&redirect_uri={}\
         &code_challenge={CHALLENGE}&code_challenge_method=S256&resource={}",
        encode(REDIRECT),
        encode("https://other.example/mcp")
    ));
    assert_eq!(
        param(wrong_target.location(), "error").as_deref(),
        Some("invalid_target")
    );
    let right_target = server.get(&format!(
        "/authorize?response_type=code&client_id={client_id}&redirect_uri={}\
         &code_challenge={CHALLENGE}&code_challenge_method=S256&resource={}",
        encode(REDIRECT),
        encode(&format!("{PUBLIC}/mcp"))
    ));
    assert!(
        right_target
            .location()
            .starts_with("/authorize/wait?request=")
    );
}

#[test]
fn a_registration_with_a_bad_return_address_is_refused_with_the_rfc_7591_error() {
    let setup = Setup::new(json!({"port": 0}));
    let server = setup.boot();

    for uris in [
        json!([]),
        json!(["http://client.example/callback"]),
        json!(["https://client.example/callback#fragment"]),
    ] {
        let reply = server.register(json!({"redirect_uris": uris}));
        assert_eq!(reply.status, 400, "{uris}");
        assert_eq!(reply.json()["error"], "invalid_redirect_uri", "{uris}");
    }
    let loopback = server.register(json!({"redirect_uris": ["http://127.0.0.1:8976/callback"]}));
    assert_eq!(loopback.status, 201, "{}", loopback.body);
    let not_json = server.send(
        "POST",
        "/register",
        None,
        &[],
        Some(("application/json", "[1]")),
    );
    assert_eq!(not_json.json()["error"], "invalid_client_metadata");
}

fn base64(text: &str) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = text.as_bytes();
    let mut encoded = String::new();
    for chunk in bytes.chunks(3) {
        let value = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |value, (index, byte)| {
                value | u32::from(*byte) << (16 - 8 * index)
            });
        for index in 0..4 {
            if index <= chunk.len() {
                encoded.push(char::from(
                    ALPHABET[(value >> (18 - 6 * index) & 63) as usize],
                ));
            } else {
                encoded.push('=');
            }
        }
    }
    encoded
}
