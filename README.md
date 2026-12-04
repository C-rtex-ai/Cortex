# Cortex

Cortex is a Windows desktop application that runs AI coding-agent CLIs (Claude Code, Codex, OpenCode) as managed "agents" and controls them from one window. Version 0.2.0, distributed as an unsigned per-user Windows installer (`Cortex_0.2.0_x64-setup.exe`) or built from source.

## Screenshots

<p align="center">
  <img src="apps/landing/public/shots/fig-agents@2x.webp" alt="Cortex showing coding agents and their live terminal output" width="720">
</p>
<p align="center"><em>Managed agents and their live terminal sessions.</em></p>

<p align="center">
  <img src="apps/landing/public/shots/fig-terminal@2x.webp" alt="Cortex terminal view" width="720">
</p>
<p align="center"><em>Work with a coding agent from the Cortex desktop window.</em></p>

## What problem it solves

Each coding-agent CLI is a separate terminal session with its own process, state and lifecycle. Cortex puts them under one control surface: you register projects and agents, start, stop and restart the CLI processes, read their output (or use the CLI's own terminal inside the window), hand work to agents as tasks, and let external tools drive the same operations through a local MCP server.

## What it does today

- Projects and Agents kept in JSON files in a per-user data directory; Agent state is tracked (CREATED, STARTING, READY, BUSY, PAUSED, STOPPING, STOPPED, FAILED, CRASHED) and Start / Stop / Restart / Pause are available from the window, from the card or from a right-click menu on it. An agent can be given the orchestrator role: it coordinates other agents and cannot read, change or run anything in the project.
- Three runtime adapters: Claude Code (structured or terminal mode), Codex (structured, read-only sandbox) and OpenCode (structured, over ACP). The window creates only Claude Code agents; Codex and OpenCode agents are created through the MCP `create_agent` tool.
- Orchestrator panel and Tasks screen: one instruction becomes one Objective with one Task, taken by an eligible READY structured Agent of the project. Retries, waiting reasons and Cancel are supported.
- MCP server inside the desktop process on `127.0.0.1:47821` (configurable), with 37 tools, bearer-token access for local clients and OAuth approval in the window for remote clients that reach Cortex through your own HTTPS tunnel.
- Runtimes screen, opened on first start: shows for each CLI whether it is found, its version and whether it is signed in, and installs the missing ones you select with their official installers (winget for Claude Code, OpenAI's installer for Codex, npm for OpenCode). Existing installs are kept; signing in stays with each CLI. A CLI installed while Cortex runs is found without a restart.
- Processes screen, structured JSON logs with rotation, and a configuration file read at startup.

## Limitations

- Windows only. Process launching uses Job Objects and ConPTY, which exist only in the Windows build. The workspace compiles elsewhere with stubs, but no agent can start there.
- No `cortex` command-line tool and no settings screen (edit `config.json` and restart). The installer is not code-signed.
- Structured agents cannot do anything that needs approval: Claude Code runs with `--permission-prompts none`, Codex with `--sandbox read-only`, and OpenCode permission requests are rejected.
- Sessions and agent output are in memory: after a normal close agents come back STOPPED, and if Cortex ended abruptly while they were active they come back CRASHED. Either way they must be started again.
- The window has five areas: Workspace, Activity, Control, Extensions and Settings (ADR 0044). Context, Resources and Tools have no page; Events is Activity › Events and holds only what arrived while the window was open (ADR 0045). The Hooks and Behaviours pages open but are read-only: they show what `hooks.json` and `behaviors.json` define.

The full list is in the [user guide](docs/user-guide.md).

## Platform and prerequisites

- Windows x64 with the Microsoft Edge WebView2 runtime (the installer adds it when missing). Developed and tested on Windows 11; Windows 10 version 1809 or later is expected to work but is untested.
- To build from source: Rust 1.89 or newer (the development machine uses `x86_64-pc-windows-msvc`) with the Tauri 2 Windows prerequisites, and Node.js with npm (20.19+ or 22.12+ to build the UI; the UI tests need a newer Node, see [docs/installation.md](docs/installation.md)).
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
| `crates/cortex-bootstrap` | Composition root: builds the Core and drives startup, ready, drain, stop |
| `apps/desktop/src-tauri` | `cortex-desktop`: Tauri 2 host and IPC commands |
| `apps/desktop/ui` | React UI; reaches the Core only through Tauri IPC |
| `apps/landing`, `apps/commercial` | Public landing page (ADR 0007) and a Remotion video project; not part of the app |
| `apps/docs` | Documentation site generated from this README and `docs/*.md` (ADR 0013); not part of the app |

Details, lifecycle and the layering rules (checked by `crates/cortex-bootstrap/tests/architecture.rs`) are in [docs/development.md](docs/development.md).

## Install

Run `Cortex_0.2.0_x64-setup.exe` (per-user, no administrator rights; build it with `npm run installer`, see [docs/release.md](docs/release.md)), or build and launch from source with the commands in [Development setup and commands](#development-setup-and-commands). Prerequisites, the installer, configuration, data locations, troubleshooting and uninstall are in [docs/installation.md](docs/installation.md).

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
| `npm run build` | `apps/desktop/ui` | `tsc --noEmit` then `vite build` into `ui/dist`; must exist before compiling `cortex-desktop` |
| `cargo build -p cortex-desktop [--release]` | repo root | Builds `target\<profile>\cortex-desktop.exe` (no installer) |
| `npm run installer` | `apps/desktop/ui` | Rebuilds the UI, builds the release host and packages `target\release\bundle\nsis\Cortex_<version>_x64-setup.exe` |
| `cargo run -p cortex-desktop` | repo root | Runs the host; needs `apps/desktop/ui/dist` |
| `npm run dev` | `apps/desktop/ui` | Vite only; the UI works only inside the Tauri host, so this alone shows nothing useful |

## Launching

Build the UI and desktop host using the commands above, then start `target\debug\cortex-desktop.exe` or `target\release\cortex-desktop.exe`. The executable takes no arguments. The MCP server is hosted by the desktop app and runs only while the app is open.

> [!NOTE]
> There is no `cortex` command-line tool. It is not implemented; scripts and other tools can drive Cortex through its MCP server instead.

## Tests and build

| Command | What it covers |
| --- | --- |
| `cargo test --workspace --exclude cortex-desktop` | Whole Rust suite without the UI build; tests that drive real CLIs are `#[ignore]`d |
| `cargo test -p cortex-desktop` | Tauri commands on a mock runtime; needs `apps/desktop/ui/dist` |
| `cargo test -p cortex-bootstrap --test architecture` | Crate layering checks |
| `npm run typecheck` and `npm test` in `apps/desktop/ui` | `tsc --noEmit` and `vitest run` |
| `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` | Style and lint, default settings |

Opt-in tests against the real CLIs (`cargo test -p cortex-bootstrap --test runtime|codex|opencode -- --ignored`) need the CLI installed and logged in, and can spend model tokens. See [docs/development.md](docs/development.md) for details. Three workflows live in `.github/workflows/`. `checks.yml` runs on pull requests and on pushes to `main`: UI `npm ci`, typecheck, tests and build, then `cargo test --workspace --locked` on Windows. `dependency-audit.yml` runs `cargo audit` and `npm audit` on the same triggers and every Monday. `windows-installer.yml` builds the NSIS installer on a `v*.*.*` tag or by hand, with its SHA-256 and a workflow artifact (30 days). None of them runs `cargo fmt` or `cargo clippy` yet, and none publishes anything.

## Documentation

- [docs/installation.md](docs/installation.md): prerequisites, building, configuration, data and logs, troubleshooting, cleanup
- [docs/user-guide.md](docs/user-guide.md): what the app does today, screens, workflows, limitations
- [docs/development.md](docs/development.md): architecture, lifecycle, build and test
- [docs/reference.md](docs/reference.md): command reference, the 37 MCP tools with parameters and results, and the actions of the window
- [docs/release.md](docs/release.md): versioning, building the installer, signing and validation
- [docs/releases.md](docs/releases.md): the releases built so far (0.1.0, 0.2.0), with size and SHA-256
- [docs/adr/](docs/adr/): design record, ADR 0001 to 0013 (Portuguese)
- [Planning/](Planning/): sprint plans and implementation notes

## Project status

Current work and implementation notes are in [Planning/](Planning/) and the design records in [docs/adr/](docs/adr/).

Whatever is not built yet is a plan, not a feature. The workspace declares `UNLICENSED` and publishes nothing.

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) for the setup, the checks to run and the layering rules. Report security issues privately as described in [SECURITY.md](SECURITY.md). Help with setup problems is in [SUPPORT.md](SUPPORT.md). Everyone taking part follows the [Code of Conduct](CODE_OF_CONDUCT.md).

## Roadmap

There is no published roadmap yet. Work that is planned but not built is marked **not implemented** in [docs/development.md](docs/development.md), and the sprint plans are in [Planning/](Planning/).

## License and trademark

No license has been published for this repository yet. Do not assume one: the `LICENSE` file is pending a decision by the copyright holder. The name and visual identity of Cortex are not covered by any software license; see the draft [TRADEMARK.md](TRADEMARK.md).
