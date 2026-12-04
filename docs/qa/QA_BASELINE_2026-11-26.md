# Cortex QA baseline, 2026-11-26

Linear: WIT-52. Branch at the time: `feat/research-first-planning` (HEAD c60b8d2) with about 460 uncommitted changes of the user's own work in progress. QA did not stash, reset, format or edit any of them. No production code was changed in this cycle.

Builds tested:

- **Release 1.5.0**: the installed `%LOCALAPPDATA%\Cortex\cortex-desktop.exe` (built 2026-11-23), which is what beta users run.
- **WIP debug**: the current working tree, built into `target/e2e` (`cargo build -p cortex-desktop --target-dir target/e2e`).

Every real-app run used an isolated profile in the session scratchpad (`LOCALAPPDATA=<scratch>\local`, `WEBVIEW2_USER_DATA_FOLDER=<scratch>\webview`, `CLAUDE*`/`ANTHROPIC*` variables cleared), driven over the WebView2 DevTools protocol. Project context for later cycles: [.agents/qa-project-context.md](../../.agents/qa-project-context.md).

> **Update 2026-11-28:** every confirmed bug and the security, risk and reliability items with a code fix were fixed and verified. See [Remediation, 2026-11-28](#remediation-2026-11-28). S-02 needs one dashboard setting.

## 1. Executive summary

- **The automated suites are green, but the real-CLI suite is red.** UI: 1180 of 1180 tests pass. Rust: 2137 pass, 0 fail, 28 ignored. Landing: 85 of 85 pass. Of the 9 ignored real-CLI tests that were run, 7 fail every time, even run one at a time, so that suite cannot gate a release today (B-07).
- **The core flows work on both builds.** These all behaved correctly:
  - first start and activation input checks;
  - all 18 pages, with no console error;
  - the agent lifecycle in structured and terminal mode;
  - a real Claude Code turn ("OK" in about 4.7 s);
  - MCP security probes: 18 of 18 passed.
- **Four High findings affect real users in common situations:**
  - **B-01:** Cortex rewrites the global Claude Code and Antigravity status-line settings to point at whichever data directory started last. It never restores them, so they end up pointing at deleted folders.
  - **B-02:** after a close, the process can stay alive with no window for up to about 2 minutes. Reopening Cortex in that time exits silently.
  - **B-03:** stopping a terminal-mode agent intermittently hangs 25 s and marks the agent CRASHED.
  - **B-04:** when the MCP port is taken (it is taken on this machine right now, by another app), the MCP page says the server is turned off and gives the wrong fix.
- **Security:** the MCP endpoint is well hardened, and no secret was found in the git history. The beta gate is enforced only on the client: a made-up, well-formed code opens the app (S-01, Medium).
- **Verdict: not ready to expand the beta until B-01, B-02 and B-04 are fixed and B-03 is understood** (section 10).

## 2. Features and workflows inspected

| Area | What was exercised | Build |
| --- | --- | --- |
| First start | Fresh profile, broken `config.json`, Reset configuration, activation screen | Release |
| Beta activation | Format validation, `aria-invalid`, host storage of a made-up code, restart with it | Release |
| Navigation | Every page of every sidebar area (18), headings, console errors, unnamed buttons, odd text (`undefined`, `NaN`) | Both |
| Projects | Create; invalid root; empty name | Both |
| Agents (structured) | Create, start to READY, remove while READY (refused), start again (idempotent), stop, stop again, remove; tracked processes for 20 s after stop | Both |
| Agents (terminal) | 9 start/stop cycles of Claude Code in ConPTY, with the OS process tree while READY | Both |
| Real model turn | One Claude Code haiku turn, output, stop, processes | Release |
| MCP server | Auth, Host/Origin checks, limits, JSON-RPC errors, unknown tools, invalid arguments, 60 slow sockets, 50 parallel calls | Both |
| `cortex` CLI | Usage, missing env, unreachable endpoint, non-local URL, bad arguments | WIP |
| Concurrency | Second instance on the same data dir; relaunch right after a close | Release |
| Corrupted state | `config.json` without `schema_version`; truncated `agents.json` | Release |
| Shutdown | Window close: drain sequence in the log and time to exit | Both |
| Dependencies and secrets | `npm audit` (UI, landing), secret patterns in tracked files and the whole git history, Supabase advisors (CortexBETA) | n/a |

## 3. Tests executed and actual results

| Check | Command or method | Result |
| --- | --- | --- |
| UI typecheck | `npm run typecheck` (apps/desktop/ui) | Pass |
| UI tests | `npx vitest run` | Pass: 73 files, 1180 tests (186 s, while cargo compiled in parallel) |
| UI build | `npm run build` | Pass. Single 1.02 MB chunk (288 KB gzip), with the known size warning |
| Rust workspace | `cargo test --workspace --locked --no-fail-fast` | Pass: 57 binaries, 2137 passed, 0 failed, 28 ignored (233 s) |
| Real CLI: terminal mode | `cargo test -p cortex-bootstrap --test runtime -- --ignored terminal_draws` | **Fail: 6 of 6.** Five fail at `list_processes().is_empty()` after STOPPED; Claude Code failed with `claude.exe outlived its session`. Run serially, Claude Code and Codex still fail at `list_processes` |
| Real CLI: Claude starts, answers, stops | `... --ignored real_claude_code_starts_answers` | Pass |
| Real CLI: Claude turn | `... --ignored real_claude_code_completes_a_turn` | **Fail**: the turn and its usage are right, but `list_processes` is not empty after stop |
| Real CLI: Claude killed from outside | `... --ignored real_claude_code_killed_from_outside` | Pass |
| Real CLI: usage limits | `--test usage_real -- --ignored` | 1 pass. `the_start_asks_the_status_lines_for_a_snapshot` **failed** (`not updated: [false, true]`; it uses the real data dir, see section 5) |
| Landing tests | `npx vitest run` (apps/landing) | Pass: 85 |
| npm audit | `npm audit` | UI: 0 vulnerabilities. Landing: 1 high (`undici` through `jsdom`, dev only), 0 in production dependencies |
| Secret scan | Regex over tracked files and `git log --all -p` | Only test fixtures. `apps/desktop/ui/.env` holds only a public URL |
| Supabase advisors | `get_advisors` security and performance | 1 WARN (leaked password protection off), 6 INFO (RLS on, no policies: deny-all by design), 1 unused index |
| Page sweep | CDP: every page, heading, console errors and exceptions, screenshots | Pass on both builds: 18 of 18, 0 console errors, 0 unnamed buttons |
| MCP probes | Raw HTTP client, 18 checks (`mcp-probe.mjs`) | Pass on both builds: 18 of 18. 37 tools (release), 39 (WIP) |
| Agent lifecycle | Host commands over CDP (`lifecycle.js`) | Structured: pass on both builds. Terminal: see B-03 |
| Real turn in the app | `turn.js`, haiku | Pass: answer "OK", turn completed, clean stop, nothing tracked afterwards |
| Startup and idle | Process timings, 30 s idle sample | See section 6 |

Ignored tests not run: real turns of Codex, OpenCode, Kilo, Cursor and Antigravity (they spend quota), the multi-agent delegation tests, the KEV router benchmark and the speech component.

## 4. Confirmed bugs

### B-01 · High · Cortex takes over the global status-line settings of Claude Code and Antigravity and never gives them back

- **Where:** `crates/cortex-infrastructure/src/usage/statusline_settings.rs` (`configure`), called at every Core start for `~/.claude/settings.json` and `~/.gemini/antigravity-cli/settings.json`. Nothing restores them: there is no shutdown path, and `apps/desktop/src-tauri/installer-hooks.nsh` has no uninstall step for them.
- **Reproduction:**
  1. Start Cortex with any data dir other than the usual one: a second workspace, `LOCALAPPDATA`, or a test that boots production.
  2. Read `statusLine.command` in `~/.claude/settings.json`.
  3. It now runs `<that data dir>\usage\claude_statusline_bridge.ps1`, and it stays so after Cortex exits.
- **Observed today:**
  - The command moved to each QA profile in turn (`r2-fresh`, then `r6`).
  - After a real-CLI test it pointed at `%TEMP%\.tmpOLrOZF\Cortex Data\usage\...`, a folder the test had already deleted.
  - Antigravity's setting followed the same path.
- **Impact:**
  - After an uninstall, a deleted workspace or a test run, every Claude Code session runs a status-line command that no longer exists.
  - With two workspaces, the one started first stops receiving limits, so its CLI usage page goes stale.
  - The person's own status line is kept only in the first data dir's `*-original.json`.
- **Fix direction:**
  - Restore the original on uninstall.
  - Let only the default workspace attach the bridge, or chain to the previous command.
  - Inject the settings path so tests never touch the real home folder.

### B-02 · High · A closed Cortex can stay alive without a window, and reopening it then fails silently

- **Where:** shutdown in `apps/desktop/src-tauri/src/main.rs` and the usage probe (`crates/cortex-infrastructure/src/usage/probe.rs`, ADR 0053). At start, the probe runs Claude Code or Antigravity in a hidden terminal for up to 60 + 120 s.
- **Evidence:**
  - **r3 (release):** at 22:56:50 the log shows a clean `window.close_requested … core.draining … core.stopped`. The process was still alive more than 100 s later: no window, 1 thread in `Executive` wait, with live children `claude.exe`, `conhost.exe` and `msedgewebview2.exe`. It exited only after the `claude.exe` child ended.
  - **r5 (release):** closed at 23:00:24, again with a clean drain logged, and still alive after 8 s. A relaunch at 23:00:45 on the same profile logged `core.ready`, then `window.unavailable`, then `core.stopped`, and exited. **No window and no message reached the user.**
- **Reproduction:**
  1. Use a profile whose usage snapshot is stale (any new profile).
  2. Start Cortex, wait until the UI shows, and close it within about 20 s.
  3. Start it again at once.
- **Impact:** the user closes and reopens Cortex, and nothing appears. This is likely the current form of the old F-02 "alive with no window" report (docs/QA_REPORT.md).
- **Fix direction:**
  - The drain must stop the probe sessions and every child before exit.
  - A second start must wait for the old instance or tell the user, never exit silently.

### B-03 · High (intermittent) · Stopping a terminal-mode agent can hang 25 s and leave it CRASHED

- **Where:** process stop in `crates/cortex-infrastructure/src/processes.rs` (`stop`: request exit, grace, `force_end`, `wait_exit(KILL_TIMEOUT)`).
- **Evidence (release, isolated):**
  - The first terminal start of Claude Code in a never-trusted project folder took 4.6 s; later starts took 0.43–0.5 s.
  - `stop_agent` then returned after 25 033 ms with `process.kill_failed`: "Process … (pid 21760) did not end when its tree was terminated".
  - The agent was left `CRASHED`. The process was gone later.
- **Frequency:** 1 of 9 terminal stops across both builds. The other 8 took 1.4–2.2 s and left nothing behind.
- **Impact:** a normal stop of the user's agent looks like a crash, and the stop command blocks for 25 s.
- **Not established:** the root cause. Candidates are the folder-trust prompt on a first start, and ConPTY teardown racing the Job Object.
- **Next step:** reproduce with the trust prompt showing (a new folder each time), capture the step log of `stop`, and never report CRASHED for a stop the user asked for.

### B-04 · High · A taken MCP port is reported as "MCP is turned off", with the wrong fix

- **Where:** the MCP page of the UI. The Core logs the right cause (`mcp.start_failed`, `mcp.bind_failed`, os error 10048).
- **Reproduction:**
  1. Have any program listen on `127.0.0.1:47821`. On this machine `DodaiosApp.exe` holds it today.
  2. Start Cortex with the default config (`mcp.enabled: true`, `port: 47821`).
  3. Open Extensions > MCP. It says "The MCP server is off … Turn it on in Cortex's config file", and the details show `mcp.enabled = true in config.json`.
- **Impact:** MCP features silently stop working: agent callbacks, the `cortex` peer command, the Orchestrator agent and OAuth clients. The guidance points at a setting that is already right. The default port is fixed, with no fallback. Two workspaces at once also collide on it.
- **Fix direction:**
  - Show `mcp.bind_failed` with the port and the owning process.
  - Offer to choose a free port (agents already receive `CORTEX_MCP_URL`).

### B-05 · Medium · After "Reset configuration", an activated user is asked to activate again and cannot

- **Reproduction:**
  1. Use an activated profile (`beta_access.json` present).
  2. Make `config.json` invalid, for example by removing `schema_version`.
  3. Start Cortex and choose **Reset configuration**.
  4. The "Activate Cortex" screen appears: `beta_access_token` reads `null`.
  5. Saving any code fails with `beta.not_saved`: "Cortex has no data directory to keep it in".
  6. A restart fixes it, because the code was never lost.
- **Impact:** a recovery path locks out an activated user, and nothing says that a restart would help.
- **Fix direction:** rebuild the whole state after the reset (including the beta store), or restart the app after a reset.

### B-06 · Medium · One corrupted record stops the whole Core, under a misleading headline

- **Reproduction:**
  1. Truncate `agents.json`, for example to `{"schema_version": 1, "agents": [ {"id": broken`.
  2. Start Cortex.
  3. The screen reads "Cortex Core could not start. A tool Cortex relies on did not respond." The details show `storage.corrupt_record … expected value at line 1 column 42` and suggest "Fix the record by hand or restore it from a backup".
- **Impact:** the headline blames an external tool. There is no reset or "move aside" choice (`config.json` has one), and no backup is kept. Writes are atomic, so this needs disk corruption or a hand edit.
- **Fix direction:** map `storage.corrupt_record` to its own headline, offer to move the file aside the way config does, and keep a last-good copy.

### B-07 · Medium · The real-CLI integration suite is red and touches the user's real environment

- The 7 failures are listed in section 3. In the app the same flows leave nothing tracked, so the tests and the product disagree. The cause is not established. The likely candidate is the start-up usage probe session, which the tests boot with production wiring.
- `the_start_asks_the_status_lines_for_a_snapshot` boots the production Core on the **real** `%LOCALAPPDATA%\Cortex`, and every real test rewrites the global status-line settings (B-01).
- **Impact:** the only end-to-end gate over real CLIs cannot catch regressions, and running it changes the developer's setup.

### Low

- **B-08:** a second start on the same data dir opens a window that says "Cortex is already running" instead of bringing the running window forward.
- **B-09:** Settings > Runtimes shows Cursor as "Installed — sign-in not verified" with Version and Executable "—", although `cursor-agent.cmd` is installed.
- **B-10:** the `cortex` CLI mixes the localized OS error text (Portuguese here) into its English messages.

## 5. Security and reliability findings

| ID | Severity | Finding | Evidence |
| --- | --- | --- | --- |
| S-01 | Medium | **The beta gate is enforced only on the client.** The host command `store_beta_access_token` stores any 43-character base64url string without asking the beta service. The server check runs only in the activation screen. Any user can open WebView2 DevTools by setting `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>`. | Release build: `invoke('store_beta_access_token', {token: 'A'×43})` was accepted, and after a restart the app opened on that code. No server-side data was reached. The feedback endpoint was not tested. |
| S-02 | Low | Supabase Auth: leaked password protection is off. The desktop app signs in only with OAuth PKCE (GitHub, Google), so this matters only if the email/password provider is enabled. | `get_advisors` security |
| S-03 | Info | The six `beta.*` tables have RLS on with no policies, so the anon and authenticated roles get nothing. Access goes through the edge function. This is the intended design. | `get_advisors` |
| S-04 | Low | `undici` (high advisory) through `jsdom` in the landing dev dependencies. Not shipped. | `npm ls undici` |
| S-05 | Info | A Google OAuth `client_secret_*.json` sits in the repo root. It is in `.gitignore` and was never committed (history checked). | `git check-ignore`, `git log --all` |
| S-06 | Info | Managed agents inherit the user's global Claude Code hooks and MCP servers. Here every agent started 3 `cmd`, 3 `conhost` and 4 `node` processes. The start-up probe also runs the person's hooks and spends quota whenever the snapshot is stale (ADR 0053, the user's choice of 2026-11-21). | Process tree while READY |
| S-07 | Info | Claude Code records every folder Cortex runs it in (the probe folders, project folders) in `~/.claude.json`. | `~/.claude.json` `projects` |
| R-01 | Risk | The React UI has no error boundary (no `componentDidCatch` or `getDerivedStateFromError` anywhere), so a render exception would blank the whole window until a restart. Not reproduced. | `grep` |
| R-02 | Risk | CI runs only on a version tag or by hand. There is no run on pull requests, and the real-CLI suite is never run in CI. | `.github/workflows` |
| R-03 | Reliability | After an unclean exit, orphan recovery held `core.ready` back for 8–15 s (`process.orphan_not_ended`, `process.orphan_terminated`). | r3 and r5 logs |

Positive results:

- **MCP (both builds):**
  - Requests without a token or with a wrong one get 401, with `resource_metadata`.
  - A foreign `Host` gets 403 (DNS rebinding blocked). A foreign or `null` `Origin` gets 403.
  - A body over 1 MiB gets 413.
  - Bad JSON gets -32700, an unknown method -32601, an unknown tool -32602, and a batch request -32600.
  - Arguments are validated.
  - 60 held slow sockets do not starve a real request (answered in 3 ms).
  - 50 parallel calls finish in 21 ms.
- **Host:**
  - The CSP is restrictive.
  - `open_download_url` opens only allow-listed prefixes.
  - `create_project` rejects missing folders and empty names.
  - A second instance is refused by the data-dir lock.
- **Error screens** carry a code, a cause and a reference id. Config reset keeps the old file as `config.json.invalid`.

## 6. UX and performance observations

| Measure | Release 1.5.0 | WIP debug |
| --- | --- | --- |
| Start to WebView page, warm | 0.67 s | 2.3 s |
| Start to usable UI, warm | 0.95 s (first start: 2.2 s) | 3.6 s |
| Start while cargo was compiling | up to 32.7 s to UI (CPU starved) | n/a |
| Host working set at start | 30–36 MB | 46 MB, 122 MB after 50 s |
| Idle host CPU over 30 s | n/a | 0 ms |
| WebView2 processes and working set | n/a | 6 processes, about 433 MB in total |
| Agent start, structured / terminal | 2.3–3.0 s / 0.43 s (4.6 s first time) | 2.0 s / 0.5 s |
| Agent stop, structured / terminal | 1.8–2.8 s / 1.6–2.2 s | 1.8 s / 1.4–1.8 s |
| MCP call latency | 1–3 ms | 1–3 ms |
| Window close to exit (normal case) | 56–304 ms | 79 ms |

- The UI is visually consistent between pages. The empty states guide the next step (Agents: "Three steps to your first result").
- The first-run tour opens as a modal over every page until it is skipped.
- Activation errors are specific, and the field is marked `aria-invalid`.
- No unnamed buttons on any page. Keyboard navigation and screen-reader checks were not run.
- The WIP sidebar (WIT-49) worked in the real window: groups expand, and every page opened with the right heading.
- The UI bundle is one 1.02 MB chunk. It loads from disk, so its size is not a problem for a desktop app.

## 7. Severity summary

| Severity | Findings |
| --- | --- |
| Critical | None |
| High | B-01, B-02, B-03 (intermittent), B-04 |
| Medium | B-05, B-06, B-07, S-01 |
| Low | B-08, B-09, B-10, S-02, S-04 |
| Info / risk | S-03, S-05, S-06, S-07, R-01, R-02, R-03 |

## 8. Recommended fixes, by priority

1. **B-02, exit and relaunch.**
   - Stop the usage-probe sessions, and wait for every child, inside the drain.
   - Give the process a hard exit deadline after `core.stopped`.
   - When the profile is still locked, the new instance waits or shows a message, and never exits silently.
2. **B-01, global status line.**
   - Write the bridge only from the default workspace, or chain to the existing command.
   - Restore the original on uninstall (NSIS hook).
   - Make the settings path injectable, so that tests and secondary workspaces never touch the home folder.
3. **B-04, MCP port.**
   - Show `mcp.bind_failed` accurately on the MCP page and in the Core status.
   - Offer a free port, or fall back automatically. Agents already get the URL through `CORTEX_MCP_URL`.
4. **B-03, terminal stop.**
   - Reproduce with the trust prompt, and log each step of `stop`.
   - Never turn a user-requested stop into CRASHED.
   - Treat `kill_failed` as an error with a remediation, not as a crash.
5. **B-07, test gate.**
   - Make the 9 real-CLI tests pass, or update them to the probe behavior.
   - Keep them off the real data dir and the global configs.
   - Add a pull-request CI job for UI typecheck, vitest and `cargo test --workspace`.
6. **S-01, beta gate.** Decide whether a client-side gate is acceptable for the beta. If it is not, verify the code in the host (or at least at each start, with an offline grace period).
7. **B-05 and B-06, recovery paths.** Rebuild the full state after a config reset. Give `storage.corrupt_record` its own headline and a "move aside and start" choice.
8. **R-01.** Add one top-level React error boundary with a reload action.
9. **The Low items** (B-08, B-09, B-10, S-02, S-04).

## 9. Regression risks

- **The working tree is not a release candidate.** It holds about 460 uncommitted changes from several streams: the single sidebar (WIT-49), Chats and voice, research-first planning (WIT-50), and runtime usage (WIT-40..46). This QA tested the tree as it stands. A commit split could leave a state that was never tested. The release 1.5.0 binary was built on 2026-11-23 and lacks the WIP sidebar and two MCP tools.
- **B-02 and B-03** touch process termination, which every runtime, the verification runner and the orchestrator depend on. Re-run `crates/cortex-bootstrap/tests/control.rs`, `kill_recovery.rs`, the `orphans` tests and the real-CLI suite after any change.
- **B-01** changes how limits reach the CLI usage page. Check the Claude Code and Antigravity limits afterwards, with one and with two workspaces.
- **B-04** changes the MCP address. That affects the `cortex` CLI, per-session `CORTEX_MCP_URL`, agent `.mcp.json` files and OAuth tunnels (`mcp.public_url`).
- **S-01:** a stricter gate can lock out real beta users who are offline or behind a proxy.
- **Timing-bound tests** (`control.rs` shutdown, the idle monitor) are known to flake under CPU load. Do not run clippy or builds beside them.

## 10. Overall QA assessment

The foundation is solid. There are large and passing unit and integration suites (3402 tests), architecture rules enforced by tests, a hardened local MCP endpoint, clear error screens, and agent lifecycles that behave correctly in the real window on both builds.

The weak points are at the edges where Cortex meets the machine:

- process exit;
- shared global configuration;
- port ownership;
- terminal teardown.

These are what a wider beta will hit first. Users close and reopen apps, run other software on common ports, and uninstall.

**Assessment: not ready to expand the beta yet.** Fix B-01, B-02 and B-04, and either fix B-03 or bound its impact (no CRASHED on a user stop). Then re-run this baseline: the scripts are listed below.

## Remediation, 2026-11-28

The findings above were fixed in the working tree on 2026-11-28. The fixes are uncommitted, on the same branch, beside the other work in progress.

| ID | Change | Verified |
| --- | --- | --- |
| B-01 | `statusline_settings::configure` no longer takes over a status line that runs another Cortex data directory's bridge while that bridge's script still exists. It logs `usage.bridge_owned_elsewhere` and runs no probe. A bridge whose script is gone is replaced, and its value is never stored as the person's own. The usage folder is the per-user one for every workspace of the desktop. A Core with no user home (tests) or pinned by `CORTEX_DATA_DIR` keeps its own and never touches the CLIs' settings. A workspace switch keeps the home of the Core it replaces (it used to drop it, and with it the skills of `~/.claude` and the limits). `cortex-desktop.exe --release-status-lines` gives the person's status lines back, and the NSIS pre-uninstall hook runs it. | Unit tests (live bridge left alone, dead bridge replaced, release). In the real app an isolated start logged `usage.bridge_owned_elsewhere` for both CLIs. The global settings were unchanged after the full Rust suite, the real-CLI suite and six isolated starts. |
| B-02 | The Core's drain stops the start-up probe sessions (`ProbeSessions`), and no probe starts after it. The process has a 5 s exit deadline after `core.stopped`. A closing window holds a per-session mutex until its process ends, and a new start waits up to 20 s for it, so its WebView2 opens. | Unit tests (probe registry, closing mutex). In the real app: close to `core.stopped` in about 21 ms; 3 of 3 immediate relaunches opened their window, with 0 `window.unavailable`. The probe-kill path itself was not run for real: an isolated profile never owns the bridge. |
| B-03 | After a forced end, `stop` waits for the main process to end, not for the whole teardown. When the main process is gone but its console or readers are still closing, the stop succeeds as `KILLED` after at most 2 s more, instead of `process.kill_failed` and a CRASHED agent. A teardown slower than 2 s is logged as `process.teardown_slow` with its timings. | 18 terminal stops in never-trusted folders (12 with the trust question on screen, 6 stopped 300 ms after the start; one of those took 8.5 s and was forced). All 18 ended STOPPED, with no failure and nothing left tracked. The original `kill_failed` did not recur. Partial cause: Claude Code does not exit on the console close early in its start, so the stop falls to the forced end. |
| B-04 | When `mcp.port` is in use, or in a range Windows reserves, the server takes the first free port of the next 9 and logs `mcp.port_fallback`. Agents follow through `CORTEX_MCP_URL`. `core_status` carries `mcp_notice`, and the MCP page shows it ("Not running" with the cause, or the move to another port). | Bootstrap tests (fallback; all ten ports taken). In the real app, with 47951 held, the server ran on 47952 and the page showed the notice. |
| B-05 | A Core that failed to start keeps the stores beside the workspace history (beta access, preferences, account), so Reset finds them. | Real app: activated profile, invalid config, Reset gave READY with the activation code still present. |
| B-06 | `storage.corrupt_record` has its own headline. The startup screen offers "Move the damaged file aside": it renames every top-level record that is not a JSON object to `<name>.json.corrupt` and starts the Core. | Bootstrap test. In the real app, a damaged `agents.json` showed the headline and the button, and one click gave READY with `agents.json.corrupt` kept. |
| B-07 | The production-wired tests boot with `start_isolated` (no user home), and the probe test runs on a temp data dir. The Claude Code terminal test answers the trust question first, so it checks the graceful close it means to check. | Real-CLI suite: 9 of 9 pass (baseline: 2 of 9). |
| B-08 | A second start on a data directory another Cortex runs brings that window forward and exits with code 0. | Real app: exited in 156 ms, and the first window became the foreground window. |
| B-09 | The Runtimes check of a runtime without `setup()` keeps the executable `health` found and the version the adapter knows. Cursor's `health` takes the version from its version folder until a start reads `--version`. | Real app: Cursor showed its version and `node.exe`. |
| — | Found while verifying B-09: Cursor's version picker chose the updater's leftover `<version>.previous` folder over the current version, because the name sorts after it. It now skips any folder whose commit part is not plain alphanumeric. | Unit test with a `.previous` folder. |
| B-10 | The `cortex` CLI words I/O errors in English with the OS code, for example "the connection was refused (os error 10061)". | Unit test. |
| S-01 | `store_beta_access_token` asks the beta service (`/beta/access`) itself before it keeps a code. A start never asks, so an offline beta user keeps working. | Unit test against a local stub. In the real app a made-up 43-character code got `beta.code_rejected`, and the real code stayed. |
| S-04 | `npm audit fix` in `apps/landing`: undici 8.12.1 to 8.14.0, with 0 vulnerabilities left. | `npm audit` |
| R-01 | A top-level `ErrorBoundary` replaces a page that throws with a message and a "Reload the window" button. | Vitest. |
| R-02 | New `.github/workflows/checks.yml` runs the UI type check, the UI tests, the UI build and `cargo test --workspace` on pull requests and on pushes to main. | Not run on GitHub yet. |
| R-03 | Orphan recovery ends the survivors in parallel, so a start waits at most one kill timeout instead of one per survivor. | Rust suite (`orphans`, `kill_recovery`). |

Not changed:

- **S-02:** "leaked password protection" is a Supabase Auth setting, which only the dashboard can change. Turn it on under Authentication, then Sign In / Providers, then Email.
- **S-03, S-05:** these are fine as they are.
- **S-06, S-07:** these follow from the person's choice of 2026-11-21 to run their own hooks (ADR 0053), and from how Claude Code records folders.
- **Not done:** the "last-good copy" of records suggested under B-06.

Test totals after the fixes:

- UI: 1182 of 1182 pass.
- Rust: 2150 pass, 0 fail, 28 ignored.
- Real-CLI tests: 9 of 9 pass.

To run the WIP build with a DevTools port: since WebView2 Runtime 158 (installed 2026-11-27), the `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` variable no longer reaches the app, because wry always sets the browser arguments itself. Build the copy with `TAURI_CONFIG` setting `app.windows[0].additionalBrowserArgs` to include `--remote-debugging-port=<port>`. Don't change `tauri.conf.json`.

## Incidents during this QA cycle

- **Status-line settings.** Each isolated QA instance, and the real-CLI tests, re-pointed `~/.claude/settings.json` and `~/.gemini/antigravity-cli/settings.json` (`statusLine.command`) at their own data dirs. That is B-01. At the end both were set back to the real Cortex bridge, `C:/Users/artur/AppData/Local/Cortex/usage/*_statusline_bridge.ps1`. That was their value before this session: the real `claude-statusline.json` was last refreshed by it on 2026-11-25. Only that line changed (checked by diff). Copies from before the restore are in the session scratchpad.
- **Real data dir.** Running `the_start_asks_the_status_lines_for_a_snapshot` (an ignored test) without reading it first booted the production Core on the real `%LOCALAPPDATA%\Cortex` for about 3 minutes. It rewrote `usage\claude-statusline-original.json`, `usage\antigravity-statusline-original.json` (both `{"command":null}`) and `usage\antigravity-statusline.json`. No other file there changed in that window.
- **Trust entries.** Claude Code added project entries for the QA scratch folders to `~/.claude.json`. They are harmless and were left as they are.

## Not covered

- The installer, uninstaller and upgrade path; code signing.
- Supabase and GitHub sign-in flows; OAuth for remote MCP clients.
- Real turns of Codex, OpenCode, Kilo, Cursor and Antigravity.
- Orchestration with real agents (Objective, DAG, verification, approvals, worktrees).
- Chats with agents; voice.
- Offline and proxy behavior (including the activation server check).
- High DPI and multi-monitor; keyboard-only and screen-reader use.
- Long-running soak (memory growth over hours); the landing SQL tests; the docs site.

## Reproduction kit

The scripts are in [docs/qa/kit/](kit/). Run them against an isolated profile only:

- `run.ps1`: isolated launch and start-up timings.
- `cdp.mjs`: `eval`, `evalfile`, `shot`, `pages`, `watch`.
- `mcp-probe.mjs`: the 18 MCP checks.
- `lifecycle.js`: agent lifecycle with process tracking.
- `term-cycle.ps1`: terminal start/stop cycles with the OS process tree.
- `term-trust.ps1`: terminal stops in folders Claude Code never trusted (B-03), with whether the trust question showed.
- `turn.js`: one real turn.
- `restore-statusline.mjs`: puts the status lines back on the real bridge.

Restore the status lines after any run (B-01).
