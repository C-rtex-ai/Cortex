# Cortex QA report

Date: 2026-10-17. Branch: `feat/windows-installer-agent-setup`. Scope: the desktop app (UI, Tauri host, Core) and the MCP server, starting from the first defect the user reported: "I can't remove an agent card, it stays there forever".

## Executive summary

- **The reported defect is real and is fixed.** Agent cards had no way to be removed. The Core already had `remove_agent` (with the live-session guard), but no Tauri command or UI control reached it. The docs described removal as absent (ADR 0004, "Sem Remove"; user guide), while `Planning/Plan.md` lists removing agents as a capability. The card now has a Remove action with a two-step confirmation, enabled in the same states as the Core's rule (`CREATED`, `STOPPED`, `FAILED`, `CRASHED`).
- **The fix is verified at three levels:** UI and Rust regression tests, a mutation check that shows the new tests are sensitive, and a real-app run in an isolated data directory. In that run the agent was removed through the card, the Core agreed, and the removal survived an app restart.
- **One new finding stays open (F-02, P2).** A native window close (`CloseMainWindow`, which sends WM_CLOSE) left one app instance running with no window for more than 60 seconds, and its shutdown never logged. Three later native closes and one in-app close exited cleanly. The root cause is not established.
- **Verdict: READY WITH CONDITIONS** (see the final recommendation).

## Environment and coverage

- OS: Windows 11 Pro 10.0.26300. Node v24.20.0, npm 11.19.0, TypeScript 7.0.2, Vitest 5.0.3, Vite 8.3.2, rustc / cargo 1.98.1 (edition 2024).
- Git: the working tree had many uncommitted changes that are not part of this QA (landing, commercial, skills, and others). They were left untouched. The fix's files had no prior uncommitted changes: the diff of each file contains only the QA edits.
- No clean baseline run was done before the change. Stashing the user's uncommitted work to get one was out of scope. Every suite below ran on the final tree, and every failure would have been attributed by file. There were none.
- Subsystems exercised: agent lifecycle (Core, Tauri host, UI state and cards), the agent card back face, the first-run agent CLI setup, the window close and shutdown path, the MCP protocol surface, and process ownership of a READY agent.
- Not exercised: see Remaining risks.

## Test results

| Check | Command or method | Result |
| --- | --- | --- |
| UI typecheck | `npx tsc --noEmit` in `apps/desktop/ui` | Pass (exit 0) |
| UI tests | `npx vitest run` in `apps/desktop/ui` | Pass: 24 files, 409 tests |
| UI build | `npm run build` in `apps/desktop/ui` | Pass (exit 0). The chunk-size warning was already there |
| Rust format | `cargo fmt -p cortex-desktop -- --check` | Pass |
| Rust regression test | `cargo test -p cortex-desktop remove_agent` | Pass: 1 test |
| Rust workspace | `cargo test --workspace` | Pass: 790 passed, 0 failed, 7 ignored |
| Rust workspace, CI parity | `cargo test --workspace --locked` (the CI command) | Pass: 790 passed, 0 failed, 7 ignored |
| Mutation check | Removed the single `dispatch` line that drops a card after a successful removal | Two tests failed as expected, and the line was restored. The check is sensitive to the fallback |
| Real app, remove | Isolated app, CDP-driven: create a `CREATED` agent, Stats, Remove, Confirm remove | Pass: card removed, `list_agents` returned 0. Screenshots: `e2e-back-before.png`, `e2e-confirm.png` |
| Real app, restart | Fresh instance on the same data dir | Pass: 0 agents, no card. Confirmed the CDP owner was the fresh process |
| Real app, runtime handshake | Start a `claude-code` agent to `READY`, no instruction sent (no model turn) | `READY`. The `claude.exe` child appeared under the app's process tree |
| Real app, close with a live agent | Native close (WM_CLOSE) while the agent was `READY` | App exited; the log shows `core.draining`, `core.stopped`, `mcp.stopped`; the agent child was gone |
| Real app, close, no agent | Native close, no agent running | App exited in about 1 s with the same drain sequence |
| Real app, in-app close | The window's own Close button, through CDP | App exited |
| MCP protocol smoke | Raw JSON-RPC client against `http://127.0.0.1:47821/mcp`: initialize, tools/list, a read-only call, malformed and unknown tools, a request without a token | 8 of 8 checks passed. 15 tools; a 401 without the token |

Skipped and blocked: the 7 ignored Rust tests need an installed and logged-in Codex or OpenCode CLI, and were not run. The live MCP client through `claude -p` was not run, because it makes a paid model call.

## Findings

### F-01 · P2 · The agent card cannot be removed · Fixed

- **Component:** `apps/desktop/ui` (AgentCard, AgentsProvider, agentActions) and `apps/desktop/src-tauri` (commands, handler list).
- **Reproduction:** create an agent, flip its card to Stats. Before the fix there was no remove control on any state, and the card stays until the app restarts (the Core has no remove path from the UI).
- **Expected:** `Planning/Plan.md` ("Gerenciamento de agentes") lists removing agents as a capability. `Planning/TODO.md` 3.5 defines `RemoveAgent` for `CREATED/STOPPED/FAILED/CRASHED`. ADR 0007 records Edit/remove as "In progress: o Core suporta, os controles da UI não estão ligados".
- **Actual:** `remove_agent` exists in `crates/cortex-application/src/agent.rs` and is refused while a live session exists (`crates/cortex-domain/src/agent_manager.rs`), but the Tauri handler list did not register it and the UI never called it.
- **Root cause:** the UI never wired the Core's use case. ADR 0004's "Sem Remove" limitation was never revisited when the Core gained the capability.
- **Fix:** see Changes. The removal goes through the Core's own guard, and the card drops itself after success (the `agent.removed` event normally does it; the provider also drops the card, so a lost event cannot leave it behind).
- **Verification:** the UI and Rust regression tests above, the mutation check, and the real-app run.
- **Remaining risk:** this reverses the V1 decision recorded as "Sem Remove" in ADR 0004. See F-04 for the docs that still say removal is absent. The product decision should be confirmed.

### F-02 · P2 · Native window close intermittently leaves the app running · Open

- **Component:** `apps/desktop/src-tauri/src/main.rs` (`RunEvent::Exit` shutdown) and the window close path.
- **Evidence:**
  - Instance PID 10580 (no agent running) was closed with `CloseMainWindow`. It was still running after 20 s and again after 60 s. Its main window handle was 0 and the CDP port was closed, so the window had gone. All 14 threads were idle. Its log ended at `mcp.started`, with no `core.draining`, `core.stopped` or `mcp.stopped`, and the MCP port (47821) stayed bound.
  - Later native closes exited cleanly: one with a `READY` agent (about 2 s, drain logged, agent child gone), one with no agent (about 1 s, drain logged), and the in-app Close button (drain not checked for that run, but the process exited).
- **Root cause:** not established. Nothing in the host or the UI intercepts close. The app's own close path works, and the native path worked three times afterwards, so the cause may depend on the instance's state, which was not captured.
- **Impact if it recurs:** the Core does not drain, agents may not stop gracefully, and the next launch cannot use the MCP port.
- **Remediation (not applied):** capture a diagnostic on native close (log on `RunEvent::ExitRequested` and `WindowEvent::Destroyed`), and repeat the native close on fresh instances until a hang reproduces. A candidate fix is to handle `ExitRequested` explicitly in `main.rs`, but it must not be applied before the cause is known.
- **Related, unverified:** a second launch while the first is running produced no window and wrote no log line. This was not investigated.

### F-03 · P3 · The Remove row shrinks the stats pane · Not changed

- On the card back, the new row takes about 36 px from the scrollable stats pane, so the "last failure" row needs a scroll. Seen in `e2e-back-before.png`. Acceptable for a beta; a layout review could reclaim the space.

### F-04 · P3 · Documentation still says removal is absent · Not changed

- `docs/adr/0004-interface-de-agents.md` ("Sem Remove") and `docs/adr/0007-landing-page.md` (the landing copy: "sem remover agente", and removal "In progress") are now stale. `apps/landing` has uncommitted changes from the user, so it was not edited. `docs/user-guide.md` was updated (see Changes). The ADRs record decisions, so they should get a dated note rather than a rewrite.

### F-05 · P3 · Swallowed kill errors · Theoretical, not reproduced

- `crates/cortex-infrastructure/src/processes.rs:945` (`discard`) and `crates/cortex-infrastructure/src/commands.rs:459–461` (`end`) ignore the result of `kill` and `terminate`. If both fail, a process could outlive its record. No reproduction was attempted. No change.

### Observations (not defects)

- The MCP server exposes 15 tools and none of them removes an agent, consistent with the reference docs. Whether MCP should gain removal is a product choice.
- A fresh data directory opens on the agent CLI setup screen ("Set up agent CLIs"), and the Agents view is behind its "Skip for now" button. This matches ADR 0015. The E2E run had to click it.
- Found and fixed during this work: a Confirm click could do nothing silently while another command of the same agent was in flight (the provider refuses commands while one is in flight). The button is now disabled with the busy reason, and a test covers it. This was in the new code, not in the released baseline.

## Changes made

| File | Reason |
| --- | --- |
| `apps/desktop/src-tauri/src/commands.rs` | New `remove_agent` Tauri command calling `CortexApi::remove_agent`. Regression test `remove_agent_drops_a_failed_agent_for_good`: a `FAILED` agent is removed, its id answers `agent.not_found`, and a second removal is refused (F-01) |
| `apps/desktop/src-tauri/src/main.rs` | Registers `remove_agent` in the handler list (F-01) |
| `apps/desktop/ui/src/api/client.ts`, `tauriClient.ts` | `removeAgent` on the client interface and its `remove_agent` invoke (F-01) |
| `apps/desktop/ui/src/state/agentsReducer.ts` | `"remove"` command kind (F-01) |
| `apps/desktop/ui/src/state/AgentsProvider.tsx` | `removeAgent` action: drops the card after a successful removal, even if the `agent.removed` event is missed (F-01) |
| `apps/desktop/ui/src/agentActions.ts`, `test/agentActions.test.ts` | `canRemove`, the same states as the Core's rule; the test table covers it |
| `apps/desktop/ui/src/components/AgentCard.tsx`, `AgentCard.module.css` | Remove on the back face, a two-step confirm (Cancel / Confirm remove), "Removing…" while in flight, and a disabled Confirm while another command runs or the state forbids removal (F-01, and the in-flight fix above) |
| `apps/desktop/ui/src/test/fakeCore.ts` | `removeAgent` modelled on the Core: refused while live, `agent.removed` emitted |
| `apps/desktop/ui/src/test/removeAgent.test.tsx` (new) | Six tests: removal after a confirm and cancel; unavailable on a running agent; a confirm disabled after a restart; a refusal stays on the card; the card leaves even if the event is missed; "Removing…" while in flight |
| `docs/user-guide.md` | Removal is documented, and "removing agents" is no longer in the list of absent features |
| `docs/QA_REPORT.md` (new) | This report |

No dependencies were added. No lockfile changed. Nothing was committed.

## Remaining risks

- **F-02 is open.** It is intermittent and its root cause is unknown. A native close that hangs leaves the MCP port and the instance lock held.
- **F-04 needs a decision.** The ADR and landing copy still say removal is absent. Confirm the product decision to add it.
- **Not run:** `cargo clippy` (not in CI), the installer (`npm run installer`), the installation on a clean machine and upgrades, the live Codex and OpenCode tests, and a live MCP client through `claude -p` (paid).
- **Not exercised in the real app:** terminal mode, OAuth authorization, the Tasks and Orchestrator flows, concurrent agents, long or rapid output, and removal of `FAILED` or `CRASHED` agents (covered by the Rust test and the UI tests, not by the real app).
- **Windows only:** the desktop app is Windows-only per the user guide, and every run was on Windows 11.
- **The E2E window was shown on the user's desktop** during the run. Its data lived in a scratch directory, and no runtime process was started except the `claude-code` handshake.

## Final recommendation

**READY WITH CONDITIONS.** The agent lifecycle that was tested works: create, start to `READY`, stop, remove, and persistence across restarts. Every automated suite passes, and the real-app runs agree with them. The conditions are:

1. Reproduce F-02 on fresh instances and fix it, or document it as a known issue for beta testers, before wider testing.
2. Confirm that removal is wanted. It reverses ADR 0004's "Sem Remove", and the landing copy must change with it.
3. Run the areas listed under Remaining risks before a wider beta.

## Reproduce

```bash
cd apps/desktop/ui && npm run typecheck && npx vitest run
```

```bash
cargo test -p cortex-desktop remove_agent
cargo test --workspace --locked
```

The real-app runs used a scratch data directory, `CORTEX_DATA_DIR=<scratch>\e2e-data`, and `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9222`, against a binary built with `cargo build -p cortex-desktop --target-dir target/e2e`. The driver scripts are in the QA session's scratchpad, not in the repository. Steps: start the app; click "Skip for now" on the first-run CLI setup; create a project and a `CREATED` agent; flip its card; Remove, then Confirm remove; check that `list_agents` returns 0; then relaunch and check again.
