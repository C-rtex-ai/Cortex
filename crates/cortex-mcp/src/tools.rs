//! The tools of the first version (ADR 0008): their catalog, the validation
//! of their arguments and, for each, one call to a `*_as` use case of the
//! Cortex API with the result mapped to a DTO. No rule lives here: who may
//! call a tool and whether the call is valid are decided by the Core.

use std::collections::BTreeMap;

use cortex_application::{
    Agent, AgentChange, AgentEvent, AgentEventSlice, AgentId, CallContext, CortexApi, CortexError,
    CreateAgentRequest, InteractionMode, Project, ProjectId, RuntimeView,
};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::errors;

/// Longest id a client may send. No id Cortex hands out comes close, and a
/// longer one could name nothing: it would only be echoed back in errors and
/// logs.
const MAX_ID_CHARS: usize = 128;

// ---------------------------------------------------------------- catalog --

/// The `tools` of `tools/list`, in a fixed order.
pub(crate) fn catalog() -> Value {
    let agent_id = || id_schema("Id of the agent.");
    Value::Array(vec![
        tool(
            "list_projects",
            "List the projects registered in Cortex. Use it to find the project_id that \
             create_agent needs.",
            schema(json!({}), &[]),
            Hints::Read,
        ),
        tool(
            "list_runtimes",
            "List the runtimes agents can run on: the runtime_id create_agent needs, what each \
             one declares it supports (capabilities, process strategy, model) and whether it \
             can start now (health, with a remediation when it cannot).",
            schema(json!({}), &[]),
            Hints::Read,
        ),
        tool(
            "list_agents",
            "List every agent with its state.",
            schema(json!({}), &[]),
            Hints::Read,
        ),
        tool(
            "get_agent_status",
            "Get one agent: its state, configuration and the reason of its last failure, if any.",
            schema(json!({ "agent_id": agent_id() }), &["agent_id"]),
            Hints::Read,
        ),
        tool(
            "create_agent",
            "Create an agent in the CREATED state; nothing runs until start_agent. Returns the \
             new agent_id.",
            schema(
                json!({
                    "display_name": { "type": "string", "description": "Name shown for the agent." },
                    "project_id": id_schema("Project the agent works in (see list_projects)."),
                    "runtime_id": { "type": "string", "description": "Id of a registered runtime (see list_runtimes)." },
                    "config": {
                        "type": "object",
                        "description": "Optional runtime settings, as text values.",
                        "additionalProperties": { "type": "string" },
                    },
                }),
                &["display_name", "project_id", "runtime_id"],
            ),
            Hints::Write,
        ),
        tool(
            "start_agent",
            "Start a created or stopped agent. The agent is READY when the call returns; if \
             the start fails, the call fails and the agent is FAILED, with the reason in \
             last_failure.",
            schema(json!({ "agent_id": agent_id() }), &["agent_id"]),
            Hints::Control,
        ),
        tool(
            "send_message",
            "Send a message to a READY agent; it starts a turn. The reply is not returned \
             here: when the turn ends, poll_agent_events reports session.turn_completed with \
             the result (or session.turn_failed), and the full output appears in the Cortex \
             window.",
            schema(
                json!({
                    "agent_id": agent_id(),
                    "message": { "type": "string", "description": "Text to send." },
                }),
                &["agent_id", "message"],
            ),
            Hints::Write,
        ),
        tool(
            "interrupt_agent",
            "Interrupt the current turn of a READY agent without ending its session; the turn \
             then ends as session.turn_failed with cause interrupted. Does nothing when no turn \
             runs. Fails with an unsupported error when the agent's runtime cannot interrupt \
             (see the capabilities in list_runtimes).",
            schema(json!({ "agent_id": agent_id() }), &["agent_id"]),
            Hints::Control,
        ),
        tool(
            "stop_agent",
            "Stop an agent and end its session. Stopping a stopped agent is not an error.",
            schema(json!({ "agent_id": agent_id() }), &["agent_id"]),
            Hints::Control,
        ),
        tool(
            "poll_agent_events",
            "Read the agent events (created, state changed, removed, and the end of each turn \
             with its result) after a cursor. Pass the next_after of the previous call as \
             after; omit it to read from the oldest event kept. dropped counts the events that \
             were lost because the cursor was too old.",
            schema(
                json!({
                    "after": {
                        "type": "integer",
                        "minimum": 0,
                        "description": "seq of the last event already seen.",
                    },
                }),
                &[],
            ),
            Hints::Read,
        ),
    ])
}

/// `annotations` by the class of the tool.
#[derive(Clone, Copy)]
enum Hints {
    Read,
    Write,
    Control,
}

fn tool(name: &str, description: &str, input_schema: Value, hints: Hints) -> Value {
    let mut annotations = json!({ "readOnlyHint": false, "destructiveHint": false });
    match hints {
        Hints::Read => annotations["readOnlyHint"] = json!(true),
        Hints::Write => {}
        Hints::Control => annotations["idempotentHint"] = json!(true),
    }
    json!({
        "name": name,
        "description": description,
        "inputSchema": input_schema,
        "annotations": annotations,
    })
}

fn id_schema(description: &str) -> Value {
    json!({
        "type": "string",
        "minLength": 1,
        "maxLength": MAX_ID_CHARS,
        "description": description,
    })
}

/// A closed object schema: unknown properties are refused.
fn schema(properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false,
    });
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    schema
}

// -------------------------------------------------------------- arguments --

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

/// An id as the schema bounds it: 1 to `MAX_ID_CHARS` characters.
#[derive(Deserialize)]
#[serde(try_from = "String")]
struct Id(String);

impl TryFrom<String> for Id {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        if (1..=MAX_ID_CHARS).contains(&value.chars().count()) {
            Ok(Self(value))
        } else {
            Err(format!("an id has 1 to {MAX_ID_CHARS} characters"))
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentArguments {
    agent_id: Id,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    display_name: String,
    project_id: Id,
    runtime_id: String,
    #[serde(default)]
    config: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendArguments {
    agent_id: Id,
    message: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PollArguments {
    after: Option<u64>,
}

/// Why a tool call did not produce its result.
enum Failure {
    /// The arguments do not fit the schema; no use case ran.
    Arguments(String),
    /// The use case failed, on `agent_id` when the tool names one.
    Core {
        // Boxed to keep the `Err` of every handler small.
        error: Box<CortexError>,
        agent_id: Option<String>,
    },
}

impl Failure {
    fn core(error: CortexError) -> Self {
        Self::Core {
            error: Box::new(error),
            agent_id: None,
        }
    }

    fn on_agent(agent_id: &str) -> impl FnOnce(CortexError) -> Self + '_ {
        move |error| Self::Core {
            error: Box::new(error),
            agent_id: Some(agent_id.to_owned()),
        }
    }
}

/// Reads the arguments of `tool` as `A`. Absent (or null) arguments are `{}`.
fn parse<A: DeserializeOwned>(tool: &str, arguments: Value) -> Result<A, Failure> {
    let arguments = match arguments {
        Value::Null => Value::Object(Map::new()),
        arguments @ Value::Object(_) => arguments,
        _ => {
            return Err(Failure::Arguments(format!(
                "Invalid arguments for `{tool}`: the arguments must be an object"
            )));
        }
    };
    serde_path_to_error::deserialize(arguments).map_err(|error| {
        let path = error.path().to_string();
        let reason = if path == "." {
            error.inner().to_string()
        } else {
            format!("`{path}`: {}", error.inner())
        };
        Failure::Arguments(format!("Invalid arguments for `{tool}`: {reason}"))
    })
}

// ------------------------------------------------------------------- call --

/// Runs the tool `name` for `context`; `None` when there is no such tool. The
/// result is always a `CallToolResult`: a failure is `isError: true`.
pub(crate) fn call(
    api: &CortexApi,
    context: &CallContext,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let outcome = match name {
        "list_projects" => parse::<NoArguments>(name, arguments).and_then(|_| {
            let projects = api.list_projects_as(context).map_err(Failure::core)?;
            Ok(json!({ "projects": projects.iter().map(project).collect::<Vec<_>>() }))
        }),
        "list_runtimes" => parse::<NoArguments>(name, arguments).and_then(|_| {
            let runtimes = api.list_runtimes_as(context).map_err(Failure::core)?;
            Ok(json!({ "runtimes": runtimes.iter().map(runtime).collect::<Vec<_>>() }))
        }),
        "list_agents" => parse::<NoArguments>(name, arguments).and_then(|_| {
            let agents = api.list_agents_as(context).map_err(Failure::core)?;
            Ok(json!({ "agents": agents.iter().map(agent).collect::<Vec<_>>() }))
        }),
        "get_agent_status" => parse::<AgentArguments>(name, arguments).and_then(|input| {
            let agent_id = AgentId::from_string(input.agent_id.0.as_str());
            let found = api
                .get_agent_as(context, &agent_id)
                .map_err(Failure::on_agent(&input.agent_id.0))?;
            Ok(json!({ "agent": agent(&found) }))
        }),
        "create_agent" => parse::<CreateArguments>(name, arguments).and_then(|input| {
            let created = api
                .create_agent_as(
                    context,
                    CreateAgentRequest {
                        display_name: input.display_name,
                        project_id: ProjectId::from_string(input.project_id.0),
                        runtime_id: input.runtime_id,
                        config: input.config,
                        interaction: InteractionMode::Structured,
                    },
                )
                .map_err(Failure::core)?;
            Ok(json!({ "agent": agent(&created) }))
        }),
        "start_agent" => parse::<AgentArguments>(name, arguments).and_then(|input| {
            let agent_id = AgentId::from_string(input.agent_id.0.as_str());
            let started = api
                .start_agent_as(context, &agent_id)
                .map_err(Failure::on_agent(&input.agent_id.0))?;
            Ok(json!({ "agent": agent(&started) }))
        }),
        "send_message" => parse::<SendArguments>(name, arguments).and_then(|input| {
            let agent_id = AgentId::from_string(input.agent_id.0.as_str());
            api.send_to_agent_as(context, &agent_id, &input.message)
                .map_err(Failure::on_agent(&input.agent_id.0))?;
            Ok(json!({ "agent_id": input.agent_id.0, "delivered": true }))
        }),
        "interrupt_agent" => parse::<AgentArguments>(name, arguments).and_then(|input| {
            let agent_id = AgentId::from_string(input.agent_id.0.as_str());
            let interrupted = api
                .interrupt_agent_as(context, &agent_id)
                .map_err(Failure::on_agent(&input.agent_id.0))?;
            Ok(json!({ "agent": agent(&interrupted), "interrupted": true }))
        }),
        "stop_agent" => parse::<AgentArguments>(name, arguments).and_then(|input| {
            let agent_id = AgentId::from_string(input.agent_id.0.as_str());
            let stopped = api
                .stop_agent_as(context, &agent_id)
                .map_err(Failure::on_agent(&input.agent_id.0))?;
            Ok(json!({ "agent": agent(&stopped) }))
        }),
        "poll_agent_events" => parse::<PollArguments>(name, arguments).and_then(|input| {
            let slice = api
                .agent_events_as(context, input.after)
                .map_err(Failure::core)?;
            Ok(events(&slice))
        }),
        _ => return None,
    };
    Some(match outcome {
        Ok(structured) => result(structured, false),
        Err(failure) => result(json!({ "error": error(api, context, failure, name) }), true),
    })
}

/// A `CallToolResult`: the structured object, and the same as text for
/// clients that predate `structuredContent`.
fn result(structured: Value, is_error: bool) -> Value {
    let text = structured.to_string();
    json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "isError": is_error,
    })
}

/// The `error` object of a failed call. Arguments that do not fit the schema
/// are refused by the Core too, so the error has a correlation id and a log
/// record like any other.
fn error(api: &CortexApi, context: &CallContext, failure: Failure, tool: &str) -> Value {
    match failure {
        Failure::Core { error, agent_id } => errors::error_object(&error, agent_id.as_deref()),
        Failure::Arguments(message) => {
            let remediation =
                format!("Send arguments that match the inputSchema of `{tool}` in tools/list.");
            errors::error_object(
                &api.reject_arguments(context, tool, message, remediation),
                None,
            )
        }
    }
}

// ------------------------------------------------------------------- DTOs --

fn project(project: &Project) -> Value {
    json!({
        "project_id": project.project_id().as_str(),
        "name": project.name().as_str(),
        "root_path": project.root_path().display().to_string(),
        "created_at": project.created_at().to_rfc3339(),
    })
}

/// The Agent as clients see it, built from its accessors: never the shape it
/// is persisted in.
fn agent(agent: &Agent) -> Value {
    let config: Map<String, Value> = agent
        .config()
        .iter()
        .map(|(key, value)| (key.to_owned(), Value::from(value)))
        .collect();
    let mut dto = json!({
        "agent_id": agent.agent_id().as_str(),
        "display_name": agent.display_name().as_str(),
        "project_id": agent.project_id().as_str(),
        "runtime_id": agent.runtime_id().as_str(),
        "interaction": match agent.interaction() {
            InteractionMode::Structured => "structured",
            InteractionMode::Terminal => "terminal",
        },
        "state": agent.state().as_str(),
        "config": config,
        "created_at": agent.created_at().to_rfc3339(),
        "updated_at": agent.updated_at().to_rfc3339(),
    });
    if let Some(failure) = agent.last_failure() {
        dto["last_failure"] = json!({ "code": failure.code(), "message": failure.message() });
    }
    dto
}

/// A runtime as clients see it; capabilities are in state `declared`.
fn runtime(view: &RuntimeView) -> Value {
    let health = &view.health;
    let mut health_dto = json!({ "state": health.state.as_str() });
    if let Some(at) = health.checked_at {
        health_dto["checked_at"] = json!(at.to_rfc3339());
    }
    for (field, value) in [
        ("detail", &health.detail),
        ("code", &health.code),
        ("message", &health.message),
        ("remediation", &health.remediation),
    ] {
        if let Some(value) = value {
            health_dto[field] = json!(value);
        }
    }
    let mut dto = json!({
        "runtime_id": view.runtime_id,
        "display_name": view.display_name,
        "adapter_version": view.adapter_version,
        "process_strategy": view.process_strategy,
        "capabilities": view.capabilities,
        "capability_state": "declared",
        "model": { "selectable": view.model_selectable },
        "health": health_dto,
    });
    if let Some(version) = &view.cli_version {
        dto["cli_version"] = json!(version);
    }
    if let Some(hint) = &view.model_hint {
        dto["model"]["hint"] = json!(hint);
    }
    dto
}

fn events(slice: &AgentEventSlice) -> Value {
    json!({
        "events": slice.events.iter().map(event).collect::<Vec<_>>(),
        "dropped": slice.dropped,
        "next_after": slice.next_after,
    })
}

fn event(event: &AgentEvent) -> Value {
    let kind = match &event.change {
        AgentChange::Created => "agent.created",
        AgentChange::StateChanged { .. } => "agent.state_changed",
        AgentChange::Removed => "agent.removed",
        AgentChange::TurnCompleted { .. } => "session.turn_completed",
        AgentChange::TurnFailed { .. } => "session.turn_failed",
    };
    let mut dto = json!({
        "seq": event.seq,
        "type": kind,
        "agent_id": event.agent_id.as_str(),
        "at": event.timestamp.to_rfc3339(),
    });
    match &event.change {
        AgentChange::StateChanged {
            from,
            to,
            reason,
            failure_code,
        } => {
            dto["from"] = from.as_str().into();
            dto["to"] = to.as_str().into();
            dto["reason"] = reason.as_str().into();
            if let Some(code) = failure_code {
                dto["failure_code"] = code.as_str().into();
            }
        }
        AgentChange::TurnCompleted {
            result,
            result_truncated,
        } => {
            if let Some(result) = result {
                dto["result"] = result.as_str().into();
                dto["result_truncated"] = (*result_truncated).into();
            }
        }
        AgentChange::TurnFailed { cause, message } => {
            dto["cause"] = cause.as_str().into();
            dto["message"] = message.as_str().into();
        }
        AgentChange::Created | AgentChange::Removed => {}
    }
    dto
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools() -> Vec<Value> {
        catalog().as_array().unwrap().clone()
    }

    fn named(name: &str) -> Value {
        tools()
            .into_iter()
            .find(|tool| tool["name"] == name)
            .unwrap_or_else(|| panic!("no tool {name}"))
    }

    fn failure_message<T>(result: Result<T, Failure>) -> String {
        match result {
            Err(Failure::Arguments(message)) => message,
            _ => panic!("expected an argument failure"),
        }
    }

    #[test]
    fn the_catalog_has_the_ten_tools_in_order() {
        let names: Vec<String> = tools()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names,
            [
                "list_projects",
                "list_runtimes",
                "list_agents",
                "get_agent_status",
                "create_agent",
                "start_agent",
                "send_message",
                "interrupt_agent",
                "stop_agent",
                "poll_agent_events",
            ]
        );
    }

    #[test]
    fn every_schema_is_a_closed_object() {
        for tool in tools() {
            let schema = &tool["inputSchema"];
            assert_eq!(schema["type"], "object", "{tool}");
            assert_eq!(schema["additionalProperties"], false, "{tool}");
            assert!(tool["description"].as_str().is_some_and(|d| !d.is_empty()));
            for required in schema["required"].as_array().into_iter().flatten() {
                assert!(
                    schema["properties"]
                        .get(required.as_str().unwrap())
                        .is_some()
                );
            }
        }
        assert_eq!(
            named("create_agent")["inputSchema"]["required"],
            json!(["display_name", "project_id", "runtime_id"])
        );
        assert_eq!(
            named("create_agent")["inputSchema"]["properties"]["config"],
            json!({
                "type": "object",
                "description": "Optional runtime settings, as text values.",
                "additionalProperties": { "type": "string" },
            })
        );
        assert_eq!(
            named("poll_agent_events")["inputSchema"]["properties"]["after"]["minimum"],
            0
        );
        assert_eq!(named("list_agents")["inputSchema"].get("required"), None);
    }

    #[test]
    fn the_annotations_follow_the_class_of_the_tool() {
        let hints = |name: &str| named(name)["annotations"].clone();
        for read in [
            "list_projects",
            "list_runtimes",
            "list_agents",
            "get_agent_status",
            "poll_agent_events",
        ] {
            assert_eq!(
                hints(read),
                json!({"readOnlyHint": true, "destructiveHint": false}),
                "{read}"
            );
        }
        for write in ["create_agent", "send_message"] {
            assert_eq!(
                hints(write),
                json!({"readOnlyHint": false, "destructiveHint": false}),
                "{write}"
            );
        }
        for control in ["start_agent", "interrupt_agent", "stop_agent"] {
            assert_eq!(
                hints(control),
                json!({"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true}),
                "{control}"
            );
        }
    }

    #[test]
    fn no_arguments_means_an_empty_object() {
        assert!(parse::<NoArguments>("list_agents", Value::Null).is_ok());
        assert!(parse::<NoArguments>("list_agents", json!({})).is_ok());
        assert!(parse::<PollArguments>("poll_agent_events", Value::Null).is_ok());
        let poll: PollArguments = parse("poll_agent_events", json!({"after": 4}))
            .ok()
            .unwrap();
        assert_eq!(poll.after, Some(4));
    }

    #[test]
    fn a_missing_field_is_named() {
        let message = failure_message(parse::<AgentArguments>("start_agent", json!({})));
        assert_eq!(
            message,
            "Invalid arguments for `start_agent`: missing field `agent_id`"
        );
    }

    #[test]
    fn a_wrong_type_names_the_field_and_the_path_inside_a_value() {
        let message = failure_message(parse::<AgentArguments>(
            "start_agent",
            json!({"agent_id": 5}),
        ));
        assert!(message.contains("`agent_id`") && message.contains("expected a string"));

        let message = failure_message(parse::<CreateArguments>(
            "create_agent",
            json!({"display_name": "a", "project_id": "p", "runtime_id": "r", "config": {"model": 1}}),
        ));
        assert!(message.contains("`config.model`"), "{message}");

        let message = failure_message(parse::<PollArguments>(
            "poll_agent_events",
            json!({"after": -1}),
        ));
        assert!(message.contains("`after`"), "{message}");
        let message = failure_message(parse::<PollArguments>(
            "poll_agent_events",
            json!({"after": 1.5}),
        ));
        assert!(message.contains("`after`"), "{message}");
    }

    #[test]
    fn an_unknown_field_is_refused_by_name() {
        let message = failure_message(parse::<AgentArguments>(
            "stop_agent",
            json!({"agent_id": "a", "force": true}),
        ));
        assert!(message.contains("unknown field `force`"), "{message}");
        let message = failure_message(parse::<NoArguments>("list_agents", json!({"x": 1})));
        assert!(message.contains("unknown field `x`"), "{message}");
    }

    #[test]
    fn arguments_that_are_not_an_object_are_refused_without_naming_internals() {
        for arguments in [json!("text"), json!(1), json!([]), json!(true)] {
            let message = failure_message(parse::<AgentArguments>("stop_agent", arguments));
            assert_eq!(
                message,
                "Invalid arguments for `stop_agent`: the arguments must be an object"
            );
        }
    }

    #[test]
    fn an_id_has_1_to_128_characters() {
        let longest = "a".repeat(MAX_ID_CHARS);
        assert!(parse::<AgentArguments>("stop_agent", json!({ "agent_id": longest })).is_ok());

        for id in [String::new(), "a".repeat(MAX_ID_CHARS + 1)] {
            let message = failure_message(parse::<AgentArguments>(
                "stop_agent",
                json!({ "agent_id": id }),
            ));
            assert!(message.contains("`agent_id`"), "{message}");
            assert!(message.contains("1 to 128 characters"), "{message}");
            assert!(!message.contains(&"a".repeat(MAX_ID_CHARS)), "never echoed");
        }
        let message = failure_message(parse::<CreateArguments>(
            "create_agent",
            json!({"display_name": "a", "project_id": "p".repeat(500), "runtime_id": "r"}),
        ));
        assert!(message.contains("`project_id`"), "{message}");
    }

    #[test]
    fn a_result_carries_the_same_object_as_text() {
        let structured = json!({"agent_id": "a", "delivered": true});

        let ok = result(structured.clone(), false);

        assert_eq!(ok["isError"], false);
        assert_eq!(ok["structuredContent"], structured);
        assert_eq!(ok["content"][0]["type"], "text");
        assert_eq!(
            ok["content"][0]["text"],
            r#"{"agent_id":"a","delivered":true}"#
        );
        assert_eq!(result(structured, true)["isError"], true);
    }
}
