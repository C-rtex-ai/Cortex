//! The OAuth 2.1 routes of the MCP server (ADR 0010): discovery (RFC 9728,
//! RFC 8414), dynamic client registration (RFC 7591), the authorization
//! request with its wait page, and the token endpoint (RFC 6749 with PKCE).
//! This module only reads what arrives and writes what the Core answers: who
//! may register, what a request must carry, who approved it and which code or
//! token is still good are decided by the use cases of the Cortex API.

use cortex_application::{
    AuthorizationOutcome, AuthorizationRequest, AuthorizationStart, ClientAuth, ClientRegistration,
    CodeExchange, CortexApi, CortexError, ErrorCategory, IssuedTokens, RefreshExchange,
    RegisteredClient, Secret,
};
use serde_json::{Value, json};

use crate::html;
use crate::http::{Head, Response};
use crate::url::{self, Params, ParamsError};

const SCOPE: &str = "cortex";
const PROTECTED_RESOURCE: &str = "/.well-known/oauth-protected-resource";
const AUTHORIZATION_SERVER: &str = "/.well-known/oauth-authorization-server";

/// An OAuth route of the server, by its path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Endpoint {
    ProtectedResource,
    AuthorizationServer,
    Register,
    Authorize,
    AuthorizeWait,
    Token,
}

impl Endpoint {
    /// The route `path` names, if it is one of the OAuth routes.
    pub(crate) fn of(path: &str) -> Option<Self> {
        Some(match path {
            "/.well-known/oauth-protected-resource"
            | "/.well-known/oauth-protected-resource/mcp" => Self::ProtectedResource,
            AUTHORIZATION_SERVER => Self::AuthorizationServer,
            "/register" => Self::Register,
            "/authorize" => Self::Authorize,
            "/authorize/wait" => Self::AuthorizeWait,
            "/token" => Self::Token,
            _ => return None,
        })
    }

    /// The only method the route answers.
    pub(crate) fn method(self) -> &'static str {
        match self {
            Self::Register | Self::Token => "POST",
            Self::ProtectedResource
            | Self::AuthorizationServer
            | Self::Authorize
            | Self::AuthorizeWait => "GET",
        }
    }

    /// The media type of the body of a `POST` route.
    pub(crate) fn body_type(self) -> Option<&'static str> {
        match self {
            Self::Register => Some("application/json"),
            Self::Token => Some("application/x-www-form-urlencoded"),
            _ => None,
        }
    }
}

/// The `WWW-Authenticate` of a `401` on `/mcp` (RFC 9728 section 5.1): where
/// the client finds how to get a token.
pub(crate) fn challenge(base: &str) -> String {
    format!("Bearer resource_metadata=\"{base}{PROTECTED_RESOURCE}\"")
}

/// Answers `endpoint`. `base` is `B` of ADR 0010: the public URL, or the local
/// origin of the server.
pub(crate) fn respond(
    api: &CortexApi,
    base: &str,
    endpoint: Endpoint,
    head: &Head,
    body: &[u8],
) -> Response {
    match endpoint {
        Endpoint::ProtectedResource => Response::json(
            200,
            &json!({
                "resource": format!("{base}/mcp"),
                "authorization_servers": [base],
                "bearer_methods_supported": ["header"],
                "scopes_supported": [SCOPE],
                "resource_name": "Cortex",
            }),
        ),
        Endpoint::AuthorizationServer => Response::json(
            200,
            &json!({
                "issuer": base,
                "authorization_endpoint": format!("{base}/authorize"),
                "token_endpoint": format!("{base}/token"),
                "registration_endpoint": format!("{base}/register"),
                "response_types_supported": ["code"],
                "grant_types_supported": ["authorization_code", "refresh_token"],
                "code_challenge_methods_supported": ["S256"],
                "token_endpoint_auth_methods_supported":
                    ["none", "client_secret_post", "client_secret_basic"],
                "scopes_supported": [SCOPE],
            }),
        ),
        Endpoint::Register => register(api, body),
        Endpoint::Authorize => authorize(api, head),
        Endpoint::AuthorizeWait => wait(api, head),
        Endpoint::Token => token(api, head, body),
    }
}

// --------------------------------------------------------------- register --

fn register(api: &CortexApi, body: &[u8]) -> Response {
    let registration = match registration(body) {
        Ok(registration) => registration,
        Err(description) => {
            return oauth_error(400, "invalid_client_metadata", description);
        }
    };
    match api.register_oauth_client(registration) {
        Ok(client) => {
            Response::json(201, &registered(&client)).with_header("Cache-Control", "no-store")
        }
        Err(error) => error_response(&error, false),
    }
}

/// The fields of RFC 7591 the Core reads; the others are ignored, as the RFC
/// allows. A field of the wrong type is an error, never a guess.
fn registration(body: &[u8]) -> Result<ClientRegistration, &'static str> {
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(body) else {
        return Err("The body must be a JSON object");
    };
    let text = |name: &str| -> Result<Option<String>, &'static str> {
        match fields.get(name) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(value)) => Ok(Some(value.clone())),
            Some(_) => Err("client_name and token_endpoint_auth_method must be strings"),
        }
    };
    let redirect_uris = match fields.get("redirect_uris") {
        Some(Value::Array(uris)) => uris
            .iter()
            .map(|uri| uri.as_str().map(str::to_owned))
            .collect::<Option<Vec<_>>>()
            .ok_or("redirect_uris must be an array of strings")?,
        None | Some(Value::Null) => Vec::new(),
        Some(_) => return Err("redirect_uris must be an array of strings"),
    };
    Ok(ClientRegistration {
        client_name: text("client_name")?,
        redirect_uris,
        token_endpoint_auth_method: text("token_endpoint_auth_method")?,
    })
}

fn registered(client: &RegisteredClient) -> Value {
    let mut body = json!({
        "client_id": client.client_id,
        "client_id_issued_at": client.client_id_issued_at.as_unix_millis() / 1000,
        "client_name": client.client_name,
        "redirect_uris": client.redirect_uris,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": client.token_endpoint_auth_method.as_str(),
        "scope": SCOPE,
    });
    if let Some(secret) = &client.client_secret {
        body["client_secret"] = json!(secret.expose());
        body["client_secret_expires_at"] = json!(0);
    }
    body
}

// -------------------------------------------------------------- authorize --

fn authorize(api: &CortexApi, head: &Head) -> Response {
    let params = match query(head) {
        Ok(params) => params,
        Err(page) => return page,
    };
    let request = AuthorizationRequest {
        client_id: params.text("client_id"),
        redirect_uri: params.text("redirect_uri"),
        response_type: params.text("response_type"),
        code_challenge: params.text("code_challenge"),
        code_challenge_method: params.text("code_challenge_method"),
        state: params.text("state"),
        scope: params.text("scope"),
        resource: params.text("resource"),
    };
    match api.begin_oauth_authorization(request) {
        // Relative, so the browser stays on whatever host brought it here.
        Ok(AuthorizationStart::Pending { request_id }) => Response::redirect(&format!(
            "/authorize/wait?request={}",
            url::percent_encode(request_id.expose())
        )),
        Ok(AuthorizationStart::Refused(redirect)) => {
            Response::redirect(&url::client_redirect_url(&redirect))
        }
        Err(error) if error.code() == "oauth.unknown_client" => page(
            400,
            "Unknown client",
            "This client is not registered with Cortex, or its return address does not match the \
             one it registered. Start the connection again from your client.",
        ),
        Err(error) => unavailable_page(&error),
    }
}

fn wait(api: &CortexApi, head: &Head) -> Response {
    let params = match query(head) {
        Ok(params) => params,
        Err(page) => return page,
    };
    let Some(request_id) = params.get("request") else {
        return page(
            400,
            "Missing request",
            "This page needs the request it waits for.",
        );
    };
    match api.oauth_authorization_outcome(request_id) {
        Ok(AuthorizationOutcome::Waiting(waiting)) => {
            Response::html(200, html::wait_page(&waiting))
        }
        Ok(AuthorizationOutcome::Redirect(redirect)) => {
            Response::redirect(&url::client_redirect_url(&redirect))
        }
        Ok(AuthorizationOutcome::Unknown) => page(
            404,
            "Request expired",
            "This authorization request expired or was already used. Start the connection again \
             from your client.",
        ),
        Err(error) => unavailable_page(&error),
    }
}

/// The query of a `GET` route; a malformed or repeated parameter is a page
/// that says so (the browser has nowhere safe to be sent yet).
fn query(head: &Head) -> Result<Params, Response> {
    let text = head.target.split_once('?').map_or("", |(_, query)| query);
    url::parse_params(text).map_err(|error| {
        let message = match error {
            ParamsError::Repeated => "A parameter of the request appears more than once.",
            ParamsError::Malformed => "The parameters of the request cannot be read.",
        };
        page(400, "Invalid request", message)
    })
}

fn page(status: u16, heading: &str, message: &str) -> Response {
    Response::html(status, html::error_page(heading, message))
}

/// The page of a failure that is not about the request. Its message may name
/// files of this machine, so the page only gives the reference to find it in
/// the log.
fn unavailable_page(error: &CortexError) -> Response {
    let status = if error.category() == ErrorCategory::User {
        503
    } else {
        500
    };
    page(
        status,
        "Cortex cannot answer now",
        &format!(
            "Try again in a moment. If it keeps failing, the reference {} identifies the \
             problem in the Cortex log.",
            error.correlation_id().as_str()
        ),
    )
}

// ------------------------------------------------------------------ token --

fn token(api: &CortexApi, head: &Head, body: &[u8]) -> Response {
    let Ok(text) = std::str::from_utf8(body) else {
        return oauth_error(400, "invalid_request", "The body is not UTF-8");
    };
    let params = match url::parse_params(text) {
        Ok(params) => params,
        Err(ParamsError::Repeated) => {
            return oauth_error(400, "invalid_request", "A parameter appears more than once");
        }
        Err(ParamsError::Malformed) => {
            return oauth_error(400, "invalid_request", "The body cannot be read as a form");
        }
    };
    let used_basic = head.header("authorization").is_some_and(|value| {
        value
            .get(..6)
            .is_some_and(|scheme| scheme.eq_ignore_ascii_case("basic "))
    });
    let basic = match url::basic_credentials(head.header("authorization")) {
        Ok(basic) => basic.map(|(user, password)| (user, Secret::new(password))),
        Err(()) => {
            return oauth_error(
                401,
                "invalid_client",
                "The Basic credentials cannot be read",
            )
            .with_header("WWW-Authenticate", "Basic realm=\"cortex\"");
        }
    };
    let client = ClientAuth {
        client_id: params.text("client_id"),
        // Some clients always send the field, empty for a public client.
        client_secret: params
            .text("client_secret")
            .filter(|secret| !secret.is_empty())
            .map(Secret::new),
        basic,
    };
    let secret = |name: &str| params.text(name).map(Secret::new);
    let issued = match params.get("grant_type") {
        Some("authorization_code") => api.exchange_oauth_code(CodeExchange {
            client,
            code: secret("code"),
            redirect_uri: params.text("redirect_uri"),
            code_verifier: secret("code_verifier"),
        }),
        Some("refresh_token") => api.refresh_oauth_token(RefreshExchange {
            client,
            refresh_token: secret("refresh_token"),
            scope: params.text("scope"),
        }),
        Some(_) => {
            return oauth_error(
                400,
                "unsupported_grant_type",
                "The grant_type must be authorization_code or refresh_token",
            );
        }
        None => {
            return oauth_error(
                400,
                "invalid_request",
                "The grant_type parameter is required",
            );
        }
    };
    match issued {
        Ok(tokens) => tokens_response(&tokens),
        Err(error) => error_response(&error, used_basic),
    }
}

fn tokens_response(tokens: &IssuedTokens) -> Response {
    Response::json(
        200,
        &json!({
            "access_token": tokens.access_token.expose(),
            "token_type": "Bearer",
            "expires_in": tokens.expires_in_secs,
            "refresh_token": tokens.refresh_token.expose(),
            "scope": tokens.scope,
        }),
    )
    .with_header("Cache-Control", "no-store")
    .with_header("Pragma", "no-cache")
}

// ----------------------------------------------------------------- errors --

/// An RFC 6749 / RFC 7591 error body.
fn oauth_error(status: u16, error: &str, description: &str) -> Response {
    Response::json(
        status,
        &json!({ "error": error, "error_description": description }),
    )
    .with_header("Cache-Control", "no-store")
}

/// The OAuth error of a refusal of the Core: its code names the RFC error
/// (`oauth.invalid_grant` is `invalid_grant`); anything else is the server's.
/// `used_basic`: the client authenticated with `Authorization: Basic`, the only
/// case RFC 6749 section 5.2 answers with a Basic challenge.
fn error_response(error: &CortexError, used_basic: bool) -> Response {
    refusal(
        error.code(),
        error.category(),
        error.message(),
        error.correlation_id().as_str(),
        used_basic,
    )
}

fn refusal(
    code: &str,
    category: ErrorCategory,
    message: &str,
    reference: &str,
    used_basic: bool,
) -> Response {
    match code.strip_prefix("oauth.") {
        Some("invalid_client") => {
            let response = oauth_error(401, "invalid_client", message);
            if used_basic {
                response.with_header("WWW-Authenticate", "Basic realm=\"cortex\"")
            } else {
                response
            }
        }
        Some(
            code @ ("invalid_grant"
            | "invalid_request"
            | "invalid_scope"
            | "invalid_redirect_uri"
            | "invalid_client_metadata"),
        ) => oauth_error(400, code, message),
        Some("temporarily_unavailable") => oauth_error(503, "temporarily_unavailable", message),
        // Not a refusal of the request: its message may name files of this
        // machine, and these routes are anonymous. The log has it.
        _ => {
            let description = format!("Cortex cannot answer now (reference {reference})");
            if category == ErrorCategory::User {
                oauth_error(503, "temporarily_unavailable", &description)
            } else {
                oauth_error(500, "server_error", &description)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_routes_are_found_by_path_with_their_method_and_body_type() {
        let cases = [
            (
                "/.well-known/oauth-protected-resource",
                Endpoint::ProtectedResource,
                "GET",
                None,
            ),
            (
                "/.well-known/oauth-protected-resource/mcp",
                Endpoint::ProtectedResource,
                "GET",
                None,
            ),
            (
                "/.well-known/oauth-authorization-server",
                Endpoint::AuthorizationServer,
                "GET",
                None,
            ),
            (
                "/register",
                Endpoint::Register,
                "POST",
                Some("application/json"),
            ),
            ("/authorize", Endpoint::Authorize, "GET", None),
            ("/authorize/wait", Endpoint::AuthorizeWait, "GET", None),
            (
                "/token",
                Endpoint::Token,
                "POST",
                Some("application/x-www-form-urlencoded"),
            ),
        ];
        for (path, endpoint, method, body_type) in cases {
            assert_eq!(Endpoint::of(path), Some(endpoint), "{path}");
            assert_eq!(endpoint.method(), method, "{path}");
            assert_eq!(endpoint.body_type(), body_type, "{path}");
        }
        for other in [
            "/mcp",
            "/",
            "/.well-known/openid-configuration",
            "/token/",
            "/authorize/x",
        ] {
            assert_eq!(Endpoint::of(other), None, "{other}");
        }
    }

    #[test]
    fn the_challenge_points_at_the_protected_resource_metadata() {
        assert_eq!(
            challenge("https://cortex.example"),
            "Bearer resource_metadata=\"https://cortex.example/.well-known/oauth-protected-resource\""
        );
    }

    #[test]
    fn a_registration_reads_the_rfc_7591_fields_and_refuses_wrong_types() {
        let read = registration(
            br#"{"client_name":"ChatGPT","redirect_uris":["https://chatgpt.com/cb"],
                 "token_endpoint_auth_method":"client_secret_post","grant_types":["x"]}"#,
        )
        .unwrap();
        assert_eq!(read.client_name.as_deref(), Some("ChatGPT"));
        assert_eq!(read.redirect_uris, ["https://chatgpt.com/cb"]);
        assert_eq!(
            read.token_endpoint_auth_method.as_deref(),
            Some("client_secret_post")
        );

        for body in [
            &b"[]"[..],
            b"not json",
            br#"{"redirect_uris":"https://x.example/cb"}"#,
            br#"{"redirect_uris":[1]}"#,
            br#"{"redirect_uris":["https://x.example/cb"],"client_name":7}"#,
        ] {
            assert!(
                registration(body).is_err(),
                "{}",
                String::from_utf8_lossy(body)
            );
        }
    }

    // A surface cannot build a `CortexError` (no `CorrelationId`): the mapping
    // is checked on the code and the category it reads.
    #[test]
    fn core_refusals_become_the_oauth_errors_they_name() {
        let cases = [
            (
                "oauth.temporarily_unavailable",
                ErrorCategory::User,
                503,
                "temporarily_unavailable",
            ),
            (
                "oauth.invalid_client",
                ErrorCategory::User,
                401,
                "invalid_client",
            ),
            (
                "oauth.invalid_grant",
                ErrorCategory::User,
                400,
                "invalid_grant",
            ),
            (
                "oauth.invalid_request",
                ErrorCategory::User,
                400,
                "invalid_request",
            ),
            (
                "oauth.invalid_scope",
                ErrorCategory::User,
                400,
                "invalid_scope",
            ),
            (
                "oauth.invalid_redirect_uri",
                ErrorCategory::User,
                400,
                "invalid_redirect_uri",
            ),
            (
                "oauth.invalid_client_metadata",
                ErrorCategory::User,
                400,
                "invalid_client_metadata",
            ),
            (
                "core.not_ready",
                ErrorCategory::User,
                503,
                "temporarily_unavailable",
            ),
            (
                "storage.write_failed",
                ErrorCategory::Integration,
                500,
                "server_error",
            ),
        ];
        for (code, category, status, error) in cases {
            let response = refusal(code, category, "why", "ref-1", false);
            assert_eq!(response.status, status, "{code}");
            let body: Value = serde_json::from_str(response.body_text()).unwrap();
            assert_eq!(body["error"], error, "{code}");
            let description = body["error_description"].as_str().unwrap();
            if code.starts_with("oauth.") {
                assert_eq!(description, "why", "{code}");
            } else {
                // The message of the Core may name local files: never sent.
                assert!(!description.contains("why"), "{code}");
                assert!(description.contains("ref-1"), "{code}");
            }
            assert_eq!(response.header("cache-control"), Some("no-store"));
        }
        let challenge = |used_basic| {
            refusal(
                "oauth.invalid_client",
                ErrorCategory::User,
                "why",
                "r",
                used_basic,
            )
            .header("www-authenticate")
            .map(str::to_owned)
        };
        assert_eq!(challenge(true).as_deref(), Some("Basic realm=\"cortex\""));
        assert_eq!(
            challenge(false),
            None,
            "only a client that used Basic gets one"
        );
    }
}
