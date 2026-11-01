---
name: cortex-mcp
description: The Cortex MCP server and the cortex command that shares it. Use when changing or using crates/cortex-mcp, crates/cortex-cli, the tools agents and clients call, their authentication, or when deciding whether a caller should use MCP or the cortex CLI.
---

# Cortex MCP and the `cortex` CLI

Cortex has one remote API surface: the MCP server (`crates/cortex-mcp`, ADR 0008, ADR 0010). The `cortex` command (`crates/cortex-cli`, ADR 0035, ADR 0036) is a client of that same server, not a second API. Agent-side usage lives in the `cortex-agent-runtime` skill (section "Cortex CLI & Agent Communication"); every tool's arguments and result are in `docs/reference.md`. Do not duplicate them here.

## One path for both interfaces

```text
Claude Code / Codex / OpenCode / scripts / a person
        |                         |
   cortex CLI               MCP clients (local, or remote through OAuth)
        |                         |
        +------ POST /mcp, JSON-RPC tools/call, Bearer credential ------+
                                  |
                   cortex-mcp: argument schema, DTOs (no rules)
                                  |
             CortexApi *_as use cases: caller, permission, audit log
                                  |
        Agent Runtime, Message Bus, Event Bus, Orchestrator, Process Manager
```

- **Transport**: `http://127.0.0.1:<mcp.port>/mcp` (default 47821), Streamable HTTP, one POST per request, no event stream. The CLI refuses any endpoint that is not loopback, so a credential never leaves the machine.
- **Credential → caller** (`CortexApi::authenticate`): the session credential the Core issues to each agent session (`CORTEX_MCP_TOKEN`, with `CORTEX_MCP_URL`), the user token (off until the person turns it on in the MCP screen), or an OAuth access token of a remote client. The caller is never an argument.
- **Rules**: who may do what is `PermissionCheck` in the Core (`BasicPermissions`); `cortex-mcp` and `cortex-cli` hold none. A refusal is the same error object on both: `kind`, `code`, `message`, `remediation`, `correlation_id`.

## Parity

Every MCP tool has exactly one `cortex` command (`SPECS` in `crates/cortex-cli/src/commands.rs`; the CLI prints the tool behind each command in `cortex help`). `cortex tools list` shows the live catalog, and `cortex tools call <tool> --args '<json>'` (or `--file args.json`) reaches any tool by name, so a tool added to the server is usable from the CLI at once. Tests keep the table complete: `every_mcp_tool_has_a_command` (unit) and `every_tool_of_the_endpoint_has_a_command` (real server). When you add a tool, add its row in the same change.

What the CLI adds, all presentation: finding an agent by exact name (through `list_agents`), the project of a message's reader when the caller names none, text output with other agents' text framed as data, `--file` bodies (inside the current folder only), `--json`, and exit codes (0 done, 1 refused, 2 usage, 3 unreachable).

## Which one to use

| Use the `cortex` CLI | Use MCP |
| --- | --- |
| An agent inside a Cortex session: it is on the session `PATH` and already authenticated; no runtime registers the MCP server in its own config | An MCP client: Claude Desktop, an IDE, an agent framework that speaks MCP |
| A script or a person on the same machine (export `CORTEX_MCP_URL` and the user token as `CORTEX_MCP_TOKEN`) | A remote client through `mcp.public_url` and OAuth |
| Plain text a model reads, or `--json` for a program | Tool schemas a client discovers with `tools/list` |

## Limits of each

- Neither exposes what is desktop-only: tool-request approvals, the process list, enabling skills, hooks and behaviors, the MCP and collaboration settings, the orchestrator conversation. Agent pause, restart and remove do not exist yet (WIT-26). No agent holds an Orchestrator role yet (WIT-26).
- The CLI is local only (no OAuth, no public URL), and on a collaborating project only Claude Code sessions get it on their `PATH` (`cortex_cli` capability), structured or terminal. A terminal session's CLI asks the person in its console before each call, and Cortex never wakes it (`woken_when_idle: false`). OpenCode's adapter denies shell commands and Codex is unverified (ADR 0035 §8).
- A joined agent's plain `cortex …` call runs without a click (`approval.cortex_cli`); `tools call --args '<json>'` contains quotes and waits for the person, like any shell command.
- MCP has no event stream: both poll (`poll_agent_events`, `read_messages`).
