# Cortex — Functional Quality Assessment (QUALITY)

Agent 1 · Quality Engineer · Playwright-driven, real application
Assessment window: 2026-10-29, 20:47–21:27 (local, UTC-3). Application code was not modified.

---

## 1. Executive Summary

Cortex was exercised as a real user would drive it: the native Tauri window (WebView2) was opened from an isolated build, driven through the Playwright CLI attached over CDP, and its behaviour was checked against the Core state (`list_agents`, `runtime_setup`, `get_settings`, `get_preferences`), the process table, the OS process tree and the Core log.

| Measure | Result |
|---|---|
| Scenario checks executed | **71** (dedicated, individually checked; some are combined in a single script) |
| PASS / FAIL / BLOCKED | **55 / 7 / 9** |
| Findings | **19** |
| Severity (findings) | Critical 0 · High 0 · Medium 3 confirmed + 2 suspected · Low 8 · Informational 6 |
| Model turns sent | 4 (Claude Haiku, short replies). No Codex, OpenCode, Sonnet or Opus turns |

**What works well.** The core lifecycle is solid. Creating, validating, starting, stopping, restarting and removing agents behave as the Core describes. A clean close ends the runtime processes. A runtime killed from outside is reported as `CRASHED` with its reason, and restart recovers it. A forced kill of the whole app is recovered on the next start (`recovery.completed`, `agents_crashed: 1`). Configuration errors name the file or the field, and give a remedy. The per-process limit refuses a second start with a clear message. The default model is validated in the Core (`settings.invalid`). No console errors or warnings appeared in the desktop window during the run.

**What does not.** The status a user sees does not describe what the agent is doing:

- **QUAL-001 (Medium).** A Console turn never moves the agent to `BUSY` or shows a phase. The state stayed `READY` for the whole ~3 s turn in every sample.
- **QUAL-002 (Medium).** Because the state stays `READY`, the composer stays enabled during a turn, and a second instruction is accepted silently and run after the first.
- **QUAL-003 (Medium).** A missing KEV router checkout is reported as "O nome do diretório é inválido. (os error 267)", a raw Portuguese OS message that also points at the wrong cause.

Other issues are feedback and polish: silent saves, a model that cannot be changed after creation, empty memory column, raw technical wording in startup errors, and idle polling of the output API (~3 requests/s per READY agent).

**Not verifiable here.** Reasoning effort does not exist in Cortex (no control, DTO, core field, config key or doc). Task execution, KEV answers, automatic routing and the fallback path were not run, because they need model turns and a KEV checkout that is not available on this machine.

**Recommendation.** Fix QUAL-001 and QUAL-002 before users rely on the Console for multi-agent supervision. They share a root cause (no `BUSY` for direct turns). Then fix QUAL-003 and add the scenarios in section 10 to a repeatable E2E run.

---

## 2. Testing Environment

| Item | Value |
|---|---|
| Host | Windows 11 Pro 10.0.26300 · PowerShell 5.1 · Git Bash |
| Repository | `C:\Users\artur\Projects\Cortex` · branch `feat/s15-flow-control` · HEAD `a97d95c` with uncommitted changes that were already present at the start of the session |
| Application | Cortex `v0.2.0` (`cortex-desktop.exe`) built from the working tree at 20:47: `npm run build` in `apps/desktop/ui` (tsc + vite) and `cargo build -p cortex-desktop --target-dir target/e2e` (3 min 02 s). The exe was copied to the scratch folder before running |
| Frontend stack | React 19.3 · Vite 8.3.2 · `@tauri-apps/api` 2.11 · xterm 6 |
| Shell / WebView | Tauri 2 · WebView2 (Edge `156.0.4314.50`) |
| Runtimes on the machine | Claude Code `2.1.312` (Ready) · Codex `0.162.1` (Ready) · OpenCode `2.1.4` (Installed, sign-in not verified) |
| Automation | Playwright CLI `0.1.22` (`attach --cdp=http://127.0.0.1:9241`, `run-code --filename`, `eval`, `screenshot`, `console`, `requests`). Core state read through `window.__TAURI_INTERNALS__.invoke`. Node `v24.20.0`. The Playwright MCP server was unavailable (CONNECT_TIMEOUT), so the CLI was used |
| Browser-only route | Vite dev server on `127.0.0.1:5191` (no Tauri backend), opened in Edge through the Playwright CLI |
| Isolation | `CORTEX_DATA_DIR` per run · `WEBVIEW2_USER_DATA_FOLDER` per run · private CDP port `9241` · `CLAUDE*`, `ANTHROPIC*`, `CORTEX*` variables removed from the app process · agents work only in scratch folders (`projects\alpha|beta|gamma|delta|epsilon`) |
| Not touched | The user's own Cortex (`target\debug`, `%LOCALAPPDATA%\Cortex`, port 47821 was free at start), `~/.claude.json` (no folder trusted), Windows startup settings, production or Supabase services, any sign-in or account |
| Other agents | No process started by another agent was stopped. Each run used its own data dir, WebView2 profile and CDP port |
| Evidence folder | `C:\Users\artur\AppData\Local\Temp\claude\C--Users-artur-Projects-Cortex\6846cdde-717f-4578-a695-b6cc7815ffc1\scratchpad\quality\` (scripts, screenshots, snapshots, the Core log of each run, result files). It is outside `Test-docs/`, which holds only the three reports |
| Runs | `run1` (main), `run4` and `run5` (fresh first-run timing), `invalid\malformed`, `invalid\unknown`, `invalid\range`, `invalid\relative` (startup configuration errors), `browser-mode` (Vite) |

**Cost controls.** One Haiku turn to a structured agent returned `PONG`. Two more to the same agent (`ONE`, `TWO`) tested double-send, and one to a second agent (`ECHO`) tested concurrency. No Codex or OpenCode turn was sent because those providers may be paid or quota-limited. Terminal-mode trust prompts were not answered, so Claude's global configuration was not changed.

---

## 3. Application Features Tested

- Startup: fresh start, first-run CLI setup ("Skip for now"), restart, window close, forced kill and recovery, invalid `config.json` (malformed, unknown key, out-of-range value, relative runtime path), missing backend (browser-only route).
- Runtimes: detection of Claude Code, Codex and OpenCode and their sign-in hints.
- Agents: New agent dialog (fields, validation, runtime choice, interaction mode, model), Edit (interaction), Start, Stop, Restart, Remove (inline confirmation), Console (instruction, output, Send), crash handling, process limit.
- Projects: creation of a project from the dialog; relative and absolute path validation.
- Multi-agent: simultaneous starts and turns, output isolation, console switching, stop-all.
- Processes screen (PID, owner, command, memory).
- Model routing: Automatic Decisions, Default Model, router status (none, unavailable), per-process model argument.
- Settings: Automatic Decisions, Default Model, card size, default workspace, diagnostics. Notifications, launch-at-sign-in and logs folder were not toggled.
- Navigation and empty states of all ten main screens.
- Accessibility: static name checks, keyboard (Escape, Tab trap), narrow window.

**Not exercised:** Tasks and the orchestrator (objectives, proposals, approvals, pause/resume/cancel/reassign), the approvals flow, MCP authorization, workspace switch, skills/hooks/behaviours content, Resources and Events screens (disabled in the sidebar), terminal typing.

---

## 4. Test Scenarios and Results

Status key: **PASS** expected behaviour observed · **FAIL** behaviour does not meet the expectation (finding ID given) · **BLOCKED** not executed or not verifiable here (reason given).

### 4.1 Application startup (SU)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| SU-01 | Fresh start with an empty data dir | **PASS** | Core ready 0.19 s after start; `config.json` written from defaults (`created_with_defaults`); first-run CLI setup shown; CDP answering at +1.4 s (`run1-first-screen.png`) |
| SU-02 | CLI detection on first run | **PASS** | Claude Code Ready 2.1.312; Codex Ready 0.162.1; OpenCode "Installed — sign-in not verified" with `opencode auth login` and a Copy button. See QUAL-019 for the sign-in flag |
| SU-03 | Initial loading of CLI rows (timed) | **PASS** | Fresh runs `run5`: rows resolved at 1.7 s, 2.7 s and 3.7 s. One earlier first launch stayed "Checking…" for ≥ 40 s, not reproduced (QUAL-012) |
| SU-04 | "Skip for now" persists the first-run decision | **PASS** | `setup.json` written; relaunch opens Agents, not the setup screen |
| SU-05 | Restart with the same data dir | **PASS** | 4 agents restored with their models and interaction modes; settings restored (Automatic Decisions on, Default Model haiku); all agents `STOPPED` after a clean close |
| SU-06 | Restart keeps card size and notification preferences | **BLOCKED** | Under `CORTEX_DATA_DIR` the Settings screen says the preferences last only until Cortex closes. After restart the card size was 320×300 (default). Behaviour matches the on-screen text; persistence needs an unpinned run (QUAL-018) |
| SU-07 | Close the window while two runtimes are Ready | **PASS** | Log order: `window.close_requested` → `core.stopped` (1.3 s later) → `mcp.stopped`. Process exit about 4 s after the Close control; both `claude.exe` runtimes ended with it; no leftover runtime process |
| SU-08 | Malformed `config.json` (truncated) | **PASS** | "Cortex Core could not start" with the file, the parser reason and a remedy. Wording issues in QUAL-008 |
| SU-09 | Unknown key in `config.json` | **PASS** | Error names `resorces` and lists the valid keys |
| SU-10 | Out-of-range value (`max_active_processes: 99`) | **PASS** | Error names the field, the allowed range 1–32 and the value found |
| SU-11 | Relative runtime executable path | **PASS** | Error: "must be an absolute path", with the field name |
| SU-12 | Forced kill of Cortex while an agent is Ready, then start | **PASS** | Runtime child ended with the app (job object). Next start: `recovery.completed` with `agents_crashed: 1`, `process_records_dropped: 1`; agent `CRASHED` with `recovery.cortex_restart` |
| SU-13 | No backend (UI served by Vite, no Tauri) | **PASS** | Shows "Cortex Core could not start" instead of a blank page. Raw error text and console noise in QUAL-009 |

### 4.2 Agent management (AG)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| AG-01 | New agent dialog shows its fields | **PASS** | Name, Project name, Folder path, Runtime (Claude Code, Codex, OpenCode), Interaction (Structured, Terminal), Model (Default, sonnet, opus, haiku), Cancel, Create agent |
| AG-02 | Empty submit | **PASS** | "Name is required.", "Project name is required.", "Folder path is required."; dialog stays open |
| AG-03 | Relative folder path | **PASS** | Refused with `project.invalid_root`: "is not an absolute path" |
| AG-04 | Create a Claude Code agent (Structured, haiku, new project) | **PASS** | Card `CREATED`; Core `config.model = haiku`; dialog closed in 0.2 s |
| AG-05 | Create Codex, OpenCode and Claude (Terminal) agents, each with a new project | **PASS** | All three created as requested |
| AG-06 | The chosen model reaches the runtime process | **PASS** | `claude.exe … --model haiku`; the Processes screen shows the same command line |
| AG-07 | Configure reasoning effort | **BLOCKED** | No such setting exists in the UI, the DTOs, the Core, `config.json` or the docs (QUAL-014) |
| AG-08 | Change the model of an existing agent | **FAIL** | The Edit dialog offers Name (read-only) and Interaction only (QUAL-004) |
| AG-09 | Change interaction of a stopped agent (Terminal → Structured) | **PASS** | Saved; Core `interaction = structured` |
| AG-10 | Start a Claude structured agent | **PASS** | `STARTING` at 0.24 s; `READY` at 1.9–3.4 s over four starts |
| AG-11 | Start Codex, OpenCode and Claude (Terminal) together | **PASS** | All `READY` within 1.5–4.1 s. Codex and terminal readiness raise QUAL-010 and QUAL-011 |
| AG-12 | Send an instruction and get the output | **PASS** | Structured Haiku agent answered `PONG` after ~3.2 s; output appeared in the Console; composer cleared |
| AG-13 | Monitor execution during a turn | **FAIL** | State stayed `READY` through every sample (250 ms) of the ~3 s turn; card phase and progress stayed "—" (QUAL-001) |
| AG-14 | Stop a ready agent | **PASS** | `READY → STOPPING` at 0.2 s → `STOPPED` at 1.7 s; process gone |
| AG-15 | Restart a stopped agent | **PASS** | `STOPPED → STARTING → READY` in ~3.0 s; new PID |
| AG-16 | Runtime killed from outside | **PASS** | `CRASHED` with `runtime.exited_unexpectedly` and the message in the Console alert; Restart → `READY` in 2.2 s and the failure cleared |
| AG-17 | Remove a stopped agent | **PASS** | Inline "Remove agent? Cancel / Confirm remove"; removed; `agents.json` updated |
| AG-18 | Remove a running agent | **PASS** | Button disabled with the reason "Stop the agent to remove it." |
| AG-19 | Terminal agent shows its input state | **BLOCKED** | Card shows Claude's folder-trust prompt ("Enter to confirm · Esc to cancel") while the state is `READY`. Input was not sent, so the consequence was not observed; trust not accepted (QUAL-010) |
| AG-20 | Start past the process limit (`max_active_processes: 1`) | **PASS** | Refused: "1 of 1 runtime processes are already active…", `resource.limit_reached`; state unchanged |

### 4.3 Multi-agent orchestration (MA)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| MA-01 | Start three agents back to back from their consoles | **PASS** | All `READY`; states independent (Codex 2.5 s, OpenCode 4.1 s, Claude 1.5 s) |
| MA-02 | Two Claude agents answering at the same time | **PASS** | Alpha output `PONG, ONE, TWO`; Epsilon output `ECHO`; no cross-talk (`concurrency-result.txt`) |
| MA-03 | Second instruction while a turn is running | **FAIL** | Accepted with no message; Send stayed enabled; processed after the first turn (QUAL-002) |
| MA-04 | Switch consoles between agents | **PASS** | Console header, output and composer context follow the selected card |
| MA-05 | Stop all agents from their consoles | **PASS** | Stopped in 0.24–0.48 s each; no leftover process |
| MA-06 | Status stays correct while two turns run | **FAIL** | Both agents stayed `READY` for the full ~9 s sampling window (QUAL-001) |

### 4.4 Model routing (MR)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| MR-01 | Automatic Decisions on | **PASS** | Core `automatic_decisions: true`; `settings.json` written; still on after restart |
| MR-02 | Default Model set to haiku | **PASS** | Saved; still haiku after restart |
| MR-03 | No router configured | **PASS** | "Router none · not configured — No model router is configured in config.json." |
| MR-04 | Router configured with a missing KEV checkout | **PASS** (state) | State `unavailable` shown correctly. The reason text is wrong and not localised (QUAL-003) |
| MR-05 | Unsupported default model sent to the Core | **PASS** | `settings.invalid`: "not one the runtimes offer (sonnet, opus, haiku)"; stored model unchanged |
| MR-06 | Selected model equals the model executed | **PASS** | Same check as AG-06 |
| MR-07 | Automatic decision for a Task (router answer, reasons) | **BLOCKED** | Needs a Task (model turns) and a working KEV checkout. Not run |
| MR-08 | KEV-4B answers a question | **BLOCKED** | No KEV checkout or `uv` on this machine. The product docs cite roughly 40 s per question on this CPU |
| MR-09 | Fallback to the Default Model when the router cannot decide | **BLOCKED** | Same as MR-07. The fallback copy in Settings was read but not exercised |

### 4.5 Settings (ST)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| ST-01 | Open Settings | **PASS** | Sections: My Account, Automatic Decisions, Appearance, Agent card size, Notifications, Startup, Default workspace folder, Diagnostics |
| ST-02 | Change Automatic Decisions and Default Model | **PASS** | Saved in the Core and on disk |
| ST-03 | Card width outside the range (100; allowed 280–800) | **PASS** (validation) | Save stays disabled; nothing stored. The lack of a message is QUAL-005 |
| ST-04 | Valid card size (360 × 420) | **PASS** | Stored in the Core; persistence across restart is in SU-06 |
| ST-05 | Default workspace: relative path | **PASS** | "The default workspace must be an absolute path" |
| ST-06 | Default workspace: non-empty folder that is not a Cortex workspace | **PASS** | "…projects\alpha is not empty and is not a Cortex workspace" with Dismiss and Choose |
| ST-07 | Default workspace: absolute path that does not exist | **FAIL** | Accepted and stored with no notice (QUAL-006) |
| ST-08 | Clear the default workspace | **PASS** | Stored as null |
| ST-09 | Launch Cortex at Windows sign-in | **BLOCKED** | Not toggled: it changes the Windows startup entry, which is outside this assessment |
| ST-10 | Open logs folder | **BLOCKED** | Not clicked: it opens Explorer on the user's desktop |
| ST-11 | Notification toggles | **BLOCKED** | Not toggled; they are visible and unchanged |
| ST-12 | Settings persist across restart | **PASS** | Automatic Decisions and Default Model restored after SU-05 relaunch |

### 4.6 Navigation, states and UX (UX)

| ID | Scenario | Result | Evidence / note |
|---|---|---|---|
| UX-01 | Visit all ten main screens | **PASS** | Agents, Tasks, Approvals, Processes, Runtimes, MCP, Skills, Hooks, Behaviours, Settings; no console errors or warnings |
| UX-02 | Empty states | **PASS** | Each screen explains its empty state. Skills, Hooks and Behaviours name the file to add |
| UX-03 | Orchestrator composer with a project present | **PASS** | Composer enabled, Send disabled until there is text, context "project Alpha". With no project the composer and "New conversation" are disabled and the reason is not shown |
| UX-04 | Disabled controls explain why | **PASS** | Tooltips such as "Cannot start an agent that is READY" and "Stop the agent to edit it." Exception: "Pause" on every card, "Not available yet" (QUAL-015) |
| UX-05 | Processes screen content (PID, PPID, owner, command) | **PASS** | PID 4360, owner "Alpha Structured (7f19bf62)", kind runtime |
| UX-06 | Processes "Memory" column | **FAIL** | Shows "—" for a live runtime; PowerShell measured ~236 MB working set for that process (QUAL-007) |
| UX-07 | Static accessibility scan on ten screens | **PASS** | 0 visible buttons without an accessible name; 0 unlabelled fields (`a11y-result.txt`) |
| UX-08 | Escape closes the New agent dialog and returns focus | **PASS** | Dialog closed; focus back on the "New agent" button |
| UX-09 | Tab stays inside the dialog | **PASS** | 12 Tab presses, all inside the dialog |
| UX-10 | Narrow window (760 px) | **PASS** | No horizontal overflow on Agents. Other screens not checked at this width |
| UX-11 | Feedback after saving Settings | **FAIL** | Saves and toggles give no confirmation (QUAL-005) |

**Totals:** 71 checks · PASS 55 · FAIL 7 · BLOCKED 9.

---

## 5. Confirmed Functional Defects

Severity uses the scale in the brief. "Confidence" is how sure the finding rests on evidence.

### QUAL-001 · Medium · Agent status does not show execution during Console turns
- **Feature:** Monitoring execution; status updates (AG-13, MA-06)
- **Steps:** (1) Create and start a structured Claude agent with model haiku. (2) Select it, open the Console, type "Reply with exactly the single word PONG and nothing else.", press Send. (3) Poll `list_agents` every 250 ms and read the card's phase.
- **Expected:** `BUSY` (or a visible "working" phase) from Send until the reply is complete. The composer shows that the agent is busy.
- **Actual:** `READY` in every sample, including the ~3.2 s until the output appeared. Card phase "—" and progress "—" throughout. The composer cleared and Send stayed enabled.
- **Evidence:** `send-agent-a.js` result (timeline at 40 ms, 300 ms, 3218 ms: all `READY`); `concurrency-result.txt` (`stateSeries` `READY` for two turns); `run1-agents-grid.png`.
- **Component / source:** `apps/desktop/ui/src/agentActions.ts:19-29` (`canSend` is `READY` only, so Send stays on); `apps/desktop/ui/src/components/AgentCard.tsx` (phase line). Core: `crates/cortex-application/src/runtime.rs:144-192` (Console send path). In the code, `BUSY` is exercised for Task execution (`crates/cortex-application/src/orchestration/tests.rs:237,244`), not for direct turns. Root cause not confirmed by reading the full send path.
- **Confidence:** High (observed in four turns). Root cause: medium.

### QUAL-002 · Medium · A second instruction to a busy agent is accepted silently
- **Feature:** Concurrent operations; sending instructions (MA-03)
- **Steps:** (1) Start Alpha (Claude, haiku). (2) Send "Reply with exactly the word ONE." (3) Within ~0.2 s type "Reply with exactly the word TWO." and press Send.
- **Expected:** The second instruction is refused, or clearly queued with a visible message. Send is disabled while the turn runs.
- **Actual:** No alert. Composer cleared. Send remained enabled. The output lines are `PONG, ONE, TWO`, so TWO was processed after ONE with no feedback.
- **Evidence:** `concurrency-result.txt` (`sendEnabledWhileFirstTurnRuns: true`, `afterSecondSend.alerts: []`, Alpha output lines seq 1 `ONE`, seq 2 `TWO`).
- **Component / source:** Same root cause as QUAL-001 (state stays `READY`, so `canSend` stays true). For comparison, the OpenCode adapter refuses an input during a turn with `runtime.turn_in_progress` (`crates/cortex-runtime-opencode/src/tests.rs:1607-1619`).
- **Confidence:** High.

### QUAL-003 · Medium · Router "unavailable" reason is a raw Portuguese OS error and names the wrong cause
- **Feature:** KEV integration; error messages (MR-04)
- **Steps:** (1) Add to `config.json`: `"router": { "kev_dir": "C:\\QA\\no-such-kev-checkout", "timeout_ms": 15000 }`. (2) Start Cortex. (3) Open Settings.
- **Expected:** The reason states that the KEV checkout folder does not exist, shows the configured path and says how to fix it.
- **Actual:** `Router KEV-4B · unavailable — kev.serve could not be launched: O nome do diretório é inválido. (os error 267)`. The text is Windows' own message in Portuguese. "The directory name is invalid" misdirects the user, because the folder is missing.
- **Evidence:** `run1-settings-router.png`; Settings text read through `document.body`.
- **Component / source:** `crates/cortex-infrastructure/src/router.rs:105-137` (launch) and `:320-328` (unavailable reason) pass the OS text through; `apps/desktop/ui/src/components/SettingsView.tsx:133-136` shows it.
- **Confidence:** High.

### QUAL-004 · Low · The model of an existing agent cannot be changed
- **Feature:** Configuring models (AG-08)
- **Steps:** (1) Create an agent with model haiku. (2) Stop it. (3) Card → Stats → Edit.
- **Expected:** Either the model can be edited, or the product states that it is fixed at creation.
- **Actual:** The Edit dialog shows Name (read-only) and Interaction (Structured / Terminal) only. The model is stored in `config.model` and cannot be reached from the UI.
- **Evidence:** Dialog controls read through the DOM; `EditAgentDialog` renders only those fields.
- **Component / source:** `apps/desktop/ui/src/components/EditAgentDialog.tsx:19-106`.
- **Confidence:** High.

### QUAL-005 · Low · Settings give no feedback
- **Feature:** Settings validation and saving (ST-03, UX-11)
- **Steps:** (1) Settings → Agent card size → type 100 in Width. (2) Save stays disabled. (3) Enter 360 and 420, then Save. (4) Toggle Automatic Decisions.
- **Expected:** An inline reason for the out-of-range value (the hint already says "Widths from 280 to 800"), and a short confirmation after a save.
- **Actual:** No message for 100; Save disabled with no reason. Saves and toggles change the value silently.
- **Evidence:** `settings-result.txt` (`invalidWidthSaveEnabled: false`, `notices: []`).
- **Component / source:** `apps/desktop/ui/src/components/SettingsView.tsx` (card-size Save logic and the save helpers).
- **Confidence:** High.

### QUAL-006 · Low · Default workspace accepts a path that does not exist
- **Feature:** Settings (ST-07)
- **Steps:** (1) Settings → Default workspace folder → type `C:\QA\does-not-exist\nowhere` → Save.
- **Expected:** Refusal, or a warning that the folder does not exist, or explicit text that it will be created at the next start.
- **Actual:** Saved as the default workspace with no notice. The same field refuses a relative path and a non-empty folder that is not a workspace, so the absence check is the gap. The effect at the next start was not observed, because `CORTEX_DATA_DIR` pins the workspace.
- **Evidence:** `settings-result.txt` (`missingFolder.prefs: "<set>"`); `get_preferences` returned `C:\QA\does-not-exist\nowhere`. Cleared afterwards.
- **Component / source:** `apps/desktop/ui/src/components/SettingsView.tsx` (`saveWorkspace`); Core validation of `default_workspace` (not traced in detail).
- **Confidence:** High for acceptance; medium for impact.

### QUAL-007 · Low · Processes "Memory" column is always "—"
- **Feature:** Processes screen (UX-06)
- **Steps:** (1) Start a Claude agent. (2) Open Processes.
- **Expected:** A memory value for the runtime process.
- **Actual:** "—". PowerShell measured the same process at ~236 MB working set.
- **Evidence:** Processes screen text (`1 process | … | 4360 | 8028 | claude.exe … | Alpha Structured | runtime | 21:23:26 | —`); `Get-Process` working set.
- **Component / source:** Processes screen (component not traced).
- **Confidence:** High.

### QUAL-008 · Low · Startup configuration errors show internal wording and suggest deleting the file
- **Feature:** Missing or invalid configuration (SU-08 to SU-11)
- **Steps:** Write a truncated `config.json` and start Cortex.
- **Expected:** A short cause and a fix that keeps the user's other settings.
- **Actual:** "Invalid configuration in <path>: <path> is not a valid record: EOF while parsing an object at line 7 column 0". The path appears twice. Other messages use parser wording ("unknown field `resorces`, expected one of…"). The remedy says "or delete it so that Cortex recreates it with default values", which would discard the user's settings.
- **Evidence:** `invalid-malformed-config.png`, `invalid-unknown-field.png`, `invalid-out-of-range.png`, `invalid-relative-executable.png`.
- **Component / source:** `crates/cortex-infrastructure/src/config.rs:531-557` (`invalid()`), `:310-468` (`validate()`), `deny_unknown_fields` at `:174` and `:207`.
- **Confidence:** High.

### QUAL-009 · Low · Browser-only run shows a raw JavaScript error and console noise
- **Feature:** Initialization error handling (SU-13); browser preview route only
- **Steps:** Run `npm run dev` in `apps/desktop/ui` and open `http://127.0.0.1:5191/` in a browser.
- **Expected:** A short message that Cortex must be opened as the desktop app.
- **Actual:** "Cortex Core could not start — Cannot read properties of undefined (reading 'invoke')", code `ipc.failed`. Console: two errors "reading the window frame failed TypeError … (reading 'metadata')" from `getCurrentWindow`, and a 404 for `favicon.ico`.
- **Evidence:** `browser-mode-startup.png`, `browser-mode-snapshot.yml`, console messages (`[ERROR] Cortex window: reading the window frame failed …`).
- **Component / source:** `apps/desktop/ui/src/api/tauriClient.ts:125` (`isFrameless` → `getCurrentWindow`), `apps/desktop/ui/src/state/DesktopWindowProvider.tsx:35`, `apps/desktop/ui/src/App.tsx:31-66` (`useCoreGate`, failed state).
- **Confidence:** High.

### QUAL-010 · Medium (suspected, unconfirmed) · Terminal agent is READY while Claude waits at its folder-trust prompt
- **Feature:** Starting a terminal-mode agent; status accuracy (AG-19, AG-11)
- **Steps:** (1) Create a Claude agent in Terminal mode in a folder that Claude has not trusted. (2) Start it. (3) Read the card and `runtime_setup`/`list_agents`.
- **Expected:** `READY` only when Claude accepts input.
- **Actual:** `READY` (Core and card) while the terminal shows "Claude Code'll be able to read, edit, and execute files here … No, exit · Yes, I trust this folder · Enter to confirm · Esc to cancel".
- **Not verified:** Whether text typed into the Console would be consumed by the prompt. Input was not sent, and the prompt was not answered, so `~/.claude.json` stayed unchanged.
- **Evidence:** `list_agents` state; terminal text from `.xterm-rows`.
- **Component / source:** Not traced. Start to READY for terminal agents in `crates/cortex-runtime-claude-code/src/lib.rs`; terminal card `apps/desktop/ui/src/components/AgentCard.tsx`.
- **Confidence:** Medium (state observed; consequence not observed).

### QUAL-011 · Medium (suspected, unconfirmed) · Codex agent is READY without a process owned by Cortex
- **Feature:** Starting a Codex agent; Processes accuracy (AG-11, MA-01)
- **Steps:** (1) Create a Codex agent (Structured) and start it. (2) Read `list_agents`, `list_processes`, and the process tree under the Cortex PID.
- **Expected:** A tracked runtime process, or a clear note that the runtime lives outside Cortex.
- **Actual:** `READY`. `list_processes` lists no entry for it, and the process tree under Cortex has no `codex.exe`. A `codex-windows-sandbox-service.exe` (parent `services.exe`, started 13:10 today) was already running and was not started by this run.
- **Not verified:** Whether the Codex adapter attaches to that service and whether instructions would reach it. No instruction was sent, to avoid affecting that session.
- **Evidence:** `list_processes` output (owners: Alpha, Gamma, Delta); process tree listing.
- **Component / source:** Not traced; Codex adapter `crates/cortex-runtime-codex/src/lib.rs`.
- **Confidence:** Medium that the state and the process list disagree; low on the cause.

### QUAL-012 · Low (intermittent) · Runtime rows stayed "Checking…" for ≥ 40 s on one first launch
- **Feature:** Initial loading (SU-03)
- **Steps:** Launch Cortex with a new data dir and attach the Playwright CLI about 10 s later. Watch the Runtimes rows.
- **Expected:** The rows show the result within a few seconds of the Core finishing its check.
- **Actual (once):** Rows still "Checking…" at 20:49:17 and 20:49:42, and "Ready" at 20:50:15. The Core had recorded `checked_at` 20:49:11 for all three CLIs.
- **Not reproduced:** Two fresh launches (attach at +2.6 s and +7 s): all rows resolved within 3.7 s.
- **Evidence:** `run1` UI reads at 20:49:17 and 20:49:42; `run5` timeline in `firstrun-run5.txt`.
- **Component / source:** Not traced; `apps/desktop/ui/src/state/RuntimeSetupProvider.tsx`.
- **Confidence:** Medium (single observation).

### QUAL-013 · Low · Idle agents are polled for output about three times per second
- **Feature:** Performance (see section 8)
- **Steps:** Keep one agent Ready (others Stopped). Count `ipc.localhost/agent_output` requests over 12 s with `playwright-cli requests`.
- **Expected:** No output polling while the agent is idle.
- **Actual:** 38 requests in 12 s (about 190 per minute). `isProducingOutput` counts `READY` as producing, so the console and the card poll.
- **Component / source:** `apps/desktop/ui/src/state/useAgentOutput.ts:6` (`POLL_INTERVAL_MS = 500`), `:9-11` (`READY` included), `apps/desktop/ui/src/components/MiniTerminal.tsx:19`, `AgentConsole.tsx:33`.
- **Confidence:** High.

---

## 6. UX and Usability Issues

| ID | Severity | Finding | Where | Evidence |
|---|---|---|---|---|
| QUAL-014 | Informational | Reasoning effort is absent from the product. The QA brief expects it. No control, DTO field, core setting, config key or doc. The only "effort" hits in the code are "best effort" comments | Add Agent dialog; `crates/cortex-domain/src/redaction.rs` (comment); `docs/adr/*` ("melhor esforço") | `graft_find_all` for "effort" in `crates/` and `apps/desktop/` |
| QUAL-015 | Informational | Placeholder controls look live. "Pause" is disabled on every card with "Not available yet". Sidebar items Context, Resources, Events and Tools are inert | Agent card; sidebar | DOM read of card buttons and sidebar |
| QUAL-016 | Informational | Naming mismatch: the screen is "Behaviours" but the empty state points to `behaviors.json` | Behaviours screen | Empty-state text |
| QUAL-017 | Informational | The Processes screen shows full runtime command lines. The command seen here had no secret, but the security review should confirm that no token ever reaches an argument | Processes screen | Command text |
| QUAL-018 | Informational | Preferences (card size, notifications, default workspace) are not persisted while `CORTEX_DATA_DIR` pins the workspace. The Settings screen says so | Settings → Diagnostics note | SU-06 |
| QUAL-019 | Informational | Sign-in flag inconsistency. Claude Code and Codex report `sign_in_required: true` but show only "Ready". OpenCode shows a sign-in hint. Intended? | Runtimes rows; `runtime_setup` DTO | `runtime_setup` output |

Other UX observations (no finding raised):
- The first-run Orchestrator composer and "New conversation" are disabled with no explanation of why (until a project exists).
- Clear inline confirmation for Remove, and tooltips on disabled actions, are good patterns.
- Escape and focus return work for the dialog; Tab stays trapped.

---

## 7. Console and Runtime Errors

**Desktop window (Tauri):** 0 errors and 0 warnings at each check: after the full screen sweep, after dialogs and settings changes, and after the concurrency runs.

**Browser-only route (Vite):** 3 errors on load: two "reading the window frame failed" (`getCurrentWindow`, `tauriClient.ts:125`) and one 404 for `favicon.ico`. An informational React DevTools message is also present (QUAL-009).

**Cortex log (`run1\data\logs\cortex.log`, plus `run4` and `run5`):** no `error`-level entries. The three `warn` entries in `run1` are expected user-input refusals, logged as `api.command_failed`: `project.invalid_root` (relative folder path), `resource.limit_reached` (process limit) and `settings.invalid` (unsupported model). They are correct, but a user mistake is logged as a command failure. Other notable entries:
- `runtime.health_changed` (unknown → available) for each runtime at start.
- `recovery.completed` with `agents_crashed`, `orphans_terminated`, `process_records_dropped` after a forced kill.
- `window.close_requested` → `core.stopped` → `mcp.stopped` on a clean close.
- `mcp.started` on `127.0.0.1:47821`.
- The configuration-error runs (`invalid\*`) created no log directory: the failure happens before logging starts, and the error is shown only in the window.

**IPC:** the requests inspected returned `200` (`requests` list; 255 `agent_output` calls in the session). No unexpected failed command appeared in the desktop window.

---

## 8. Performance Observations

Single-run observations with about ±0.5 s of tool-call latency. Not a benchmark.

| Measure | Observed |
|---|---|
| Core start (`core.starting` → `core.ready`) | 0.19 s |
| Window / CDP reachable after launch | 1.4 s |
| CLI rows resolved on a fresh first run | 1.7–3.7 s |
| Structured agent start to READY | Claude 1.9–3.4 s · Codex 2.5 s · OpenCode 4.1 s · Claude terminal 0.5 s (waiting at trust prompt) |
| Structured turn (haiku, one-word reply) | ~3.0–3.2 s |
| Stop to STOPPED | 0.24–1.7 s |
| Restart to READY (after stop) | ~3.0 s |
| Window close to process exit (two Ready runtimes) | ~4 s |
| Memory (idle, one Ready Claude agent) | Cortex 40.7 MB working set; WebView2 6 processes 407 MB; `claude.exe` 236 MB |
| Idle IPC polling | 38 `agent_output` calls per 12 s with one Ready agent (QUAL-013) |

---

## 9. Test Coverage and Untested Areas

**Not executed**
- Tasks and the orchestrator: objectives, proposals, Task execution, approval queue, pause, resume, cancel, reassign (model turns needed).
- Automatic routing per Task, router answer, fallback, KEV-4B real answers (MR-07 to MR-09).
- Reasoning effort (not implemented, QUAL-014).
- Terminal interaction: typing, trust acceptance, `/exit` behaviour.
- Codex and OpenCode turns (paid or quota-limited providers possible).
- MCP connect and authorization requests (the "Connect" control on the MCP screen).
- Workspace switch dialog; default workspace with an existing Cortex workspace; unpinned persistence of preferences.
- Launch at Windows sign-in; Open logs folder; notification toggles.
- Skills, Hooks and Behaviours with real content; Resources and Events screens (disabled).
- Existing unit suite (`vitest`) not re-run; it is covered by the developers' own tests.

**Limitations of this assessment**
- Accessibility: static name checks and keyboard checks only. No screen reader test, no contrast measurement.
- Responsiveness: one width (760 px) on one screen. No DPI scaling tests.
- Performance: single runs, short sessions, no soak test.
- Installer (NSIS) and update flow not tested.
- Only Windows 11 with WebView2 was tested.
- Some root causes (QUAL-007, QUAL-010, QUAL-011, QUAL-012) are described from observed behaviour; the code path was not traced to the end.

---

## 10. Recommendations

Priority order:

1. **Make Console turns visible to the state machine (QUAL-001, QUAL-002).** Move the agent to `BUSY` while a direct turn is in flight, disable Send while `BUSY`, and show a message when a second instruction arrives. Decide and document whether instructions queue. Add a repeatable test: send, sample state, expect `BUSY` then `READY`; send twice, expect refusal or an explicit queue.
2. **Map the router's OS errors to product messages (QUAL-003).** Check that `kev_dir` exists before launching and say "KEV checkout not found at <path>". Keep the OS text only in the log.
3. **Verify readiness for terminal and Codex agents (QUAL-010, QUAL-011).** Send one instruction to a terminal agent on a trusted folder. Confirm what Codex attaches to. Report "waiting for input" or "external runtime" explicitly if that is the design.
4. **Settings feedback (QUAL-005, QUAL-006).** Inline range messages, a short confirmation after saves, and an existence check (or explicit "will be created") for the default workspace.
5. **Allow model changes after creation, or state that it is fixed (QUAL-004).**
6. **Fill the Processes memory column, or hide it (QUAL-007).**
7. **Rewrite startup configuration errors for users (QUAL-008).** Single path, no parser internals, and a remedy that does not delete the file.
8. **Friendly browser-only message and quiet window-frame errors when no Tauri host is present (QUAL-009).**
9. **Poll output only while an agent is `BUSY` or `STOPPING`, or move output to events (QUAL-013).**
10. **Decide on reasoning effort (QUAL-014).** Implement it or remove it from the expected scope.
11. **Remove or label placeholder controls (QUAL-015)** and the naming mismatch (QUAL-016).
12. **Keep this suite as a regression harness.** The scenarios that passed without model turns are cheap and valuable: first-run setup, config errors, start/stop/restart, crash recovery, resource limit, settings validation, and clean shutdown. Add a Task run with one Haiku turn and the router unconfigured, so the Default Model fallback is exercised. Add a KEV checkout run on a machine with the CPU budget for it. Add an unpinned persistence run for preferences.

---

## Evidence index (scratch folder, not part of Test-docs)

Folder: `C:\Users\artur\AppData\Local\Temp\claude\C--Users-artur-Projects-Cortex\6846cdde-717f-4578-a695-b6cc7815ffc1\scratchpad\quality\`

- Screenshots: `run1-first-screen.png`, `run1-agents-grid.png`, `run1-settings-router.png`, `run1-after-crash-recovery.png`, `browser-mode-startup.png`, `invalid-malformed-config.png`, `invalid-unknown-field.png`, `invalid-out-of-range.png`, `invalid-relative-executable.png`
- Results: `concurrency-result.txt`, `settings-result.txt`, `a11y-result.txt`, `firstrun-run5.txt`, `run1-first-screen.yml`, `browser-mode-snapshot.yml`
- Logs: `run1\data\logs\cortex.log`, `run4\data\logs\cortex.log`, `run5\data\logs\cortex.log` (no logs for `invalid\*`)
- Scripts: `send-agent-a.js`, `start-agent.js`, `stop-restart-agent.js`, `wait-for-crash.js`, `concurrency.js`, `settings-tests.js`, `add-agent-validation.js`, `a11y-scan.js`, `keyboard-responsive.js`, `runtimes-latency.js`, `firstrun-latency.js` and others

Isolated tokens written by the test instances (`mcp.json`) were deleted after the run.
