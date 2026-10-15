# Installation

How to get Cortex running on a Windows machine, as the repository stands today (version 0.1.0). There are two ways: the Windows installer (`Cortex_0.1.0_x64-setup.exe`, built with `npm run installer`, see [release.md](release.md)) or a source build started with `Start.bat`. For what the app does once running, see the [user guide](user-guide.md); for architecture, build internals and tests, see [development.md](development.md).

## Supported systems and prerequisites

Cortex is Windows only. Agent processes are launched through Job Objects and ConPTY, which exist only in the Windows build. The workspace still compiles on other systems with stubs, but starting an agent there fails with `process.job_failed`. No other platform is supported.

Developed on Windows 11 with the `x86_64-pc-windows-msvc` Rust toolchain. The repository declares no minimum Windows version and has no CI, so other Windows versions and ARM64 are untested.

| Requirement | Detail |
| --- | --- |
| Microsoft Edge WebView2 runtime | Tauri 2 renders the UI with it. Microsoft preinstalls it on Windows 11. The installer downloads and runs its bootstrapper when it is missing (internet needed); a source build does not install it. |
| Rust 1.89 or newer | `rust-version = "1.89"`, edition 2024. No `rust-toolchain` file pins it. Check with `rustc --version`. |
| Tauri 2 Windows build prerequisites | Microsoft C++ build tools (MSVC) for the Rust toolchain. |
| Node.js and npm | Needed only to build the UI. `vite build` requires Node `^20.19.0` or `>=22.12.0`. `npm test` (vitest, jsdom) requires `^22.22.2`, `^24.15.0` or `>=26.0.0`. |
| At least one agent CLI, logged in | Claude Code, Codex or OpenCode, authenticated for the Windows user that runs Cortex (see [Agent CLI prerequisites](#agent-cli-prerequisites-and-authentication)). Cortex starts without any CLI; a missing one only makes that runtime unavailable. |

## Building and running from source

From the repository root:

```bat
Start.bat
```

`Start.bat` does four things in order:

1. In `apps\desktop\ui`, runs `npm install` only if `node_modules` is missing, then `npm run build` (`tsc --noEmit && vite build` into `apps\desktop\ui\dist`).
2. Runs `cargo build -p cortex-desktop`.
3. Starts `target\debug\cortex-desktop.exe`. The console window stays open and shows startup errors.
4. Returns the exit code of the app; if a build step fails it prints `Falhou. Veja a mensagem acima.` ("Failed. See the message above.") and exits with 1.

`Start.bat release` builds with `--release` and starts `target\release\cortex-desktop.exe`, which has no console window. The script changes into its own directory, so it can be started from anywhere.

Manual equivalent:

```bat
cd apps\desktop\ui
npm ci
npm run build
cd ..\..\..
cargo build -p cortex-desktop --release
target\release\cortex-desktop.exe
```

The UI must be built before compiling `cortex-desktop`: Tauri embeds `apps\desktop\ui\dist` (`frontendDist` in `tauri.conf.json`) at compile time. `cargo build` (and `Start.bat`) produce an executable only; the installer comes from `npm run installer` ([release.md](release.md)). `cargo run -p cortex-desktop` also works once `ui\dist` exists. `npm run dev` starts Vite only; the UI reaches the Core solely through Tauri IPC, so it does nothing useful outside the Tauri host.

## Install with the Windows installer

The installer is `Cortex_0.1.0_x64-setup.exe`, an NSIS setup for 64-bit Windows. Build it with `npm run installer` in `apps\desktop\ui` (output in `target\release\bundle\nsis\`); its size and SHA-256 are listed in [releases.md](releases.md).

> [!NOTE]
> The installer is **not code-signed**: Windows SmartScreen may say "Windows protected your PC". Compare the file's hash first (`Get-FileHash <file> -Algorithm SHA256` in PowerShell), then choose "More info" → "Run anyway".

What the setup does:

- Installs for the current Windows user only and needs no administrator rights. The default folder is `%LOCALAPPDATA%\Cortex`; the directory page lets you pick another one.
- Copies two files there: `cortex-desktop.exe` and `uninstall.exe`. No configuration, credentials or sample data are installed; Cortex creates its data on first start.
- Adds a Start Menu shortcut "Cortex". The last page offers "Create desktop shortcut" and a box to run Cortex right away. A silent install (`/S`) always creates the desktop shortcut.
- Registers "Cortex" (version 0.1.0, publisher Cortex) in Settings → Apps → Installed apps, under `HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Cortex`.
- Installs the WebView2 runtime first if it is missing, by downloading Microsoft's bootstrapper.
- Asks you to close Cortex if it is running from the install folder.

> [!WARNING]
> **Shared folder.** `%LOCALAPPDATA%\Cortex` is also the default Cortex data directory, so with the default choice the program files and your data sit in the same folder. The uninstaller deletes only its own two files and removes the folder only when it is empty, so your data stays. Do not delete that folder by hand to "uninstall" Cortex: that deletes your data too (see [Uninstall and cleanup](#uninstall-and-cleanup)).

**Upgrading.** Run the newer setup: it installs into the same folder and replaces `cortex-desktop.exe`. The data directory is not touched. If the same version is already installed, the setup first asks whether to reinstall or uninstall.

## Launching

After installing, start "Cortex" from the Start Menu (or the desktop shortcut). From a source build, start `Start.bat`, or run `target\debug\cortex-desktop.exe` / `target\release\cortex-desktop.exe` directly. The executable takes no arguments. No `cortex` command-line tool exists (planned as Session 13 in `Planning\TODO.md`, not implemented).

On start the Core creates the data directory and a default `config.json`, then the splash screen waits until the Core is READY. The MCP server runs inside this process and only while the window is open. Closing the window shuts the Core down and stops running agents; on the next start they are STOPPED and must be started again. Agents that were still active when Cortex ended abruptly (crash, process killed, or a shutdown that did not finish) come back CRASHED with `recovery.cortex_restart`.

To run a second, isolated instance, set `CORTEX_DATA_DIR` to another absolute directory and give that directory's `config.json` a different `mcp.port` (or `0`), because the default port 47821 is held by the first instance. `Start.bat` contains a commented `set CORTEX_DATA_DIR=...` line for this.

## Configuration

`config.json` lives in the data directory. It is created with defaults on first start, has no UI, and is read once at startup: edit it with Cortex closed, then start Cortex again. Only `schema_version` (must be `1`) is required; any key you omit keeps its default. Unknown keys are rejected, and an invalid value stops the Core with `config.invalid` naming the field.

| Key | Default | Meaning |
| --- | --- | --- |
| `schema_version` | `1` (required) | Record version. Missing or different value fails with `config.invalid`. |
| `logging.level` | `"info"` | Least severe level written: `error`, `warn`, `info`, `debug`, `trace`. |
| `logging.max_file_bytes` | `5242880` (5 MiB) | Size at which `logs\cortex.log` rotates. Allowed 65536 to 1073741824. |
| `logging.max_files` | `3` | Log files kept, including the active one. Allowed 1 to 20. |
| `resources.max_active_processes` | `6` | Concurrent runtime processes (one per session). Allowed 1 to 32. A start over the limit is refused with `resource.limit_reached`; there is no queue. |
| `orchestrator.max_parallel_tasks` | `2` | Tasks running at once, each on its own agent. Allowed 1 to 32. |
| `mcp.enabled` | `true` | Starts the MCP server. When `false`, no server runs, `mcp.json` is not created and sessions get no `CORTEX_MCP_URL` / `CORTEX_MCP_TOKEN`. |
| `mcp.port` | `47821` | TCP port on `127.0.0.1` (loopback only). `0` lets the system pick; otherwise 1024 to 65535. If the bind fails, Cortex logs `mcp.start_failed` and runs without MCP. |
| `mcp.public_url` | absent | HTTPS origin that reaches this Cortex through your own tunnel, as `https://host[:port]` with no path, query or fragment. Cortex opens no tunnel. See ADR 0010. |
| `runtimes.<id>.executable` | absent (PATH lookup) | Absolute path to the CLI. `<id>` is `claude-code`, `codex` or `opencode`. Must be absolute. Codex requires an `.exe`; OpenCode rejects `.cmd` and `.bat`; Claude Code only requires that the file exists. |

Example (backslashes must be doubled in JSON):

```json
{
  "schema_version": 1,
  "logging": { "level": "debug" },
  "mcp": { "port": 47822 },
  "runtimes": {
    "claude-code": { "executable": "C:\\path\\to\\claude.exe" }
  }
}
```

### Environment variables

| Variable | Who sets it | Effect |
| --- | --- | --- |
| `CORTEX_DATA_DIR` | You | Overrides the data directory. Must be absolute, otherwise start fails with `dirs.invalid_data_dir`. |
| `LOCALAPPDATA` | Windows | Builds the default data directory `%LOCALAPPDATA%\Cortex`. If it is unset and `CORTEX_DATA_DIR` is unset, start fails with `dirs.unresolved`. |
| `PATH` | You | Used to find `claude.exe`, `codex.exe` and `opencode.exe` when `runtimes.<id>.executable` is not set. It is the `PATH` of the Cortex process, so it is fixed when Cortex starts; OpenCode also looks beside an `opencode.cmd` npm shim found in `PATH`. |
| `USERPROFILE` (fallback `HOME`) | Windows | Only used to show the data directory as `~\...` in the window. |
| `CORTEX_MCP_URL`, `CORTEX_MCP_TOKEN` | Cortex | Set by Cortex in the environment of each agent process while MCP is on: the local endpoint and a per-session credential. Do not set them yourself. |
| `OPENCODE_PERMISSION` | Cortex | Set by the OpenCode adapter on its process so edit, bash and webfetch ask; every request is then rejected. |
| `CORTEX_CODEX_EXECUTABLE`, `OPENCODE_EXE` | You (tests only) | Executable overrides for the opt-in real-CLI tests. The product does not read them. |

## Data and log locations

Default data directory: `%LOCALAPPDATA%\Cortex`, or `CORTEX_DATA_DIR` when set.

| Path | Holds |
| --- | --- |
| `config.json` | Configuration (see above). |
| `projects.json`, `agents.json` | Projects and agents; created on first write. |
| `objectives.json` | Objectives with their tasks and attempts; created on first write. |
| `processes.json` | Live runtime processes (PID, creation time, executable, owner); used at the next start to end orphans only when the identity matches. |
| `mcp.json` | The user token of the MCP surface (64 hex characters), created on first start with MCP enabled. Whoever holds it acts as you through MCP. Treat as a secret. |
| `mcp_oauth.json` | OAuth clients and refresh tokens you approved; created on first write. Stored in clear text. Treat as a secret. |
| `cortex.lock` | Instance lock; one Cortex instance owns a data directory. |
| `logs\cortex.log`, `cortex.1.log`, ... | Structured logs, newest in `cortex.log`. |
| `%LOCALAPPDATA%\dev.cortex.desktop` | WebView2 profile of the window (Tauri default for the app identifier), outside the data directory. The UI keeps nothing of its own in browser storage. |

Sessions and agent output are never persisted: agent output (256 KiB per agent) and terminal bytes (1 MiB) live in memory only.

Logs are one JSON object per line (`ts`, `level`, `module`, `event`, `correlation_id`, `fields`). `cortex.log` rotates at `logging.max_file_bytes` into `cortex.1.log`, `cortex.2.log`, and so on, keeping `logging.max_files` files. Secrets appear as `[REDACTED]`. Useful events: `core.starting`, `config.loaded`, `mcp.started`, `mcp.start_failed`, `api.command_failed`, `runtime.shutdown_incomplete`, `runtime.contract_unsupported`. An error shown in the window carries a correlation id: search the log for it. Startup errors that happen before the log opens are shown in the window and, in debug builds only, on the console; release builds have no console.

## Agent CLI prerequisites and authentication

Cortex never reads or stores the credentials of an agent CLI. Each CLI must already be authenticated for the Windows user that runs Cortex. The adapters were verified against Claude Code 2.1.295, codex-cli 0.160.0 and OpenCode 1.18.33.

| Runtime | Executable lookup | Authentication |
| --- | --- | --- |
| Claude Code (`claude-code`) | `runtimes.claude-code.executable` if set (the file must exist), else the first `claude.exe` in `PATH`. Install it with the native installer: an npm install only provides a `.cmd` shim, which Cortex never runs; point the config key at the real `claude.exe` instead. | Not checked by Cortex. Log in with the CLI first; otherwise the first turn fails. Readiness is the CLI's own initialize handshake, with no model call. |
| Codex (`codex`) | `runtimes.codex.executable` if set (must exist and be an `.exe`), else the first `codex.exe` in `PATH`. A `.cmd` shim is refused. | Checked at agent start with `codex login status` (no model call). If it fails, the start fails and tells you to run `codex login` in a terminal. |
| OpenCode (`opencode`) | `runtimes.opencode.executable` if set (must exist; `.cmd` and `.bat` are refused), else the first `opencode.exe` in `PATH`, else the native `node_modules\opencode-ai\bin\opencode.exe` beside an `opencode.cmd` npm shim in `PATH`. | Not checked by Cortex. OpenCode must be configured with a usable provider and model; an unknown model is refused at start. |

The window creates only Claude Code agents. Codex and OpenCode agents are created through the MCP `create_agent` tool and always run in structured mode. Structured agents cannot do anything that needs approval (Claude Code runs with `--permission-prompts none`, Codex with `--sandbox read-only`, OpenCode requests are rejected). Details: [user guide](user-guide.md) and ADR 0003, 0006 and 0009.

## Troubleshooting

| Symptom | Check | Fix |
| --- | --- | --- |
| Build stops because `apps\desktop\ui\dist` is missing | `dir apps\desktop\ui\dist\index.html` | Run `npm run build` in `apps\desktop\ui` before `cargo build` or `cargo test -p cortex-desktop`. |
| `npm run build` or `npm test` fails on engine or syntax errors | `node --version` against the Node ranges above. | Install a supported Node.js. |
| `cargo` rejects the workspace or its edition | `rustc --version` must be 1.89 or newer. | `rustup update`. |
| Linker error such as `link.exe not found` | The MSVC build tools are missing. | Install the Microsoft C++ build tools (a Tauri 2 prerequisite). |
| `Start.bat` prints `Falhou. Veja a mensagem acima.` | The failing step is the last `[n/3]` line above it. | Fix that step (npm or cargo) using the rows above. |
| No window opens; debug console prints `Cortex could not open its window`; exit code 1 | Microsoft Edge WebView2 Runtime listed under Installed apps. With an invalid WebView2 runtime Tauri can also keep running without a window. | Install the WebView2 Evergreen runtime. Check `echo %ERRORLEVEL%` after the run. |
| Splash says "Cortex Core could not start", code `instance.already_running` | `cortex-desktop.exe` already running in Task Manager and holding `cortex.lock` in the data directory. | Close the other instance, or set `CORTEX_DATA_DIR` to another absolute path. |
| Splash shows `config.invalid` | The message names the field. Open `config.json`; unknown keys, out-of-range values, bad JSON and a wrong `schema_version` are all rejected. | Correct the field per the table above. Deleting `config.json` regenerates defaults but loses your `runtimes.*` paths. |
| Splash shows `dirs.invalid_data_dir` or `dirs.unresolved` | `echo %CORTEX_DATA_DIR%` (must be absolute) and `echo %LOCALAPPDATA%`. | Set `CORTEX_DATA_DIR` to an absolute writable folder, or unset it. |
| Agent start fails with `runtime.not_installed` | `where.exe claude.exe` (or `codex.exe`, `opencode.exe`). The message says whether the CLI was missing from `PATH` or the configured path does not exist. | Install the native CLI, or set `runtimes.<id>.executable` and restart Cortex. A `PATH` change after Cortex launched needs a restart of Cortex (and of the terminal that started it). |
| Codex agent start fails asking for login | `codex login status` in a terminal. | `codex login`, then start the agent again. |
| Start fails with `resource.limit_reached` | The Processes screen lists live runtime processes; the limit is `resources.max_active_processes` (6). | Stop another agent, or raise the limit and restart. |
| Agent stays in STARTING | A start waits up to 60 s for the runtime to report ready. Read `logs\cortex.log`. | Press Stop, fix the cause, then Start. |
| MCP screen shows Off | `mcp.enabled` in `config.json`, and `mcp.start_failed` in the log (`mcp.bind_failed` means the port is taken: `netstat -ano \| findstr :47821`). `mcp.token_record_invalid` means `mcp.json` is corrupt. | Set `mcp.enabled` to `true`, change `mcp.port`, or delete `mcp.json` (a new token is generated; reconfigure local MCP clients). Restart Cortex. |
| Antivirus quarantines a test binary while running `cargo test` | The `codex` integration test binary of `cortex-bootstrap` was once flagged as a false positive (ADR 0006). | Exclude it in your antivirus, or run the suite without that test. |

## Uninstall and cleanup

**Installed with the setup.** Close Cortex, then uninstall "Cortex" from Settings → Apps → Installed apps (or run `uninstall.exe` in the install folder). The uninstaller removes `cortex-desktop.exe`, `uninstall.exe`, the Start Menu and desktop shortcuts and the Settings entry. It keeps the Cortex data directory and everything in it. Its checkbox "Delete the application data" removes only `%APPDATA%\dev.cortex.desktop` and `%LOCALAPPDATA%\dev.cortex.desktop` (the WebView2 profile: browser cache), never `%LOCALAPPDATA%\Cortex`. To remove your Cortex data as well, delete the files in the table below after uninstalling.

**Source build.** A source build installs nothing: no registry entries, no services, no shortcuts. Cleanup means deleting folders. Close Cortex first (Task Manager should show no `cortex-desktop.exe`); closing the window stops running agents.

| What | Delete it to | What you lose |
| --- | --- | --- |
| `target\`, `apps\desktop\ui\node_modules`, `apps\desktop\ui\dist` in the repository | Free disk space | Nothing but build output; `Start.bat` rebuilds it. |
| `%LOCALAPPDATA%\Cortex` (or `CORTEX_DATA_DIR`) | Remove all Cortex data | Everything below. |
| `config.json` only | Reset configuration | Your edits, including `runtimes.*` paths; defaults are regenerated at the next start. |
| `projects.json`, `agents.json`, `objectives.json` | Forget projects, agents and task history | The definitions of your projects and agents (name, runtime, interaction, model) and every objective and task with its attempts. The project folders themselves are not touched. |
| `mcp.json` | Rotate the MCP user token | The current token; a new one is generated at the next start and local MCP clients must be reconfigured. |
| `mcp_oauth.json` | Revoke all remote MCP clients | All approved OAuth clients and refresh tokens; remote clients must be approved again. |
| `logs\` | Remove logs | Diagnostic history only. |
| `%LOCALAPPDATA%\dev.cortex.desktop` | Remove the WebView2 profile | A browser cache; no Cortex data. |

Cortex stores only the path of each project folder, so deleting the data directory never deletes your code. Credentials and settings of Claude Code, Codex and OpenCode belong to those CLIs and are not removed: log out or uninstall them with the CLI itself. Delete the data directory only when you accept losing the rows above; they cannot be recovered.
