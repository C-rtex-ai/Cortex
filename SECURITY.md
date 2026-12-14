# Security Policy

## Reporting a vulnerability

Please do not open a public issue for security problems.

Report vulnerabilities privately through GitHub's private vulnerability
reporting for this repository (**Security** tab → **Report a
vulnerability**), or by email to
[cortexdevs@cortex-ai.pntr.dev](mailto:cortexdevs@cortex-ai.pntr.dev).

Include what you found, how to reproduce it, and the version or commit
affected. You should get an acknowledgement within a few days. This is
a solo-maintained project, so fixes may take some time depending on
severity.

## Scope

Cortex runs AI coding-agent CLIs on your own machine and exposes a
local MCP server on `127.0.0.1`. Reports about the following are
especially welcome:

- Ways for a local process or a web page to drive Cortex or its agents
  without the bearer token or the in-window approval.
- Secrets (tokens, API keys, credentials) leaking into logs, agent
  output, or files Cortex writes.
- Agent sandbox escapes: an agent reading, changing or running things
  outside what its runtime and role allow.

## Supported versions

Only the latest release is supported. Cortex is pre-1.0 and distributed
as an unsigned Windows installer; verify the SHA-256 published in
[docs/releases.md](docs/releases.md) before running it.
