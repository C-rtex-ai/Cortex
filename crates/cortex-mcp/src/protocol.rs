//! JSON-RPC 2.0 and the MCP methods the server answers (ADR 0008). Pure: it
//! turns the bytes of a request body into the message to send back, and calls
//! a tool through the function it is given, so it knows nothing of HTTP or of
//! the Core.

use serde_json::{Map, Value, json};

use crate::tools;

/// Protocol versions the server speaks, newest first.
const SUPPORTED_VERSIONS: [&str; 3] = ["2025-11-25", "2025-06-18", "2025-03-26"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

/// What goes back for one body.
#[derive(Debug, PartialEq)]
pub(crate) enum Reply {
    /// A JSON-RPC response, with HTTP `200`.
    Json(Value),
    /// A notification or a response of the client: nothing to answer, HTTP
    /// `202`.
    Accepted,
}

/// A JSON-RPC error on its way to becoming a response.
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Answers the message in `body`; `call_tool` runs a tool by name and returns
/// its result, or `None` when there is no such tool.
pub(crate) fn handle(body: &[u8], call_tool: &dyn Fn(&str, Value) -> Option<Value>) -> Reply {
    let message: Value = match serde_json::from_slice(body) {
        Ok(message) => message,
        Err(_) => {
            return failure(
                &Value::Null,
                RpcError::new(PARSE_ERROR, "Parse error: the body is not valid JSON"),
            );
        }
    };
    let mut message = match message {
        Value::Object(message) => message,
        Value::Array(_) => {
            return failure(
                &Value::Null,
                RpcError::new(INVALID_REQUEST, "JSON-RPC batches are not supported"),
            );
        }
        _ => {
            return failure(
                &Value::Null,
                RpcError::new(INVALID_REQUEST, "A JSON-RPC message must be an object"),
            );
        }
    };
    if message.get("jsonrpc") != Some(&json!("2.0")) {
        let id = valid_id(message.get("id")).unwrap_or(Value::Null);
        return failure(
            &id,
            RpcError::new(INVALID_REQUEST, "`jsonrpc` must be the string \"2.0\""),
        );
    }
    let has_id = message.contains_key("id");
    match message.remove("method") {
        Some(Value::String(method)) => {
            if !has_id {
                return Reply::Accepted;
            }
            let Some(id) = valid_id(message.get("id")) else {
                return failure(
                    &Value::Null,
                    RpcError::new(INVALID_REQUEST, "`id` must be a string or a number"),
                );
            };
            let params = message.remove("params");
            match dispatch(&method, params, call_tool) {
                Ok(result) => Reply::Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })),
                Err(error) => failure(&id, error),
            }
        }
        Some(_) => failure(
            &valid_id(message.get("id")).unwrap_or(Value::Null),
            RpcError::new(INVALID_REQUEST, "`method` must be a string"),
        ),
        // A response of the client to a request of the server: the server
        // sends none, so it only acknowledges it.
        None if has_id && (message.contains_key("result") != message.contains_key("error")) => {
            Reply::Accepted
        }
        None => failure(
            &valid_id(message.get("id")).unwrap_or(Value::Null),
            RpcError::new(INVALID_REQUEST, "The message is not a request"),
        ),
    }
}

/// `id` when it is a string or a number, as MCP requires.
fn valid_id(id: Option<&Value>) -> Option<Value> {
    id.filter(|id| id.is_string() || id.is_number()).cloned()
}

fn failure(id: &Value, error: RpcError) -> Reply {
    Reply::Json(json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": error.code, "message": error.message },
    }))
}

fn dispatch(
    method: &str,
    params: Option<Value>,
    call_tool: &dyn Fn(&str, Value) -> Option<Value>,
) -> Result<Value, RpcError> {
    match method {
        "initialize" => initialize(params),
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::catalog() })),
        "tools/call" => tools_call(params, call_tool),
        _ => Err(RpcError::new(
            METHOD_NOT_FOUND,
            format!("Method not found: {}", shorten(method)),
        )),
    }
}

/// Echoes the version the client asks for when the server speaks it, else
/// offers its newest, which the client then accepts or leaves.
fn initialize(params: Option<Value>) -> Result<Value, RpcError> {
    let requested = params
        .as_ref()
        .and_then(|params| params.get("protocolVersion"))
        .and_then(Value::as_str)
        .ok_or_else(|| {
            RpcError::new(
                INVALID_PARAMS,
                "Invalid params: `protocolVersion` must be a string",
            )
        })?;
    let version = SUPPORTED_VERSIONS
        .into_iter()
        .find(|version| *version == requested)
        .unwrap_or(SUPPORTED_VERSIONS[0]);
    Ok(json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": "cortex", "version": env!("CARGO_PKG_VERSION") },
    }))
}

fn tools_call(
    params: Option<Value>,
    call_tool: &dyn Fn(&str, Value) -> Option<Value>,
) -> Result<Value, RpcError> {
    let Some(Value::Object(mut params)) = params else {
        return Err(RpcError::new(
            INVALID_PARAMS,
            "Invalid params: expected an object with `name` and `arguments`",
        ));
    };
    let name = match params.remove("name") {
        Some(Value::String(name)) => name,
        _ => {
            return Err(RpcError::new(
                INVALID_PARAMS,
                "Invalid params: `name` must be the name of a tool",
            ));
        }
    };
    let arguments = params
        .remove("arguments")
        .unwrap_or_else(|| Value::Object(Map::new()));
    call_tool(&name, arguments)
        .ok_or_else(|| RpcError::new(INVALID_PARAMS, format!("Unknown tool: {}", shorten(&name))))
}

/// A client-supplied name, bounded before it goes into a message.
fn shorten(text: &str) -> String {
    const LIMIT: usize = 80;
    let mut shortened: String = text.chars().take(LIMIT).collect();
    if text.chars().count() > LIMIT {
        shortened.push('…');
    }
    shortened
}

#[cfg(test)]
mod tests {
    use super::*;

    fn no_tools(_: &str, _: Value) -> Option<Value> {
        None
    }

    fn send(body: &str) -> Reply {
        handle(body.as_bytes(), &no_tools)
    }

    fn json_of(reply: Reply) -> Value {
        match reply {
            Reply::Json(value) => value,
            Reply::Accepted => panic!("expected a JSON-RPC response"),
        }
    }

    fn error_of(body: &str) -> (Value, i64) {
        let response = json_of(send(body));
        assert_eq!(response["jsonrpc"], "2.0");
        (
            response["id"].clone(),
            response["error"]["code"].as_i64().unwrap(),
        )
    }

    #[test]
    fn initialize_echoes_a_supported_version() {
        for version in SUPPORTED_VERSIONS {
            let response = json_of(send(&format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"{version}","capabilities":{{}}}}}}"#
            )));
            assert_eq!(response["id"], 1);
            assert_eq!(response["result"]["protocolVersion"], version);
        }
    }

    #[test]
    fn initialize_offers_the_newest_version_for_an_unknown_one() {
        let response = json_of(send(
            r#"{"jsonrpc":"2.0","id":"a","method":"initialize","params":{"protocolVersion":"1999-01-01"}}"#,
        ));

        assert_eq!(response["id"], "a");
        let result = &response["result"];
        assert_eq!(result["protocolVersion"], "2025-11-25");
        assert_eq!(
            result["capabilities"],
            json!({"tools": {"listChanged": false}})
        );
        assert_eq!(result["serverInfo"]["name"], "cortex");
        assert_eq!(result["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn initialize_needs_a_protocol_version() {
        let (id, code) = error_of(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#);
        assert_eq!((id, code), (json!(1), INVALID_PARAMS));
        let (_, code) = error_of(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":3}}"#,
        );
        assert_eq!(code, INVALID_PARAMS);
    }

    #[test]
    fn ping_answers_with_an_empty_result() {
        let response = json_of(send(r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#));
        assert_eq!(response["result"], json!({}));
    }

    #[test]
    fn tools_list_returns_the_catalog() {
        let response = json_of(send(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#));
        assert_eq!(response["result"]["tools"], tools::catalog());
    }

    #[test]
    fn notifications_and_client_responses_need_no_answer() {
        for body in [
            r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            r#"{"jsonrpc":"2.0","method":"notifications/anything","params":{"a":1}}"#,
            r#"{"jsonrpc":"2.0","id":3,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":"x","error":{"code":-1,"message":"no"}}"#,
        ] {
            assert_eq!(send(body), Reply::Accepted, "{body}");
        }
    }

    #[test]
    fn invalid_json_is_a_parse_error_with_a_null_id() {
        for body in [
            "",
            "{",
            "not json",
            r#"{"jsonrpc":"2.0","id":1,"method":"ping"} trailing"#,
        ] {
            assert_eq!(error_of(body), (Value::Null, PARSE_ERROR), "{body:?}");
        }
        let invalid_utf8 = handle(b"{\"jsonrpc\":\"\xFF\"}", &no_tools);
        assert_eq!(json_of(invalid_utf8)["error"]["code"], PARSE_ERROR);
    }

    #[test]
    fn batches_and_non_objects_are_invalid_requests() {
        for body in [
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"}]"#,
            "[]",
            "1",
            r#""text""#,
            "null",
        ] {
            assert_eq!(error_of(body), (Value::Null, INVALID_REQUEST), "{body}");
        }
    }

    #[test]
    fn a_message_that_is_not_a_well_formed_request_is_invalid() {
        // Wrong or missing version keep the id they carry; an id that is not
        // a string or a number does not count.
        assert_eq!(
            error_of(r#"{"jsonrpc":"1.0","id":4,"method":"ping"}"#),
            (json!(4), INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"id":"k","method":"ping"}"#),
            (json!("k"), INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"jsonrpc":"2.0","id":null,"method":"ping"}"#),
            (Value::Null, INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#),
            (Value::Null, INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"jsonrpc":"2.0","id":5,"method":7}"#),
            (json!(5), INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"jsonrpc":"2.0","id":5}"#),
            (json!(5), INVALID_REQUEST)
        );
        assert_eq!(
            error_of(r#"{"jsonrpc":"2.0","id":5,"result":1,"error":{}}"#),
            (json!(5), INVALID_REQUEST)
        );
    }

    #[test]
    fn an_unknown_method_is_not_found() {
        let response = json_of(send(
            r#"{"jsonrpc":"2.0","id":8,"method":"resources/list"}"#,
        ));
        assert_eq!(response["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(response["id"], 8);
    }

    #[test]
    fn tools_call_passes_the_name_and_arguments_and_returns_the_result() {
        let echo = |name: &str, arguments: Value| {
            (name == "echo").then(|| json!({"name": name, "arguments": arguments}))
        };
        let reply = handle(
            br#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"echo","arguments":{"a":1}}}"#,
            &echo,
        );
        assert_eq!(
            json_of(reply)["result"],
            json!({"name": "echo", "arguments": {"a": 1}})
        );

        // Absent arguments reach the tool as an empty object.
        let reply = handle(
            br#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"echo"}}"#,
            &echo,
        );
        assert_eq!(json_of(reply)["result"]["arguments"], json!({}));
    }

    #[test]
    fn tools_call_with_an_unknown_tool_or_bad_params_is_invalid_params() {
        for body in [
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"nope"}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":5}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{}}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call","params":[]}"#,
            r#"{"jsonrpc":"2.0","id":9,"method":"tools/call"}"#,
        ] {
            assert_eq!(error_of(body), (json!(9), INVALID_PARAMS), "{body}");
        }
    }

    #[test]
    fn a_long_name_is_bounded_in_the_message() {
        let name = "x".repeat(10_000);
        let response = json_of(send(&format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"{name}"}}"#
        )));
        assert!(response["error"]["message"].as_str().unwrap().len() < 200);
    }
}
