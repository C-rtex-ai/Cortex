# Cortex QA Report: Adversarial Exploration (Agent 3, Jinx)

| Field | Value |
|---|---|
| Target | Cortex desktop app (Tauri 2 + WebView2), dev build of the working tree |
| Commit and branch | `a97d95c` on `feat/s15-flow-control`, with the uncommitted working-tree changes present at the start of the run |
| Build | `npm run build` in `apps/desktop/ui`, then `cargo build -p cortex-desktop --target-dir target/e2e` (dev profile, finished in 34.7 s) |
| Date | 2026-10-29 |
| Tester | Agent 3, Adversarial QA Explorer. Report only: no source, configuration, dependency or existing test was changed |
| Environment | Windows 11, Node 24.20.0, WebView2 driven over CDP on 127.0.0.1:9247 |
| Test data | Isolated instance: its own `LOCALAPPDATA`, WebView2 profile and MCP port 47931. Agent projects only in a scratch folder |

---

## 1. Executive Summary

- **40 test cases** were run against a real, isolated instance through the real WebView2 window. **12 findings**: 0 Critical, 0 High, 2 Medium, 7 Low, 3 Informational.
- **No crash** occurred in any test. A forced kill of the app with three CLI agents running left **no orphan processes** (23 descendant processes, all gone). After relaunch all four agents were present with no duplicates, and the running ones were marked CRASHED with a cause.
- **Input validation is largely correct.** Empty, whitespace-only and zero-width names are rejected. Names with a text-direction override are rejected. Markup and SQL-like names are stored and shown as text; no script execution was observed.
- **Two Medium findings:**
  - **QA-001:** a terminal-mode agent is shown **READY** while Claude Code is still waiting at its folder-trust prompt, and the console input stays enabled.
  - **QA-002:** the **console transcript is empty after any restart**, forced or graceful, with no explanation.
- **Limits of this run:** model-dependent flows (orchestrator, tasks, approvals), runtime-missing and network-fault injection, CLI installers and sign-in flows were not run (section 10). The Playwright MCP tools were not available, so the skill's Playwright path was not used (section 2).

---

## 2. Exploration Methodology

1. **Skill and method.** The `qa-test` skill's adversary (Jinx) method was followed: input, interaction, navigation, state, visual and failure-injection categories. Its Playwright MCP driver was **not** used, because ToolSearch found no `mcp__playwright__*` tools in this session. The same categories were run manually over the Chrome DevTools Protocol (CDP) against the real WebView2 window, with real mouse and keyboard events from a small Node 24 client.
2. **Isolation.** The instance ran with its own `LOCALAPPDATA` (so its data directory and `workspaces.json` are separate from the user's), its own WebView2 user-data folder, CDP on port 9247, and a `config.json` with `schema_version` 1 and `mcp.port` 47931. Inherited `CLAUDE*`, `ANTHROPIC*`, `CORTEX*` and `WEBVIEW2*` variables were cleared before launch. A second `cortex-desktop` process (PID 13944, started from another agent's scratchpad) was running throughout; it was not touched.
3. **Discovery.** UI only. Source was read only after a finding, to name the component.
4. **Process checks.** Read-only process-tree queries against the instance PID, so counts include only processes under the instance, never other sessions' `claude.exe`.
5. **Model turns.** Six short Haiku turns were sent through the user's Claude login: replies to counts of 150, 300 and 800, two follow-up messages, and one "OK" reply. Start and stop cost no model turns.
6. **Deliberately not done.** No folder-trust prompt was accepted, because that writes to the user's `~/.claude.json`. No CLI installer was run. No real repository folder was used as an agent project.
7. **Side effects.** The instance wrote its config, logs and screenshots to the session scratchpad. The CLIs wrote their session files under the user's `~/.claude`, as Claude Code normally does. `git status` is identical before and after the run.

---

## 3. Areas Explored

| Area | What was done | Result |
|---|---|---|
| First run, Runtimes | Read CLI detection after launch | Claude Code 2.1.312 Ready; Codex executable found; OpenCode "Installed, sign-in not verified". PASS |
| Sidebar screens | Visited the 10 reachable screens | Headings and empty states correct. PASS |
| Placeholder items (Context, Resources, Events, Tools) | Clicked each | No navigation, no feedback. QA-009 |
| Agents | Create, validate, start, stop, restart, kill, search | Section 4 |
| New agent dialog | Open and close, field validation, duplicate submit | Section 4 |
| Tasks, Approvals | Empty states only | No task or approval flow exercised |
| Processes | Compared with the OS process tree | Matches. PASS |
| MCP | Read endpoint and status | `http://127.0.0.1:47931/mcp`, local only, 0 clients. Not exercised beyond display |
| Skills, Hooks, Behaviours | Empty states and copy | Copy inconsistency, QA-011 |
| Settings | Read account state; changed one notification switch | Change survived a forced kill. PASS |
| Orchestrator composer | Checked disabled state until setup | Not sent, because a send would call a model |

---

## 4. Stress and Edge Cases

Result key: PASS = behaved as expected. Bug or Info refer to the findings in sections 5 to 9.

| ID | Test | Result |
|---|---|---|
| T-01 | Launch with a hand-edited `config.json` that has no `schema_version` | Info, QA-010 |
| T-02 | First-run CLI detection | PASS |
| T-03 | Visit the 10 reachable screens | PASS |
| T-04 | Click the 4 placeholder items | Bug, QA-009 |
| T-05 | Settings: account state and toggles | PASS |
| T-06 | 10 rapid open and Escape cycles on New agent | PASS: never more than one dialog open, none left open |
| T-07 | Name empty | PASS: "Name is required." |
| T-08 | Name of whitespace only | PASS: "Name is required." |
| T-09 | Name of 1,000 characters | Bug, QA-006 and QA-007 |
| T-10 | Name with RTL override, emoji, CJK and a combining accent | PASS: rejected with a text-direction message (raw code shown, QA-006) |
| T-11 | Name `<img src=x onerror=...>` | PASS: stored and rendered as text; no execution |
| T-12 | Name with SQL-like text and `{{7*7}}` | PASS: stored and rendered as text |
| T-13 | Name of zero-width characters only | PASS: "must contain at least one visible character" |
| T-14 | Double-click Create agent | PASS: 4 to 5 agents, one created |
| T-15 | Search box with 300+ characters and markup | PASS: "No agents match the filter." |
| T-16 | Refresh the page while an agent is STARTING | Info, QA-012: the agent reaches READY; the panel resets |
| T-17 | Viewport 320 by 640 | Bug, QA-008 |
| T-18 | Viewport 1920 by 1080 | PASS: no overflow |
| T-19 | Double-click Send on a short reply | PASS: one reply |
| T-20 | Start from CREATED | PASS: terminal READY in about 1 s; structured READY in 2 to 4 s |
| T-21 | Two quick Start clicks while READY | PASS: Start disabled; one CLI process |
| T-22 | Stop from READY | PASS: STOPPED in 0.4 s; CLI process gone |
| T-23 | Stop clicked twice within 200 ms | PASS: no error |
| T-24 | Stop while STOPPED | PASS: Stop disabled |
| T-25 | Start, then Stop 200 ms later | Bug, QA-005: STOPPED after 5.3 s and after 4.3 s |
| T-26 | Restart from READY | PASS: READY in about 1.2 s |
| T-27 | Kill the CLI process from outside while READY | PASS: CRASHED within 0.4 s; Start re-enabled |
| T-28 | Start a terminal-mode agent in an untrusted folder | Bug, QA-001 |
| T-29 | Start a structured agent | PASS: READY (structured mode has no terminal prompt) |
| T-30 | Request a 150-number list | Bug, QA-003: header reads READY during the reply |
| T-31 | Request an 800-number list, sampled every 0.5 s | Bug, QA-003: READY in every sample; reply appears as one block |
| T-32 | Send a message while a reply is running | Bug, QA-004 |
| T-33 | Restart during a streaming reply (300 numbers) | PASS with note: the reply continued during STOPPING (about 5 s); CLI PID changed (18036 to 15696); READY after about 8 s. The console has no interrupt control |
| T-34 | Select another agent while one is STARTING | PASS: the started agent reached READY |
| T-35 | Forced kill of the app with 3 agents READY | PASS: all 23 descendant processes gone; none orphaned |
| T-36 | Relaunch after the forced kill | PASS: 4 agents, no duplicates; running ones CRASHED with a cause (raw code, QA-006) |
| T-37 | Relaunch: settings change saved before the kill | PASS: value kept |
| T-38 | Processes screen after relaunch | PASS: 0 processes, matching the OS |
| T-39 | Console transcript after forced kill and relaunch | Bug, QA-002 |
| T-40 | Graceful close with a READY agent, then relaunch | PASS for shutdown (exit in 1 s, CLI gone, agents STOPPED on relaunch). Bug, QA-002: transcript empty |

---

## 5. Confirmed Bugs

Ordered by severity.

### QA-001: Terminal-mode agent shows READY while Claude Code waits at the folder-trust prompt

- **Severity:** Medium
- **Affected feature:** Agent lifecycle in terminal interaction mode; agent card and console
- **Exact reproduction steps:**
  1. In the New agent dialog, set Interaction to Terminal, Runtime to Claude Code, and the project folder to an empty folder that Claude Code has never trusted.
  2. Create the agent, select it, open the Console tab, and press Start.
  3. Wait until the state reads READY (about 1 s).
  4. Read the card's terminal and the console input.
- **Expected:** READY only when the agent can accept instructions. While the trust prompt is open, the agent should say it is waiting for the user, and the input should be disabled or explain that typed text goes to the terminal.
- **Actual:** The state is READY. Start is disabled; Stop and Restart are enabled. The terminal shows "review what's in this folder first … > No, exit / Yes, I trust this folder / Enter to confirm · Esc to cancel". The console input stays enabled ("Type into … terminal"), and Send becomes enabled once text is typed. Typed text goes into the prompt, whose preselected choice is "No, exit". I did not send text, so that last point is inferred from the prompt, not observed.
- **Reproducibility:** 2 of 2 starts of the terminal agent in the untrusted folder (probe10, probe20).
- **Evidence:** `shots\11-probe-terminal-after-restart.png`. probe20 output: "1. Probe terminal while READY: trust prompt visible".
- **Relevant component:** `crates/cortex-application/src/terminal.rs`. Its test `a_terminal_agent_is_ready_on_its_first_bytes_and_its_terminal_is_served_without_a_second_process` (lines 339 to 392) shows that an agent becomes READY on its first output bytes. Console copy: `apps/desktop/ui/src/components/AgentConsole.tsx:15`.
- **Suggested investigation:** Separate "process started" from "ready for input" for terminal agents. Detect the trust prompt, or keep the agent out of READY until the CLI shows its own input prompt. Disable the console input until then.

### QA-002: Console transcript is empty after any app restart

- **Severity:** Medium
- **Affected feature:** Agent console history; recovery after restart
- **Exact reproduction steps:**
  1. Start a Structured agent on the Haiku model and send "Count from 1 to 800, one number per line, and write nothing else." Wait for the reply.
  2. Close the app: either kill the process, or close the window gracefully.
  3. Relaunch with the same data directory. Select the agent and open the Console.
  4. Press Start and wait for READY.
- **Expected:** The earlier replies are shown, or the console says that history is not kept across restarts.
- **Actual:** After relaunch the console shows "Start the agent to see its output." After Start (READY) it shows about 10 UI lines and none of the earlier replies. The reply that contained the test marker is absent. After the forced-kill restart, a reply referred to a count finished before the restart, so the runtime session may still hold context that the UI does not show (probe14).
- **Reproducibility:** 2 of 2 restart events. Forced kill: checked twice (probe18, probe20). Graceful close: checked once (after-graceful run).
- **Evidence:** `shots\19-qa-haiku-after-relaunch.png` and `shots\24-after-graceful-relaunch.png`. probe18 output: "marker occurrences in qa-haiku console: 0 | panel length 248". Graceful check: "MARKER occurrences=0".
- **Relevant component:** `apps/desktop/ui/src/state/useAgentOutput.ts` (output is read from the live session), `apps/desktop/src-tauri/src/commands.rs` (`agent_output`; test `an_agent_without_a_session_has_no_output`, lines 1980 to 1995), and `apps/desktop/ui/src/components/AgentConsole.tsx:103` (empty-state text).
- **Suggested investigation:** Persist a bounded transcript per agent and reload it on Start, or label the restart boundary ("history before the restart is not kept"). Make the empty-state text match what is actually kept.

### QA-003: No in-progress state during a direct reply; the agent stays READY for the whole reply

- **Severity:** Low
- **Affected feature:** Agent status (header and card) during a Structured reply
- **Exact reproduction steps:**
  1. Start a Structured agent and wait for READY.
  2. Send "Count from 1 to 800, one number per line, and write nothing else."
  3. Sample the header and the card state every 0.5 s.
- **Expected:** A working state or progress indicator while the reply is generated. READY should mean "ready for a new message".
- **Actual:** READY in every sample for about 12 s. The reply appeared as one block when it finished: the transcript changed once at 8.9 s and again at 12.4 s, for the follow-up. Send was not blocked during the reply.
- **Reproducibility:** Full sampling of one 800-number reply (probe15). READY also seen in the header during the 150-number reply at +4.4 s (probe13) and during the 300-number reply (probe14).
- **Evidence:** probe15 output (sampled lines). `shots\16-haiku-long-turn-with-mid-message.png`.
- **Relevant component:** `apps/desktop/ui/src/state/useAgentOutput.ts:9-11` treats READY as a producing state, so output is polled every 500 ms (`POLL_INTERVAL_MS`, line 6). BUSY is used for Task execution (ADR 0011; comment at `crates/cortex-mcp/src/tools.rs:1414-1444`). The test `the_turn_ends_a_runtime_reports_are_published_and_the_agent_stays_ready` (`crates/cortex-application/src/runtime/tests.rs:953-976`) confirms READY after turns.
- **Suggested investigation:** Show a working indicator for direct replies, or a distinct sub-state. Stream partial text if the runtime supports it. Document that READY means "can accept input". The single-block behavior probably comes from the runtime's message granularity; this was not verified.

### QA-004: A message sent during a running reply is not acknowledged and is not echoed until the reply ends

- **Severity:** Low
- **Affected feature:** Console composer while the agent is busy
- **Exact reproduction steps:** While the 800-number reply from QA-003 runs, type "MARKER-mid-turn-message" and press Send at about +2.5 s. Check the transcript at +0 s and +1.5 s, and again when the reply ends.
- **Expected:** The message appears as pending or queued, in order. The composer gives visible feedback (for example it keeps the text, or shows a queued marker).
- **Actual:** The composer clears at once. There is no queued indicator. The message is not in the transcript 1.5 s later. The agent answers after the running reply finishes: "I got your message, 'MARKER-mid-turn-message'".
- **Reproducibility:** 2 of 2 (probe14 with a 300-number reply; probe15 with an 800-number reply).
- **Evidence:** probe15 output: "right after: state=READY echoed=false" and "1.5 s later … echoed=false". The reply came at +12.4 s.
- **Relevant component:** the composer in `apps/desktop/ui/src/components/AgentConsole.tsx`. The runtime's queueing path was not located.
- **Suggested investigation:** Show queued messages as pending in the transcript. Alternatively, refuse Send while a reply is running, with a message, and keep the text in the composer.

### QA-005: Stop during STARTING takes 4 to 5 s to reach STOPPED

- **Severity:** Low
- **Affected feature:** Agent lifecycle (Stop while starting)
- **Exact reproduction steps:** Select an agent, press Start, wait 200 ms, and press Stop. Time the change to STOPPED.
- **Expected:** The start is cancelled and STOPPED is reached promptly, close to the 0.4 s that Stop from READY takes.
- **Actual:** STOPPING appears at about 0.4 s, and STOPPED arrives after 5.3 s (probe9, scenario D) and after 4.3 s (probe19, scenario C).
- **Reproducibility:** 2 of 2 measured runs.
- **Evidence:** probe9 output: "[D] +0.4s … STOPPING" and "[D] +5.3s … STOPPED". probe19 output: "C1. Stop 200 ms after Start: STOPPED reached=true in 4.3 s".
- **Relevant component:** `crates/cortex-domain/src/session.rs:1716-1746` (a stop during the opening cancels it and waits for its owner). The error text "stopped while it was starting" is at `crates/cortex-application/src/runtime.rs:908-916`.
- **Suggested investigation:** Likely cause, not confirmed: the stop waits for the start's handshake to finish. Cancel the process being opened directly, or show "Stopping…" with a capped wait.

### QA-006: Internal error codes are shown to the user

- **Severity:** Low
- **Affected feature:** New agent dialog validation; crashed agent cards
- **Exact reproduction steps:** (a) In the New agent dialog, enter a name of 1,000 characters, or one with a text-direction control character, and submit. (b) Force-kill the app while an agent is READY, then relaunch.
- **Expected:** Human-readable messages. Codes and correlation IDs stay in logs or behind a "Details" disclosure.
- **Actual:** (a) The dialog shows the message, followed by `validation.invalid_name` and `correlation 01a18a19-…`. (b) Crashed cards show "Cortex ended while the agent was READY and its runtime process did not survive", with `recovery.cortex_restart` in monospace below it.
- **Reproducibility:** 100%. Every rejected name showed its code (probe6). All 3 crashed cards showed the recovery code.
- **Evidence:** probe6 output, and `shots\19-qa-haiku-after-relaunch.png`.
- **Relevant component:** `crates/cortex-domain/src/name.rs:20-37` (`validation.invalid_name`) and `crates/cortex-application/src/recovery.rs:95` (`recovery.cortex_restart`). The dialog and card renderers in `apps/desktop/ui/src/components/` were not located.
- **Suggested investigation:** Render only the human message. Move correlation IDs behind a "Details" disclosure.

### QA-007: The Name field accepts any length; the 64-character limit is enforced only on submit

- **Severity:** Low
- **Affected feature:** New agent dialog, Name field
- **Exact reproduction steps:** New agent, then Name, then type 1,000 "A" characters, then Create agent.
- **Expected:** The field limits or warns at 64 characters, with a counter.
- **Actual:** All 1,000 characters are accepted into the field. The error appears only after submit: "display_name must have at most 64 characters".
- **Reproducibility:** 1 of 1 (deterministic).
- **Evidence:** probe6 output: "1000 characters: … display_name must have at most 64 characters".
- **Relevant component:** the dialog field (not located). The server rule is in `crates/cortex-domain/src/name.rs:20-37`.
- **Suggested investigation:** Apply the same rule in the input: maxLength 64, a counter, and the same visible-character and direction-control checks.

### QA-008: At 320 px wide the agent content is pushed off-screen and cannot be reached

- **Severity:** Low
- **Affected feature:** Desktop shell layout at narrow widths
- **Exact reproduction steps:** Open the app and set the viewport to 320 by 640 with CDP device metrics. The real window has no minimum size: `apps/desktop/src-tauri/tauri.conf.json` sets none, and no `set_min_size` call appears in the indexed source.
- **Expected:** The layout collapses (for example the sidebar becomes a narrow rail and the panels stack), or the window refuses to shrink below a minimum width.
- **Actual:** The sidebar fills almost the whole width. The agent area and the right-hand console are off-screen. 33 elements sit beyond the viewport edge, and there is no horizontal scroll (document scroll width = 320).
- **Reproducibility:** 1 of 1. This is an emulated viewport; a real window resize was not performed.
- **Evidence:** `shots\21-viewport-320px.png`. probe21 output: "320 px: {"inner":320,"scroll":320,"overflowing":33}".
- **Relevant component:** `apps/desktop/ui/src/components/Shell.tsx` (layout; not inspected in detail).
- **Suggested investigation:** Set a minimum window size in `tauri.conf.json`, and add a narrow layout for the sidebar and the side panel.

### QA-009: Placeholder navigation items accept clicks and give no feedback

- **Severity:** Low
- **Affected feature:** Sidebar items Context, Resources, Events and Tools
- **Exact reproduction steps:** Click any of the four items.
- **Expected:** A disabled item does not take clicks, or it explains on click why it is unavailable.
- **Actual:** Each item has `aria-disabled="true"` and `title="Not available yet"`. It is not `disabled`, so clicks are accepted. Nothing changes on screen. The tooltip appears only on hover.
- **Reproducibility:** 4 of 4 items.
- **Evidence:** probe3 output. `shots\03-dimmed-items-before-skip.png`.
- **Relevant component:** `apps/desktop/ui/src/notAvailable.ts:2` (`NOT_AVAILABLE`). Sidebar tests at `apps/desktop/ui/src/test/sidebar.test.tsx:205` and `:276` assert the title.
- **Suggested investigation:** Use the `disabled` attribute, or show the reason on click. Hide the items if they are not planned for this release.

---

## 6. Intermittent Bugs

No intermittent bug was seen in this session. The 4 to 5 s Stop latency (QA-005) reproduced in both measured runs, so it is consistent rather than intermittent. The memory's windowless-hang issue (F-02) was not tested, and its trigger was not reproduced here.

---

## 7. UI and Interaction Problems

### QA-011: The Behaviours screen names a different file from its title

- **Severity:** Informational
- **Affected feature:** Behaviours empty state
- **Exact reproduction steps:** Open Behaviours with no rules.
- **Expected:** The copy uses the screen's name, or explains the file it refers to.
- **Actual:** "No behaviours. Add them to …\local\Cortex\behaviors.json". The screen and the navigation say "Behaviours".
- **Reproducibility:** 1 of 1.
- **Evidence:** probe2 output (screen text).
- **Relevant component:** screen copy (not located).
- **Suggested investigation:** Use one name in the copy, or keep the technical file name with a short note.

### QA-012: A page refresh resets the console panel to the Orchestrator and drops the selected agent

- **Severity:** Informational
- **Affected feature:** UI state across page reloads
- **Exact reproduction steps:** Select an agent, open its Console, press Start, and 0.3 s later reload the page (`Page.reload`). Wait 6 s.
- **Expected:** The selected agent and tab persist, or the reset is documented.
- **Actual:** The right panel shows the Orchestrator ("No instructions yet"). The agent continued normally: it reached READY and its CLI process survived. The Agents screen shows the correct state.
- **Reproducibility:** 1 of 1.
- **Evidence:** probe21 output ("after reload +6 s"). Post-check: "qa-structured => READY".
- **Relevant component:** UI selection state (not located).
- **Suggested investigation:** Keep the selected agent and tab in UI state across reloads.

---

## 8. State Management and Concurrency Problems

Checked and passing:

- Two quick Start clicks while READY: one CLI process, Start disabled (T-21).
- Stop clicked twice, and Stop while STOPPED: no error, no extra process (T-23, T-24).
- Duplicate Create: one agent created (T-14). Duplicate Send: one reply (T-19).
- Selecting another agent while one was STARTING did not disturb the starting agent (T-34).
- Restart during a streaming reply: a new CLI process and READY again (T-33).

Findings in this area: QA-001 (READY versus ready-for-input), QA-003 (no in-progress state), QA-004 (message sent while busy), QA-005 (Stop during start).

---

## 9. Crash and Recovery Findings

### QA-010: A partial config.json blocks start-up, and there is no in-app reset

- **Severity:** Informational
- **Affected feature:** Configuration loading at start-up
- **Exact reproduction steps:** Write `{"mcp": {"port": 47931}}` to `config.json` in the data directory (no `schema_version`), then launch.
- **Expected:** Either defaults for missing keys, or a clear error with a remedy.
- **Actual:** "Cortex Core could not start. Invalid configuration in …\config.json: … has schema_version none, but this version of Cortex reads schema_version 1. Correct …, or delete it so that Cortex recreates it with default values." The message gives a remedy, but the window has no reset action.
- **Reproducibility:** 1 of 1.
- **Evidence:** `shots\00-invalid-config-screen.png`.
- **Relevant component:** configuration loading in `crates/cortex-bootstrap` (not inspected).
- **Suggested investigation:** Add a "Reset configuration" action to the error screen.

Recovery checks that passed:

- Forced kill with three READY agents (T-35): all 23 descendant processes gone, including the CLI and the `cmd` and `node` wrappers that the user's global MCP configuration starts under each agent. No orphan remained.
- Relaunch (T-36): 4 agents, no duplicates. Running agents are CRASHED with a cause. The message is clear; the raw code is covered by QA-006.
- A settings change saved before the kill survived the relaunch (T-37).
- The Processes screen after relaunch showed 0 processes, matching the OS (T-38).
- A graceful close with a READY agent (T-40) exited in 1 s with the CLI gone. Agents were STOPPED on relaunch, not CRASHED.
- Transcript loss after both restart types: QA-002.

---

## 10. Untested Areas

- **Orchestrator send, Tasks, Approvals:** these need model turns and permission prompts. Only the empty states were seen.
- **Folder-trust acceptance:** it would write to the user's `~/.claude.json`. It was not accepted, so the effect of typing into the prompt was not observed.
- **Runtime unavailable** (CLI missing or renamed): needs changes to the user's CLI install or PATH. Not run.
- **Network disconnection and API failures:** no safe way to inject them without affecting the host. Not run.
- **Interrupt of a long-running Task:** the cancel path exists (see `cancel_task` in the orchestration tests), but no Task was started. Not run.
- **CLI install ("Install selected") and sign-in flows:** these make system-wide changes and involve external accounts. Not run.
- **Skills, Hooks, Behaviours and MCP beyond their empty states:** these need files added to the data directory or an external MCP client. Not run.
- **Several real turns at once:** only one agent produced a reply at a time.
- **Zoom at 50% and 200%:** CDP cannot set WebView2 browser zoom, and CSS zoom would not be representative.
- **320 px on a real window:** emulated only.
- **Playwright MCP path of the `qa-test` skill:** the tools were not available in this session.
- **The other agent's instance (PID 13944) and its data:** not inspected and not touched.

---

## 11. Recommendations

No fixes were applied. In priority order:

1. **QA-001 (Medium):** Define READY for terminal agents as "ready for input". Detect or display the trust prompt. Disable the console input until the agent is ready for input.
2. **QA-002 (Medium):** Persist a bounded transcript per agent, or state clearly that history is not kept after a restart. Align the empty-state text with that choice.
3. **QA-005 (Low):** Make Stop during STARTING cancel the opening directly. Target: under 1 s.
4. **QA-003 and QA-004 (Low):** Show a working indicator during direct replies, and show queued messages as pending.
5. **QA-006 and QA-007 (Low):** Show human messages only. Enforce the 64-character limit in the input.
6. **QA-008 (Low):** Set a minimum window size, and add a narrow layout.
7. **QA-009 (Low):** Use disabled semantics for placeholder items, and explain on click.
8. **QA-010, QA-011, QA-012 (Informational):** Add a reset action to the configuration error screen. Make the copy consistent. Keep the selected agent and tab across reloads.
9. **Retest after fixes:** repeat T-25, T-28, T-30 to T-32, T-39 and T-40 with the same steps.
10. **Extend coverage** in a disposable profile: a Task flow with approvals, runtime-missing and network-fault injection, and interrupting a long-running Task.

---

## 12. Evidence Index

Evidence folder (not in the repository):
`C:\Users\artur\AppData\Local\Temp\claude\C--Users-artur--claude-spares-spare-o6a8rN\7862bc86-34c2-4921-b46d-c36c485a32b2\scratchpad\qa-agent3\`

- `shots\`: screenshots named in the entries above (for example `00-invalid-config-screen.png`, `11-probe-terminal-after-restart.png`, `19-qa-haiku-after-relaunch.png`, `21-viewport-320px.png`, `24-after-graceful-relaunch.png`).
- `probe1.mjs` to `probe22.mjs`, `after-graceful.mjs`, `snapshot.mjs`, `cdp.mjs`, `descendants.ps1`: the scripts behind each result. Their console outputs are quoted in the entries.
- `qa-git-status-before.txt` and `qa-git-status-now.txt`: identical snapshots of `git status`.
