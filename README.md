# Cortex

[![Dependency audit](https://github.com/C-rtex-ai/Cortex/actions/workflows/dependency-audit.yml/badge.svg?branch=main)](https://github.com/C-rtex-ai/Cortex/actions/workflows/dependency-audit.yml)

Cortex is an [AI agent orchestrator for Windows](https://cortex-ai.pntr.dev/ai-agent-orchestrator) that runs AI coding-agent CLIs (Claude Code, Codex, OpenCode) as managed "agents" and controls them from one window. Site and beta: [cortex-ai.pntr.dev](https://cortex-ai.pntr.dev/). Version 0.2.0, distributed as an unsigned per-user Windows installer (`Cortex_0.2.0_x64-setup.exe`) or built from source.

<p align="center">
  <img src="apps/landing/public/shots/fig-agents@2x.webp" width="1280" alt="The Cortex Agents screen with Claude Code, Codex and OpenCode agents during a recorded run.">
</p>

*The Agents screen during a run recorded in Cortex on 13 Oct 2026, in
the real app. The agents' output is real; the project is a small
example service with two planted bugs.*

## What problem it solves

Each coding-agent CLI is a separate terminal session with its own process, state and lifecycle. Cortex puts them under one control surface: you register projects and agents, start, stop and restart the CLI processes, read their output (or use the CLI's own terminal inside the window), hand work to agents as tasks, and let external tools drive the same operations through a local MCP server.

## What it does today

- Projects and Agents kept in JSON files in a per-user data directory; Agent state is tracked (CREATED, STARTING, READY, BUSY, PAUSED, STOPPING, STOPPED, FAILED, CRASHED) and Start / Stop / Restart / Pause are available from the window, from the card or from a right-click menu on it. An agent can be given the orchestrator role: it coordinates other agents and cannot read, change or run anything in the project.
- Three runtime adapters — Claude Code, Codex and OpenCode — each structured or terminal mode; agents of any runtime are created from the New agent dialog or through the MCP `create_agent` tool. Structured Codex runs with a read-only sandbox; structured OpenCode runs over ACP.
- Orchestrator panel and Tasks screen: one instruction becomes one Objective with one Task, taken by an eligible READY structured Agent of the project. Retries, waiting reasons and Cancel are supported.
- MCP server inside the desktop process on `127.0.0.1:47821` (configurable), with 32 tools, bearer-token access for local clients and OAuth approval in the window for remote clients that reach Cortex through your own HTTPS tunnel.
- Runtimes screen, opened on first start: shows for each CLI whether it is found, its version and whether it is signed in, and installs the missing ones you select with their official installers (winget for Claude Code, OpenAI's installer for Codex, npm for OpenCode). Existing installs are kept; signing in stays with each CLI. A CLI installed while Cortex runs is found without a restart.
- Processes screen, structured JSON logs with rotation, and a configuration file read at startup.

## Limitations

- Windows only. Process launching uses Job Objects and ConPTY, which exist only in the Windows build. The workspace compiles elsewhere with stubs, but no agent can start there.
- No general `cortex` command-line tool for users and no settings screen (edit `config.json` and restart). The source tree contains a `cortex` collaboration command for agents (`crates/cortex-cli`, ADR 0035), but the installer does not ship it yet. The installer is not code-signed.
- Structured agents cannot do anything that needs approval: Claude Code runs with `--permission-prompts none`, Codex with `--sandbox read-only`, and OpenCode permission requests are rejected.
- Sessions and agent output are in memory: after a normal close agents come back STOPPED, and if Cortex ended abruptly while they were active they come back CRASHED. Either way they must be started again.
- Several sidebar items (Context, Resources, Events, Tools) and the account menu are visible but not functional. The Hooks and Behaviours screens open but are read-only: they show what `hooks.json` and `behaviors.json` define.

The full list is in the [user guide](docs/user-guide.md).

## Platform and prerequisites

- Windows x64 with the Microsoft Edge WebView2 runtime (the installer adds it when missing). Developed and tested on Windows 11; Windows 10 version 1809 or later is expected to work but is untested.
- To build from source: Rust 1.89 or newer (the development machine uses `x86_64-pc-windows-msvc`) with the Tauri 2 Windows prerequisites, and Node.js with npm for the UI (Node `^22.22.2`, `^24.15.0` or `>=26.0.0`, as declared in `apps/desktop/ui/package.json` `engines`; the repository `.nvmrc` pins Node 24). `vite build` alone accepts older Node (`^20.19.0` or `>=22.12.0`), but the locked test dependencies do not — see [docs/installation.md](docs/installation.md).
- At least one agent CLI installed and logged in as the Windows user that runs Cortex. None is needed to start Cortex.

## Architecture

A Rust workspace with strict layering, plus a React/TypeScript UI:

| Part | Role |
| --- | --- |
| `crates/cortex-domain` | Entities, state machines, structured errors, ports |
| `crates/cortex-application` | Cortex API: the single entry point of every surface |
| `crates/cortex-infrastructure` | Config, data directory, instance lock, logs, process, PTY and storage implementations |
| `crates/cortex-runtime-claude-code`, `-codex`, `-opencode` | Runtime adapters; only they know their CLI |
| `crates/cortex-mcp` | MCP server (Streamable HTTP, OAuth 2.1 for remote clients) |
| `crates/cortex-cli` | The `cortex` collaboration command for agents (ADR 0035); standalone MCP client, not shipped in the installer yet |
| `crates/cortex-bootstrap` | Composition root: builds the Core and drives startup, ready, drain, stop |
| `apps/desktop/src-tauri` | `cortex-desktop`: Tauri 2 host and IPC commands |
| `apps/desktop/ui` | React UI; reaches the Core only through Tauri IPC |
| `apps/landing`, `apps/commercial` | Public landing page (ADR 0007) and a Remotion video project; not part of the app |
| `apps/docs` | Documentation site generated from this README and `docs/*.md` (ADR 0013); not part of the app |

Details, lifecycle and the layering rules (checked by `crates/cortex-bootstrap/tests/architecture.rs`) are in [docs/development.md](docs/development.md).

## Install

Run `Cortex_0.2.0_x64-setup.exe` (per-user, no administrator rights; build it with `npm run installer`, see [docs/release.md](docs/release.md)), or run from source with `Start.bat` (below). Prerequisites, the installer, configuration, data locations, troubleshooting and uninstall are in [docs/installation.md](docs/installation.md).

## Development setup and commands

```bat
cd apps\desktop\ui
npm ci
npm run build
cd ..\..\..
cargo build -p cortex-desktop
```

| Command | Directory | What it does |
| --- | --- | --- |
| `Start.bat` / `Start.bat release` | repo root | Installs UI dependencies if `node_modules` is missing, builds the UI, builds `cortex-desktop` (debug or release) and starts it |
| `npm run build` | `apps/desktop/ui` | `tsc --noEmit` then `vite build` into `ui/dist`; must exist before compiling `cortex-desktop` |
| `cargo build -p cortex-desktop [--release]` | repo root | Builds `target\<profile>\cortex-desktop.exe` (no installer) |
| `npm run installer` | `apps/desktop/ui` | Rebuilds the UI, builds the release host and packages `target\release\bundle\nsis\Cortex_<version>_x64-setup.exe` |
| `cargo run -p cortex-desktop` | repo root | Runs the host; needs `apps/desktop/ui/dist` |
| `npm run dev` | `apps/desktop/ui` | Vite only; the UI works only inside the Tauri host, so this alone shows nothing useful |

## Launching

Run `Start.bat` (debug build, keeps a console window) or `Start.bat release` (no console window), or start `target\debug\cortex-desktop.exe` / `target\release\cortex-desktop.exe` directly after a build. The executable takes no arguments. The MCP server is hosted by the desktop app and runs only while the app is open.

> [!NOTE]
> There is no general `cortex` command-line tool for users yet; scripts and other tools can drive Cortex through its MCP server instead. The `cortex` binary in `crates/cortex-cli` is the agents' collaboration command (ADR 0035) and is not included in the installer yet.

## Tests and build

| Command | What it covers |
| --- | --- |
| `cargo test --workspace --exclude cortex-desktop` | Whole Rust suite without the UI build; tests that drive real CLIs are `#[ignore]`d |
| `cargo test -p cortex-desktop` | Tauri commands on a mock runtime; needs `apps/desktop/ui/dist` |
| `cargo test -p cortex-bootstrap --test architecture` | Crate layering checks |
| `npm run typecheck` and `npm test` in `apps/desktop/ui` | `tsc --noEmit` and `vitest run` |
| `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` | Style and lint, default settings |

Opt-in tests against the real CLIs (`cargo test -p cortex-bootstrap --test runtime|codex|opencode -- --ignored`) need the CLI installed and logged in, and can spend model tokens. See [docs/development.md](docs/development.md) for details. There are two workflows. `.github/workflows/dependency-audit.yml` runs on pushes to `main`, on pull requests, weekly and by hand: `cargo audit` on `Cargo.lock` and `npm audit --audit-level=high` on the desktop UI, reading the lockfiles only. `.github/workflows/windows-installer.yml` is the release workflow. It runs on a `v*.*.*` tag or by hand, on a Windows runner: UI `npm ci`, `npm run typecheck` and `npm test`, UI build, `cargo test --workspace --locked`, then the NSIS installer build, its SHA-256 and a workflow artifact (30 days). Neither workflow runs `cargo fmt` or `cargo clippy`; tests run only in the installer workflow, not on pushes or pull requests. Nothing is published automatically.

## Documentation

- [docs/installation.md](docs/installation.md): prerequisites, building, configuration, data and logs, troubleshooting, cleanup
- [docs/user-guide.md](docs/user-guide.md): what the app does today, screens, workflows, limitations
- [docs/development.md](docs/development.md): architecture, lifecycle, build and test
- [docs/reference.md](docs/reference.md): command reference, the 32 MCP tools with parameters and results, and the actions of the window
- [docs/release.md](docs/release.md): versioning, building the installer, signing and validation
- [docs/releases.md](docs/releases.md): the releases built so far (0.1.0, 0.2.0), with size and SHA-256
- [docs/adr/](docs/adr/): design record, ADR 0001 to 0035 (Portuguese)
- [Planning/Plan.md](Planning/Plan.md) and [Planning/TODO.md](Planning/TODO.md): architecture and roadmap

## Project status

Current status, work packages and decisions are in [Planning/TODO.md](Planning/TODO.md) and [Planning/Plan.md](Planning/Plan.md).

Whatever is not built yet is a plan, not a feature.

## Contributing and support

- [CONTRIBUTING.md](CONTRIBUTING.md): prerequisites, validation
  commands per area, and how to propose a change
- [SUPPORT.md](SUPPORT.md): where to ask a question or report that
  something does not work
- [SECURITY.md](SECURITY.md): report vulnerabilities privately,
  never in a public issue
- [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md): expected behaviour and
  how to report abuse

## License

Cortex is open source under the [GNU Affero General Public License v3.0](LICENSE)
(AGPL-3.0-only). You may clone, study, use, modify and redistribute it, including
commercially — provided derivatives stay open source under the same license,
with source available to anyone who interacts with them over a network, and the
copyright and license notices are preserved. Closed-source copies or rebranded
proprietary versions are not permitted. A separate commercial license is
available from the author for uses that cannot comply with the AGPL.

Copyright (C) 2026 Artur João Darós.

[![As seen on Open Source Alternatives](https://www.opensourcealternatives.to/badge-osa.svg)](https://www.opensourcealternatives.to)
