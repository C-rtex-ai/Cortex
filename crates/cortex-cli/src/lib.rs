//! The `cortex` command (WIT-22, ADR 0035, ADR 0036): the Cortex MCP endpoint
//! from a terminal, for the agents Cortex runs and for the person who owns it.
//! Cortex puts it first on the `PATH` of a collaborating session and gives
//! every session an endpoint and a credential of its own
//! (`CORTEX_MCP_URL`, `CORTEX_MCP_TOKEN`); nothing is configured.
//!
//! Each command is one call of a tool of that endpoint (the table is
//! [`commands::SPECS`]; [`tools`] lists what it covers), sent with the
//! session's credential, so the Core resolves who calls and decides what it
//! may do, exactly as for an MCP client: this command checks nothing but its
//! own words. The endpoint must be on this machine: the credential is never
//! sent anywhere else.
//!
//! Output: text for people by default; with `--json`, exactly one JSON
//! document on stdout, the tool's own result (as `docs/reference.md`
//! documents it) or `{"error": {...}}`. Exit codes: 0 done, 1 Cortex refused,
//! 2 the arguments were wrong, 3 Cortex could not be reached.

mod commands;
mod endpoint;
mod render;

use serde_json::{Value, json};

pub use commands::tools;
use commands::{Action, Parsed, Render, SPECS, Spec};
use endpoint::Endpoint;
use render::{Context, Target};

/// What a run printed and how it ended.
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub code: u8,
    pub stdout: String,
    pub stderr: String,
}

/// Why a command did not give a result.
#[derive(Debug)]
pub(crate) enum Failure {
    /// The words were wrong; nothing was sent.
    Usage(String),
    /// Cortex could not be reached, or refused the session itself.
    Unreachable(String),
    /// Cortex refused the call: its error object (`kind`, `code`, `message`,
    /// `remediation`, `correlation_id`).
    Refused(Value),
}

/// Runs the command `arguments` (without the program name) with the
/// environment `environment` reads, and returns what it printed.
pub fn run(arguments: &[String], environment: &dyn Fn(&str) -> Option<String>) -> Outcome {
    // A usage error is answered in JSON when `--json` is anywhere.
    let wants_json = arguments.iter().any(|word| word == "--json");
    let (spec, arguments, json) = match commands::parse(arguments) {
        Ok(Parsed::Help(text)) if wants_json => return done(line(&json!({ "usage": text }))),
        Ok(Parsed::Help(text)) => return done(text),
        Ok(Parsed::Run {
            spec,
            arguments,
            json,
        }) => (&SPECS[spec], arguments, json),
        Err(problem) => return failed(wants_json, Failure::Usage(problem)),
    };
    let endpoint = match Endpoint::from_environment(environment) {
        Ok(endpoint) => endpoint,
        Err(problem) => return failed(json, Failure::Unreachable(problem)),
    };
    match execute(&endpoint, spec, arguments, json) {
        Ok(text) => done(text),
        Err(failure) => failed(json, failure),
    }
}

fn line(value: &Value) -> String {
    format!("{value}\n")
}

fn done(stdout: String) -> Outcome {
    Outcome {
        code: 0,
        stdout,
        stderr: String::new(),
    }
}

fn failed(json: bool, failure: Failure) -> Outcome {
    let (code, error) = match failure {
        Failure::Usage(message) => (
            2,
            json!({ "kind": "usage_error", "code": "cli.usage", "message": message }),
        ),
        Failure::Unreachable(message) => (
            3,
            json!({ "kind": "unavailable", "code": "cli.unreachable", "message": message }),
        ),
        Failure::Refused(error) => (1, error),
    };
    if json {
        return Outcome {
            code,
            stdout: line(&json!({ "error": error })),
            stderr: String::new(),
        };
    }
    let message = error["message"].as_str().unwrap_or("it failed");
    let stderr = match code {
        2 => format!("cortex: {message}\nRun `cortex help` for the commands.\n"),
        3 => format!("cortex: {message}\n"),
        _ => {
            let mut text = format!(
                "cortex: {}: {message}\n",
                error["code"].as_str().unwrap_or("error")
            );
            if let Some(remediation) = error["remediation"].as_str() {
                text.push_str(&format!("  what to do: {remediation}\n"));
            }
            text
        }
    };
    Outcome {
        code,
        stdout: String::new(),
        stderr,
    }
}

fn execute(
    endpoint: &Endpoint,
    spec: &Spec,
    mut arguments: Value,
    json: bool,
) -> Result<String, Failure> {
    let mut context = Context::default();
    let result = match spec.action {
        Action::Tool => endpoint.call(spec.tool, arguments)?,
        Action::ToolsList => endpoint.request("tools/list", json!({}))?,
        Action::ToolsCall => {
            let tool = arguments["tool"].as_str().unwrap_or_default().to_owned();
            let given = arguments["arguments"].take();
            endpoint.call(&tool, if given.is_null() { json!({}) } else { given })?
        }
        Action::ToAgent => {
            let wanted = arguments["to_agent_id"].as_str().unwrap_or_default();
            let target = resolve(endpoint, wanted)?;
            arguments["to_agent_id"] = json!(target.agent_id);
            // The bus needs the channel; an agent's is its project, and the
            // user's is the reader's. The Core checks the caller belongs.
            if spec.tool == "post_message" && arguments.get("project_id").is_none() {
                arguments["project_id"] = json!(target.project_id);
            }
            let result = endpoint.call(spec.tool, arguments)?;
            context.target = Some(target);
            result
        }
        Action::Status => status(endpoint, arguments)?,
    };
    if json {
        return Ok(line(&result));
    }
    if spec.render == Render::Inbox {
        context.names = names(endpoint);
    }
    Ok(render::human(spec.render, &result, &context))
}

/// Who calls: an agent (from `list_peers`, which knows the session), or the
/// user, who has no project of its own.
fn status(endpoint: &Endpoint, arguments: Value) -> Result<Value, Failure> {
    let named = arguments.get("project_id").is_some();
    match endpoint.call("list_peers", arguments) {
        Ok(peers) => Ok(json!({
            "caller": if peers["me"].is_null() { "user" } else { "agent" },
            "me": peers["me"],
            "project_id": peers["project_id"],
            "collaboration": peers["collaboration"],
            "peers": peers["peers"],
        })),
        Err(Failure::Refused(error))
            if !named && error["code"] == "validation.invalid_arguments" =>
        {
            let projects = endpoint.call("list_projects", json!({}))?;
            Ok(json!({ "caller": "user", "me": null, "projects": projects["projects"] }))
        }
        Err(failure) => Err(failure),
    }
}

fn agents(endpoint: &Endpoint) -> Result<Vec<Value>, Failure> {
    Ok(endpoint.call("list_agents", json!({}))?["agents"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// The agent `wanted` names: an id, or a name that exactly one agent the
/// caller can see has (ignoring case).
fn resolve(endpoint: &Endpoint, wanted: &str) -> Result<Target, Failure> {
    let agents = agents(endpoint)?;
    let target = |agent: &Value| Target {
        agent_id: agent["agent_id"].as_str().unwrap_or_default().to_owned(),
        name: agent["display_name"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        project_id: agent["project_id"].as_str().unwrap_or_default().to_owned(),
        state: agent["state"].as_str().unwrap_or_default().to_owned(),
    };
    if let Some(agent) = agents.iter().find(|agent| agent["agent_id"] == wanted) {
        return Ok(target(agent));
    }
    let named: Vec<&Value> = agents
        .iter()
        .filter(|agent| {
            agent["display_name"]
                .as_str()
                .is_some_and(|name| name.eq_ignore_ascii_case(wanted))
        })
        .collect();
    match named.as_slice() {
        [agent] => Ok(target(agent)),
        [] => Err(Failure::Usage(format!(
            "no agent you can see is named or has the id `{wanted}`; `cortex agents list` \
             lists them"
        ))),
        several => Err(Failure::Usage(format!(
            "several agents are named `{wanted}`; use an id: {}",
            several
                .iter()
                .map(|agent| agent["agent_id"].as_str().unwrap_or("?"))
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// Agent ids to names, as far as the caller can see; empty when it cannot.
fn names(endpoint: &Endpoint) -> Vec<(String, String)> {
    agents(endpoint)
        .unwrap_or_default()
        .iter()
        .filter_map(|agent| {
            Some((
                agent["agent_id"].as_str()?.to_owned(),
                agent["display_name"].as_str()?.to_owned(),
            ))
        })
        .collect()
}

#[cfg(test)]
mod tests;
