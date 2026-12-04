# Security Policy

## Supported versions

Security fixes go to the latest release listed in [docs/releases.md](docs/releases.md) and to the default branch. Older builds are not maintained.

## Reporting a vulnerability

Do not report vulnerabilities in public issues, pull requests or discussions.

Report them privately through GitHub's private vulnerability reporting: the **Security** tab of this repository, then **Report a vulnerability**.

> **Maintainers:** enable private vulnerability reporting in the repository settings before publication. Until then, no private channel exists. Do not publish a contact address here without the owner's approval.

Include:

- the Cortex version or commit, and the Windows version;
- the steps to reproduce, and the impact you expect;
- whether the issue needs a signed-in agent CLI, a remote MCP client or a local user session.

Response times are not yet defined: [to be set by the maintainers].

## Security model in brief

Facts from the repository documentation, so reporters can judge scope:

- The MCP server listens on `127.0.0.1` (default port 47821) and requires a bearer token. Remote clients reach it only through a tunnel the user sets up, and each remote client is approved in the window through OAuth. See [ADR 0008](docs/adr/0008-mcp-server.md) and [ADR 0010](docs/adr/0010-mcp-acesso-remoto-oauth.md).
- Agents run as the Windows user that started Cortex, with that user's files and the agent CLI's own sign-in.
- Structured agents cannot approve actions: Claude Code runs with `--permission-prompts none`, Codex with `--sandbox read-only`, and OpenCode permission requests are rejected. See [docs/user-guide.md](docs/user-guide.md).
- Release installers are not code-signed. Check the SHA-256 listed in [docs/releases.md](docs/releases.md) before running a downloaded installer.

## Secrets

Never commit credentials, tokens or private keys, not even in tests or in a later commit that removes them: the history keeps them. If you find one, report it through the channel above.
