//! The Cortex MCP endpoint of the session: where it is, the credential that
//! says who calls, and one JSON-RPC request over HTTP per call. Nothing here
//! decides anything: the Core resolves the caller from the credential and
//! checks every call.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use serde_json::{Value, json};

use crate::Failure;

pub(crate) const URL_VARIABLE: &str = "CORTEX_MCP_URL";
pub(crate) const TOKEN_VARIABLE: &str = "CORTEX_MCP_TOKEN";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REPLY_TIMEOUT: Duration = Duration::from_secs(60);
/// Most bytes of a reply this command reads.
const MAX_REPLY_BYTES: usize = 2 * 1024 * 1024;

pub(crate) struct Endpoint {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) path: String,
    token: String,
}

impl Endpoint {
    pub(crate) fn from_environment(
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Self, String> {
        let missing = |name: &str| {
            format!(
                "{name} is not set: this command works inside an agent session that Cortex \
                 started, or where you set {URL_VARIABLE} and {TOKEN_VARIABLE} yourself"
            )
        };
        let url = environment(URL_VARIABLE).ok_or_else(|| missing(URL_VARIABLE))?;
        let token = environment(TOKEN_VARIABLE).ok_or_else(|| missing(TOKEN_VARIABLE))?;
        if token.is_empty() {
            return Err(missing(TOKEN_VARIABLE));
        }
        let rest = url
            .strip_prefix("http://")
            .ok_or_else(|| format!("{URL_VARIABLE} must be an http:// address on this machine"))?;
        let (authority, path) = rest
            .split_once('/')
            .map_or((rest, "/".to_owned()), |(authority, path)| {
                (authority, format!("/{path}"))
            });
        let (host, port) = authority
            .rsplit_once(':')
            .ok_or_else(|| format!("{URL_VARIABLE} names no port"))?;
        let port: u16 = port
            .parse()
            .map_err(|_| format!("{URL_VARIABLE} names no valid port"))?;
        if !matches!(host, "127.0.0.1" | "localhost" | "[::1]") {
            return Err(format!(
                "{URL_VARIABLE} must be on this machine (127.0.0.1 or localhost), not {host}: \
                 the credential is never sent anywhere else"
            ));
        }
        Ok(Self {
            host: host.to_owned(),
            port,
            path,
            token,
        })
    }

    /// One tool call: its structured result, or why it failed.
    pub(crate) fn call(&self, tool: &str, arguments: Value) -> Result<Value, Failure> {
        let result = self.request(
            "tools/call",
            json!({ "name": tool, "arguments": arguments }),
        )?;
        let structured = result["structuredContent"].clone();
        if result["isError"] == true {
            return Err(Failure::Refused(structured["error"].clone()));
        }
        Ok(structured)
    }

    /// One JSON-RPC request: its `result`, or why there is none.
    pub(crate) fn request(&self, method: &str, params: Value) -> Result<Value, Failure> {
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut reply = self.post(&request.to_string())?;
        if let Some(error) = reply.get("error") {
            return Err(Failure::Refused(json!({
                "kind": "protocol_error",
                "code": "mcp.rpc_error",
                "message": error["message"].as_str().unwrap_or("Cortex answered with an error"),
            })));
        }
        Ok(reply["result"].take())
    }

    fn post(&self, body: &str) -> Result<Value, Failure> {
        let unreachable = |what: String| Failure::Unreachable(what);
        let address = (self.host.trim_matches(['[', ']']), self.port)
            .to_socket_addrs()
            .map_err(|error| unreachable(format!("cannot find Cortex at {}: {error}", self.host)))?
            .next()
            .ok_or_else(|| unreachable(format!("cannot find Cortex at {}", self.host)))?;
        let mut stream =
            TcpStream::connect_timeout(&address, CONNECT_TIMEOUT).map_err(|error| {
                unreachable(format!(
                    "cannot reach Cortex at {}:{}: {error}. Cortex is not available to you in this \
                 session; tell the person once and carry on without it.",
                    self.host, self.port
                ))
            })?;
        let _ = stream.set_read_timeout(Some(REPLY_TIMEOUT));
        let _ = stream.set_write_timeout(Some(REPLY_TIMEOUT));
        let head = format!(
            "POST {} HTTP/1.1\r\nHost: {}:{}\r\nAuthorization: Bearer {}\r\n\
             Content-Type: application/json\r\nAccept: application/json\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            self.path,
            self.host,
            self.port,
            self.token,
            body.len()
        );
        stream
            .write_all(head.as_bytes())
            .and_then(|()| stream.write_all(body.as_bytes()))
            .map_err(|error| unreachable(format!("cannot talk to Cortex: {error}")))?;
        let mut reply = Vec::new();
        stream
            .take(MAX_REPLY_BYTES as u64)
            .read_to_end(&mut reply)
            .map_err(|error| unreachable(format!("Cortex stopped answering: {error}")))?;
        let text = String::from_utf8_lossy(&reply);
        let (head, payload) = text
            .split_once("\r\n\r\n")
            .ok_or_else(|| unreachable("Cortex sent an answer that is not HTTP".to_owned()))?;
        let status = head
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok())
            .unwrap_or(0);
        let parsed: Value = serde_json::from_str(payload).unwrap_or(Value::Null);
        if status == 401 {
            return Err(unreachable(
                "Cortex refused the credential of this session: it ended or was replaced. \
                 Cortex is not available to you in this session."
                    .to_owned(),
            ));
        }
        if status != 200 {
            return Err(unreachable(format!(
                "Cortex answered HTTP {status}: {}",
                parsed["error"]["message"]
                    .as_str()
                    .unwrap_or("no reason given")
            )));
        }
        Ok(parsed)
    }
}
