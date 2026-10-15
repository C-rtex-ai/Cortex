# Releases

Every Cortex build that was produced as an installer, newest first. Development milestones (the V1.0 and V1.5 sessions in `Planning/TODO.md`) are not releases and are not listed. How a release is built and checked is in [release.md](release.md).

> [!WARNING]
> Releases are not code-signed. Compare the SHA-256 of the file you received with the value below before running it (`Get-FileHash <file> -Algorithm SHA256` in PowerShell).

## 0.1.0

- **Artifact:** `Cortex_0.1.0_x64-setup.exe` (NSIS, x64, per-user), built with `npm run installer` on 2026-10-13.
- **Size:** 3,097,507 bytes (2.95 MiB). The installed `cortex-desktop.exe` is 12,820,992 bytes.
- **SHA-256:** `092E6545E87D52D70D8FD0CD1EDAE4A2B1CB70CBC6C96493E4B9FA73D91EF96F`
- **Signature:** none (`NotSigned`).
- **Requirements:** Windows x64 with the WebView2 runtime (installed by the setup when missing, with internet access); at least one agent CLI installed and logged in for the agents to start (see [installation.md](installation.md#agent-cli-prerequisites-and-authentication)).
- **Contents:** the frameless window with Cortex's own title bar; Agents, Tasks, Processes and MCP screens; Claude Code, Codex and OpenCode runtimes; the local MCP server. See the [user guide](user-guide.md) for what each does.
- **Validation done:** artifact type, size, hash, signature status and version metadata; the generated NSIS script; the packaged release binary passed the scripted window check (30/30) and the agent workflow with a real Claude Code turn (8/8).
- **Not validated by the build:** running the setup, the installed shortcuts, upgrade over an existing install and uninstall. These are left to a manual test on the target machine (the steps above).
- **Limitations:** not code-signed; per-user only (no all-users install, no MSI); binaries and Cortex data share `%LOCALAPPDATA%\Cortex` (the uninstaller keeps the data); no auto-update; Windows only; no `cortex` command-line tool. The product limitations are in the [user guide](user-guide.md#11-limitations).
