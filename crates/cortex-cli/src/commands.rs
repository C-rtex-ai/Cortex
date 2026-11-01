//! Every command of `cortex` and the Cortex MCP tool it calls (one table,
//! [`SPECS`]). A command checks only the shape of its own words; the tool's
//! arguments, who may call it and what it does are the Core's, exactly as for
//! an MCP client.

use std::fs;
use std::path::{Component, Path};

use serde_json::{Map, Value};

/// Most bytes of a `--file` this command reads.
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// How a flag becomes an argument of the tool. Only `--file` reads a file,
/// always inside the current folder: the approval rule of a `cortex` call
/// (`cortex_domain::approval`, ADR 0035 §7) checks that word and no other, so
/// a new flag must never read one.
#[derive(Clone, Copy)]
pub(crate) enum Flag {
    /// `--name <text>` → `key` (a string).
    Text(&'static str, &'static str),
    /// `--name <whole number>` → `key` (an integer).
    Number(&'static str, &'static str),
    /// `--name <key>=<value>`, repeatable → `key` (an object of strings).
    Pairs(&'static str, &'static str),
    /// `--name <text>` or `--file <path>` → `key` (a string): the text or the
    /// file's content.
    Body(&'static str, &'static str),
    /// `--file <path>`: a JSON object whose fields are arguments.
    Json,
}

/// What a command does once its words are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// One call of `tool` with the arguments read.
    Tool,
    /// Who the caller is (`list_peers`, or the user when it has no project).
    Status,
    /// The tool's `to_agent_id` is found from an id or an exact name first
    /// (and, for a message, its `project_id`).
    ToAgent,
    /// The JSON-RPC `tools/list`.
    ToolsList,
    /// Any tool, by name, with arguments from `--args` or `--file`.
    ToolsCall,
}

/// How a result is shown without `--json`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Render {
    Outline,
    Agents,
    Peers,
    Status,
    Inbox,
    Sent,
    Acked,
    Delegated,
    Delegations,
    Tools,
}

pub(crate) struct Spec {
    pub(crate) group: &'static str,
    pub(crate) verb: &'static str,
    pub(crate) tool: &'static str,
    /// The one word after the verb: its placeholder and the argument it
    /// fills, and whether it must be given.
    pub(crate) positional: Option<(&'static str, &'static str, bool)>,
    pub(crate) flags: &'static [Flag],
    /// Arguments that must be given (by a flag or the positional).
    pub(crate) required: &'static [&'static str],
    pub(crate) action: Action,
    pub(crate) render: Render,
    pub(crate) summary: &'static str,
}

const fn spec(group: &'static str, verb: &'static str, tool: &'static str) -> Spec {
    Spec {
        group,
        verb,
        tool,
        positional: None,
        flags: &[],
        required: &[],
        action: Action::Tool,
        render: Render::Outline,
        summary: "",
    }
}

const NOTE: Flag = Flag::Text("note", "note");
const EXECUTION: Flag = Flag::Text("execution", "execution_id");

/// Every command. Each MCP tool is called by exactly one of them, apart from
/// `list_peers` (also behind `status`) and `list_agents` (also used to find
/// an agent by name).
pub(crate) const SPECS: &[Spec] = &[
    Spec {
        action: Action::Status,
        render: Render::Status,
        flags: &[Flag::Text("project", "project_id")],
        summary: "who you are, your project, and whether collaboration is on",
        ..spec("status", "", "list_peers")
    },
    // ------------------------------------------------------------ agents --
    Spec {
        render: Render::Agents,
        summary: "every agent you can see, with its state",
        ..spec("agents", "list", "list_agents")
    },
    Spec {
        render: Render::Peers,
        flags: &[Flag::Text("project", "project_id")],
        summary: "the agents you can message or delegate to, and how each stands",
        ..spec("agents", "peers", "list_peers")
    },
    Spec {
        positional: Some(("agent_id", "agent_id", true)),
        summary: "one agent: state, configuration, last failure, work in progress",
        ..spec("agents", "inspect", "get_agent_status")
    },
    Spec {
        flags: &[
            Flag::Text("name", "display_name"),
            Flag::Text("project", "project_id"),
            Flag::Text("runtime", "runtime_id"),
            Flag::Pairs("config", "config"),
        ],
        required: &["display_name", "project_id", "runtime_id"],
        summary: "create an agent (CREATED; nothing runs until start)",
        ..spec("agents", "create", "create_agent")
    },
    Spec {
        positional: Some(("agent_id", "agent_id", true)),
        summary: "start a created or stopped agent",
        ..spec("agents", "start", "start_agent")
    },
    Spec {
        positional: Some(("agent_id", "agent_id", true)),
        summary: "stop an agent and end its session",
        ..spec("agents", "stop", "stop_agent")
    },
    Spec {
        positional: Some(("agent_id", "agent_id", true)),
        summary: "interrupt the current turn of a READY agent",
        ..spec("agents", "interrupt", "interrupt_agent")
    },
    Spec {
        positional: Some(("agent_id", "agent_id", true)),
        flags: &[Flag::Body("text", "message")],
        required: &["message"],
        summary: "give a READY agent input as the user: it starts a turn",
        ..spec("agents", "prompt", "send_message")
    },
    Spec {
        positional: Some(("agent", "to_agent_id", true)),
        flags: &[
            Flag::Body("message", "body"),
            Flag::Text("kind", "kind"),
            Flag::Text("action", "action"),
            Flag::Text("reply-to", "reply_to"),
            Flag::Number("ttl", "ttl_seconds"),
            Flag::Text("dedupe", "dedupe_key"),
            Flag::Text("objective", "objective_id"),
        ],
        required: &["body"],
        action: Action::ToAgent,
        render: Render::Sent,
        summary: "post a message to another agent through the message bus",
        ..spec("agents", "message", "post_message")
    },
    Spec {
        flags: &[
            Flag::Number("after", "after"),
            Flag::Text("project", "project_id"),
            Flag::Text("objective", "objective_id"),
        ],
        render: Render::Inbox,
        summary: "the messages that wait for you, oldest first",
        ..spec("agents", "inbox", "read_messages")
    },
    Spec {
        positional: Some(("message_id", "message_id", true)),
        render: Render::Acked,
        summary: "acknowledge a message you read",
        ..spec("agents", "ack", "ack_message")
    },
    Spec {
        flags: &[Flag::Number("after", "after")],
        summary: "agent events (created, state changed, turn ended) after a cursor",
        ..spec("agents", "events", "poll_agent_events")
    },
    // ------------------------------------------------------------- tasks --
    Spec {
        summary: "every objective with its tasks",
        ..spec("tasks", "list", "list_tasks")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        summary: "one task: status, attempts, why it waits, result",
        ..spec("tasks", "inspect", "get_task_status")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        summary: "cancel a task and the tasks that depend on it",
        ..spec("tasks", "cancel", "cancel_task")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        flags: &[EXECUTION, NOTE],
        summary: "approve a BLOCKED task whose result has no evidence",
        ..spec("tasks", "approve", "approve_task")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        flags: &[EXECUTION, NOTE],
        summary: "ask for a new attempt of a BLOCKED task",
        ..spec("tasks", "retry", "retry_task")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        flags: &[Flag::Text("to", "to_agent_id"), EXECUTION, NOTE],
        summary: "move a waiting task to another agent (or to any, without --to)",
        ..spec("tasks", "reassign", "reassign_task")
    },
    Spec {
        positional: Some(("task_id", "task_id", true)),
        flags: &[NOTE],
        summary: "stage the result of a COMPLETED isolated task in its project",
        ..spec("tasks", "integrate", "integrate_task")
    },
    Spec {
        positional: Some(("agent", "to_agent_id", true)),
        flags: &[
            Flag::Text("title", "title"),
            Flag::Body("text", "instruction"),
            Flag::Number("timeout", "timeout_secs"),
        ],
        required: &["title", "instruction"],
        action: Action::ToAgent,
        render: Render::Delegated,
        summary: "ask a peer to do a task; its outcome reaches your inbox",
        ..spec("tasks", "delegate", "delegate_task")
    },
    Spec {
        positional: Some(("delegation_id", "delegation_id", false)),
        render: Render::Delegations,
        summary: "your delegations and where they stand, or one of them",
        ..spec("tasks", "delegations", "get_delegation")
    },
    // -------------------------------------------------------- objectives --
    Spec {
        flags: &[Flag::Json],
        required: &["project_id", "title", "tasks"],
        summary: "create an objective from a JSON file {project_id, title, tasks}",
        ..spec("objectives", "create", "create_objective")
    },
    Spec {
        flags: &[
            Flag::Text("project", "project_id"),
            Flag::Body("goal", "goal"),
        ],
        required: &["project_id", "goal"],
        summary: "ask the planner for a draft objective; nothing is created",
        ..spec("objectives", "plan", "plan_objective")
    },
    Spec {
        flags: &[
            Flag::Text("project", "project_id"),
            Flag::Body("goal", "goal"),
        ],
        required: &["project_id", "goal"],
        summary: "ask the planner for a plan kept as a pending proposal",
        ..spec("objectives", "propose", "propose_objective")
    },
    Spec {
        positional: Some(("objective_id", "objective_id", true)),
        summary: "cancel every task of an objective that has not ended",
        ..spec("objectives", "cancel", "cancel_objective")
    },
    Spec {
        positional: Some(("objective_id", "objective_id", true)),
        flags: &[Flag::Text("policy", "policy"), NOTE],
        summary: "pause an objective (--policy drain|interrupt)",
        ..spec("objectives", "pause", "pause_objective")
    },
    Spec {
        positional: Some(("objective_id", "objective_id", true)),
        flags: &[NOTE],
        summary: "resume a paused objective",
        ..spec("objectives", "resume", "resume_objective")
    },
    // --------------------------------------------------------- proposals --
    Spec {
        flags: &[
            Flag::Text("proposal", "proposal_id"),
            Flag::Text("project", "project_id"),
            Flag::Text("state", "state"),
        ],
        summary: "the plan proposals, oldest first",
        ..spec("proposals", "list", "list_proposals")
    },
    Spec {
        positional: Some(("proposal_id", "proposal_id", true)),
        flags: &[Flag::Json],
        required: &["title", "tasks"],
        summary: "replace a pending proposal with the plan of a JSON file {title, tasks}",
        ..spec("proposals", "edit", "edit_proposal")
    },
    Spec {
        positional: Some(("proposal_id", "proposal_id", true)),
        summary: "approve a pending proposal: it becomes an objective",
        ..spec("proposals", "approve", "approve_proposal")
    },
    Spec {
        positional: Some(("proposal_id", "proposal_id", true)),
        flags: &[Flag::Text("reason", "reason")],
        summary: "reject a pending proposal",
        ..spec("proposals", "reject", "reject_proposal")
    },
    // ------------------------------------------------------------ others --
    Spec {
        summary: "the projects registered in Cortex",
        ..spec("projects", "list", "list_projects")
    },
    Spec {
        summary: "the runtimes agents run on, their capabilities and health",
        ..spec("runtimes", "list", "list_runtimes")
    },
    Spec {
        flags: &[Flag::Text("agent", "agent_id")],
        summary: "the skills Cortex found (with --agent, that agent's effective set)",
        ..spec("skills", "list", "list_skills")
    },
    Spec {
        action: Action::ToolsList,
        render: Render::Tools,
        summary: "the tools of the Cortex MCP endpoint, with their input schemas",
        ..spec("tools", "list", "")
    },
    Spec {
        positional: Some(("tool", "tool", true)),
        flags: &[Flag::Text("args", "arguments"), Flag::Json],
        action: Action::ToolsCall,
        summary: "call any tool by name: --args '<json object>' or --file <args.json>",
        ..spec("tools", "call", "")
    },
];

/// The MCP tools the commands call, each once.
pub fn tools() -> Vec<&'static str> {
    let mut tools: Vec<&'static str> = SPECS
        .iter()
        .map(|spec| spec.tool)
        .filter(|tool| !tool.is_empty())
        .collect();
    tools.sort_unstable();
    tools.dedup();
    tools
}

/// The words of the WIT-22 command, which the shipped skill and the
/// approval rule know: the same commands under their old names.
fn legacy(words: &[String]) -> Option<Vec<String>> {
    let (first, rest) = words.split_first()?;
    let renamed = |group: &str, verb: &str| {
        let mut words = vec![group.to_owned(), verb.to_owned()];
        words.extend_from_slice(rest);
        words
    };
    // `send --to <agent> --text ...` and `delegate --to <agent> ...`: the
    // agent becomes the positional, and `--text` the message.
    let addressed = |group: &str, verb: &str, text_as: Option<&str>| {
        let mut moved: Vec<String> = Vec::new();
        let mut to = None;
        let mut words = rest.iter();
        while let Some(word) = words.next() {
            if word == "--to" && to.is_none() {
                to = words.next().cloned();
                if to.is_none() {
                    moved.push(word.clone());
                }
            } else if let Some(text_as) = text_as.filter(|_| word == "--text") {
                moved.push(format!("--{text_as}"));
                moved.extend(words.next().cloned());
            } else {
                moved.push(word.clone());
                // A value is never read as a flag: `--text --to` sends "--to".
                if word.starts_with("--") && word != "--json" {
                    moved.extend(words.next().cloned());
                }
            }
        }
        let mut result = vec![group.to_owned(), verb.to_owned()];
        result.extend(to);
        result.extend(moved);
        result
    };
    Some(match first.as_str() {
        "whoami" => {
            let mut words = vec!["status".to_owned()];
            words.extend_from_slice(rest);
            words
        }
        "peers" => renamed("agents", "peers"),
        "inbox" => renamed("agents", "inbox"),
        "ack" => renamed("agents", "ack"),
        "send" => addressed("agents", "message", Some("message")),
        "delegate" => addressed("tasks", "delegate", None),
        "delegations" | "delegation" => renamed("tasks", "delegations"),
        _ => return None,
    })
}

/// What the words ask for.
#[derive(Debug, PartialEq)]
pub(crate) enum Parsed {
    Help(String),
    Run {
        spec: usize,
        /// The tool's arguments, or, for `tools call`, the tool's name and
        /// its arguments in `"name"` and `"arguments"`.
        arguments: Value,
        json: bool,
    },
}

pub(crate) fn parse(words: &[String]) -> Result<Parsed, String> {
    let mut json = false;
    let mut words = words.to_vec();
    while words.first().is_some_and(|word| word == "--json") {
        words.remove(0);
        json = true;
    }
    if let Some(renamed) = legacy(&words) {
        words = renamed;
    }
    let Some(group) = words.first() else {
        return Ok(Parsed::Help(crate::render::usage(None)));
    };
    if matches!(group.as_str(), "help" | "--help" | "-h") {
        return Ok(Parsed::Help(crate::render::usage(
            words.get(1).map(String::as_str),
        )));
    }
    if !SPECS.iter().any(|spec| spec.group == group) {
        return Err(format!("unknown command `{group}`"));
    }
    let single = SPECS
        .iter()
        .position(|spec| spec.group == group && spec.verb.is_empty());
    let (index, rest) = match (single, words.get(1)) {
        (Some(index), _) => (index, &words[1..]),
        (None, None) => return Ok(Parsed::Help(crate::render::usage(Some(group)))),
        (None, Some(verb)) if matches!(verb.as_str(), "help" | "--help" | "-h") => {
            return Ok(Parsed::Help(crate::render::usage(Some(group))));
        }
        (None, Some(verb)) => {
            let index = SPECS
                .iter()
                .position(|spec| spec.group == group && spec.verb == verb)
                .ok_or_else(|| format!("unknown command `{group} {verb}`"))?;
            (index, &words[2..])
        }
    };
    let spec = &SPECS[index];
    if rest
        .first()
        .is_some_and(|word| matches!(word.as_str(), "--help" | "-h"))
    {
        return Ok(Parsed::Help(crate::render::usage(Some(group))));
    }
    let (arguments, flagged_json) = arguments(spec, rest)?;
    Ok(Parsed::Run {
        spec: index,
        arguments,
        json: json || flagged_json,
    })
}

fn name(spec: &Spec) -> String {
    if spec.verb.is_empty() {
        format!("`{}`", spec.group)
    } else {
        format!("`{} {}`", spec.group, spec.verb)
    }
}

/// The tool arguments `rest` gives, and whether it asked for `--json`.
fn arguments(spec: &Spec, rest: &[String]) -> Result<(Value, bool), String> {
    let mut arguments = Map::new();
    let mut words = rest;
    if let Some((placeholder, key, required)) = spec.positional {
        match words.first() {
            Some(word) if !word.starts_with("--") => {
                arguments.insert(key.to_owned(), Value::from(word.clone()));
                words = &words[1..];
            }
            _ if required => {
                return Err(format!("{} needs <{placeholder}> first", name(spec)));
            }
            _ => {}
        }
    }
    let mut json = false;
    let mut file = None;
    let mut seen: Vec<String> = Vec::new();
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let Some(flag_name) = word.strip_prefix("--") else {
            return Err(format!("unexpected word `{word}`"));
        };
        if flag_name == "json" {
            json = true;
            continue;
        }
        let flag = flag_for(spec, flag_name).ok_or_else(|| match flag_name {
            "priority" => "the message bus has no priority: use `--kind request` for something \
                           you need answered"
                .to_owned(),
            _ => format!("unknown flag `--{flag_name}` for {}", name(spec)),
        })?;
        let repeatable = matches!(flag, Flag::Pairs(..));
        if !repeatable && seen.iter().any(|done| done == flag_name) {
            return Err(format!("`--{flag_name}` is given twice"));
        }
        seen.push(flag_name.to_owned());
        let value = words
            .next()
            .ok_or_else(|| format!("`--{flag_name}` needs a value"))?;
        if flag_name == "file" {
            file = Some(value.clone());
            continue;
        }
        match flag {
            Flag::Text(_, key) => {
                arguments.insert(key.to_owned(), Value::from(value.clone()));
            }
            Flag::Number(_, key) => {
                let number: u64 = value
                    .parse()
                    .map_err(|_| format!("`--{flag_name}` needs a whole number, not `{value}`"))?;
                arguments.insert(key.to_owned(), Value::from(number));
            }
            Flag::Pairs(_, key) => {
                let (left, right) = value
                    .split_once('=')
                    .filter(|(left, _)| !left.is_empty())
                    .ok_or_else(|| format!("`--{flag_name}` takes <key>=<value>, not `{value}`"))?;
                let entry = arguments
                    .entry(key.to_owned())
                    .or_insert_with(|| Value::Object(Map::new()));
                entry[left] = Value::from(right);
            }
            Flag::Body(_, key) => {
                arguments.insert(key.to_owned(), Value::from(value.clone()));
            }
            Flag::Json => unreachable!("`--file` is read above"),
        }
    }
    // `--file` is the body of a `Body` flag, or the JSON of a `Json` one.
    if let Some(path) = file {
        let body = spec.flags.iter().find_map(|flag| match flag {
            Flag::Body(text, key) => Some((*text, *key)),
            _ => None,
        });
        match body {
            Some((text, _)) if seen.iter().any(|done| done == text) => {
                return Err(format!("give `--{text}` or `--file`, not both"));
            }
            Some((_, key)) => {
                arguments.insert(key.to_owned(), Value::from(read_file(&path)?));
            }
            None => {
                let content = read_file(&path)?;
                let object: Value = serde_json::from_str(&content)
                    .map_err(|error| format!("`{path}` is not valid JSON: {error}"))?;
                let Value::Object(fields) = object else {
                    return Err(format!("`{path}` must hold a JSON object"));
                };
                if spec.action == Action::ToolsCall {
                    if arguments.contains_key("arguments") {
                        return Err("give `--args` or `--file`, not both".to_owned());
                    }
                    arguments.insert("arguments".to_owned(), Value::Object(fields));
                } else {
                    for (key, value) in fields {
                        arguments.entry(key).or_insert(value);
                    }
                }
            }
        }
    }
    // `tools call`: `--args` is a JSON object too.
    if let Some(Value::String(text)) = arguments.get("arguments") {
        let object: Value = serde_json::from_str(text)
            .map_err(|error| format!("`--args` is not valid JSON: {error}"))?;
        if !object.is_object() {
            return Err("`--args` must be a JSON object".to_owned());
        }
        arguments.insert("arguments".to_owned(), object);
    }
    for key in spec.required {
        if !arguments.contains_key(*key) {
            return Err(missing(spec, key));
        }
    }
    if let Some(kind) = arguments.get("kind").and_then(Value::as_str)
        && !["status", "request", "response"].contains(&kind)
    {
        return Err(format!(
            "`--kind` is status, request or response, not `{kind}`"
        ));
    }
    Ok((Value::Object(arguments), json))
}

fn flag_for(spec: &Spec, wanted: &str) -> Option<Flag> {
    spec.flags.iter().copied().find(|flag| match flag {
        Flag::Text(name, _) | Flag::Number(name, _) | Flag::Pairs(name, _) => *name == wanted,
        Flag::Body(name, _) => *name == wanted || wanted == "file",
        Flag::Json => wanted == "file",
    })
}

/// Which flag gives `key`, to say what is missing.
fn missing(spec: &Spec, key: &str) -> String {
    let flag = spec.flags.iter().find_map(|flag| match flag {
        Flag::Text(name, of) | Flag::Number(name, of) | Flag::Pairs(name, of) if *of == key => {
            Some(format!("`--{name}`"))
        }
        Flag::Body(name, of) if *of == key => {
            Some(format!("`--{name} '<text>'` or `--file <path>`"))
        }
        _ => None,
    });
    match flag {
        Some(flag) => format!("{flag} is required"),
        None => format!("the JSON of `--file` has no `{key}`"),
    }
}

/// The text of the file `path` names: a path inside the current folder,
/// never a way out of it (the approval of a `cortex` call checks `--file`
/// against the project too).
pub(crate) fn read_file(path: &str) -> Result<String, String> {
    let allowed = Path::new(path)
        .components()
        .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
    if path.is_empty() || !allowed {
        return Err(format!(
            "`--file {path}` must be a path inside the current folder: relative, without .."
        ));
    }
    let size = fs::metadata(path)
        .map_err(|error| format!("cannot read `{path}`: {error}"))?
        .len();
    if size > MAX_FILE_BYTES {
        return Err(format!(
            "`{path}` has {size} bytes; the most is {MAX_FILE_BYTES}"
        ));
    }
    fs::read_to_string(path).map_err(|error| format!("cannot read `{path}`: {error}"))
}

/// A flag as the help shows it: in brackets when it may be left out.
pub(crate) fn describe(spec: &Spec, flag: &Flag) -> String {
    let (text, key) = match flag {
        Flag::Text(name, key) => (format!("--{name} <{name}>"), *key),
        Flag::Number(name, key) => (format!("--{name} <n>"), *key),
        Flag::Pairs(name, key) => (format!("--{name} <key>=<value>..."), *key),
        Flag::Body(name, key) => (format!("(--{name} '<text>' | --file <path>)"), *key),
        Flag::Json => {
            let text = "--file <file.json>".to_owned();
            return if spec.action == Action::ToolsCall {
                format!("[{text}]")
            } else {
                text
            };
        }
    };
    if spec.required.contains(&key) {
        text
    } else {
        format!("[{text}]")
    }
}
