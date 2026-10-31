# UX audit: first-run experience (WIT-25)

Audience: a developer who is new to AI agents. Question: how many steps, decisions and terms stand between a fresh
install and a first result, and where does the product fail without telling them?

## How to read this

- **Observed**: read in the code at the `file:line` given, or reproduced in a browser against the real UI with a fake
  Core (`docs/ux-audit/before/*.png`). Nothing here was observed on a real Windows install: the desktop crate does not
  build on the Linux cloud session (GTK is missing) and agents can only start on Windows
  ([README.md:20](../README.md)).
- **Guess**: an inference about what a new developer will think or do. No user testing was done.
- Counts are interactions in the UI (clicks and fields touched), not typed characters.

## 1. Walkthrough: first launch to first result

| # | Step | What the user must do | In-app interactions | Decisions | New terms |
| --- | --- | --- | --- | --- | --- |
| 1 | First launch | Wait for the splash. A first install lands on **Runtimes** in setup mode, not on Agents ([Shell.tsx:79-86](../apps/desktop/ui/src/components/Shell.tsx)). | 1 to 2 (Install selected, then Continue; or Skip for now) | Which of 3 CLIs to install (all pre-ticked) | CLI, runtime, winget, installer, sign-in |
| 1b | Sign in to the CLI | Copy a command, open a terminal, run it, finish a browser login ([RuntimesView.tsx:189-198](../apps/desktop/ui/src/components/RuntimesView.tsx)). | 1 in-app, then 3 or more outside the app | none | |
| 2 | First project | There is no Projects screen. A project is created inside the New agent dialog, with a hand-typed absolute folder path and no folder picker ([AddAgentDialog.tsx:269-303](../apps/desktop/ui/src/components/AddAgentDialog.tsx), [user-guide.md:44](user-guide.md)). | 2 fields | Project name, folder | project, workdir |
| 3 | First agent | Empty state says "No agents yet." and offers New agent ([AgentGrid.tsx:56-66](../apps/desktop/ui/src/components/AgentGrid.tsx)). The dialog has 6 inputs on a first run ([AddAgentDialog.tsx:234-362](../apps/desktop/ui/src/components/AddAgentDialog.tsx)). | 1 + 2 more fields + Create = 5 | Name, runtime (1 of 3), interaction (2), model | agent, interaction, terminal vs structured, model |
| 4 | Start the agent | Creating an agent starts nothing. **Start** is on the back of the card behind a button called "Stats", or in the Console tab, which is not the tab that is open ([AgentCard.tsx:117-119, 198-213](../apps/desktop/ui/src/components/AgentCard.tsx), [Shell.tsx:59-61](../apps/desktop/ui/src/components/Shell.tsx)). | 2 | none | state names (CREATED, STARTING, READY) |
| 5 | First task | Type into the Orchestrator panel. With more than one project an agent must be selected first ([OrchestratorPanel.tsx:171-178](../apps/desktop/ui/src/components/OrchestratorPanel.tsx)). A task is not tied to the selected agent: any eligible agent of the project may take it ([user-guide.md:114](user-guide.md)). | 2 | none | orchestrator, objective, task, conversation |
| 6 | First result | The result is the "Detail" cell of the Tasks table and a note in the Orchestrator panel ([TaskTable.tsx:129-135](../apps/desktop/ui/src/components/TaskTable.tsx), [OrchestratorPanel.tsx:76-80](../apps/desktop/ui/src/components/OrchestratorPanel.tsx)). | 1 to read | none | |

Minimum path from a fresh install to a first task sent: about **12 in-app interactions**, at least **9 decisions** (6 of
them with no guidance on the right answer) and **13 or more new terms**, plus a sign-in outside the app. **Guess:** the
first failure a new developer meets will be a missing or unsigned CLI (step 1b or 4), because nothing on the Agents
screen says one is required.

## 2. Current navigation inventory

Sidebar ([Sidebar.tsx:28-33, 47-58](../apps/desktop/ui/src/components/Sidebar.tsx)): 4 collapsible groups, 14 items.

| Group | Item | Opens | Status |
| --- | --- | --- | --- |
| CORE | Agents | Agent grid. Reaches: Add agent dialog, Edit agent dialog, card back (Stats), per-card terminal | live |
| CORE | Tasks | Task table. Reaches: Move form, evidence and routing disclosures | live |
| CORE | Approvals | Waiting and Decided lists | live (badge) |
| CORE | Context | nothing | disabled, "Not available yet" |
| SYSTEM | Processes | Process table | live |
| SYSTEM | Runtimes | CLI table, install job, first-run setup | live |
| SYSTEM | Resources | nothing | disabled |
| SYSTEM | Events | nothing | disabled |
| EXTENSIONS | MCP | Server, Local clients, Authorization requests, Connected clients | live (badge) |
| EXTENSIONS | Tools | nothing | disabled |
| GLOBALS | Skills | Skills table, Not valid, Conflicts, Effective set | live |
| GLOBALS | Hooks | Hooks and their latest runs (read-only) | live |
| GLOBALS | Behaviours | Behaviours and conflicts (read-only) | live |
| footer | Settings (gear) | 9 sections: My Account, Automatic Decisions, Default Model, Appearance, Agent card size, Notifications, Startup, Default workspace folder, Diagnostics | live |
| footer | Workspace row | Switch workspace dialog | live |
| footer | Account menu | 3 disabled items, name and role are dashes | dead |

Also reachable: the right panel (Orchestrator with History and New conversation, or the Agent console) and in-app notices
with a Review button that opens Approvals. Navigation is component state ([Shell.tsx:51](../apps/desktop/ui/src/components/Shell.tsx)):
there is no router, no URL and no keyboard shortcut for navigation (Observed: no `keydown` handler outside local
Escape, Tab and arrow handling), so "deep links" are only the internal `navigate()` calls: Notices to Approvals and
first run to Runtimes.

## 3. Findings, ranked by impact

Impact is for a new developer on the core loop. **H** blocks or misleads the first run, **M** costs time, **L** is polish.

| # | Impact | Finding | Evidence | Fix in this pass |
| --- | --- | --- | --- | --- |
| F1 | H | **Start is hidden.** The card front has one button, "Stats". Start, Stop and Restart live on the back. The panel opens on Orchestrator, not Console. | Observed: AgentCard.tsx:117-119, 198-213; Shell.tsx:59-61; before/04. Guess: users look for Start on the front. | Yes (I1) |
| F2 | H | **Hidden prerequisite: a usable, signed-in agent CLI.** The empty state does not mention it. An unavailable runtime can be chosen and the agent is created anyway, failing at Start. First run calls the CLIs "optional" although at least one is required. The guide admits "a missing CLI appears only when you start the agent". | Observed: AgentGrid.tsx:56-66; AddAgentDialog.tsx:305-324; RuntimesView.tsx:300-302; user-guide.md:240; installation.md:17 | Yes (I2) |
| F3 | H | **Engineer text is shown by default.** Core messages carry config keys, backticks, ids and enum names, and the notice renders message and remediation in plain sight. | Observed: claude-code lib.rs:206-217 (`runtimes.claude-code.executable`, `config.json`); scheduler.rs:554-576 (`orchestrator.max_parallel_tasks`, `context_handoff`, task ids, "BLOCKED"); ErrorNotice.tsx:24, 31; before/06, before/07 | Yes (section 3 of the brief) |
| F4 | H | **Raw codes and raw output outside ErrorNotice.** Eight more places print a code, an id or an installer line directly. | Observed: AgentCard.tsx:190 (and :126 tooltip), TaskTable.tsx:132 (tooltip), OrchestratorPanel.tsx:84 (tooltip), ApprovalsView.tsx:30 (agent id and rule code), HooksView.tsx:177-179, TerminalView.tsx:248-250, RuntimesView.tsx:125-131 (installer's last line), SettingsView.tsx:158 | Yes |
| F5 | H | **Navigation overload.** 14 items in 4 groups; 4 are dead. Config-grade screens (MCP, Skills, Hooks, Behaviours) sit next to the core loop. | Observed: Sidebar.tsx:28-33, 111; before/04 | Yes (section 2 of the brief) |
| F6 | H | **First-task failures read as jargon with no next step.** "No agent of the project can run it: create a structured agent whose runtime reports the end of a turn and declares ..." is the text of the most likely first-task wait. | Observed: scheduler.rs:576; taskView.ts:120-123; TaskTable.tsx:129-135; before/07 | Yes (with F3) |
| F7 | M | **New agent dialog front-loads advanced choices.** Interaction (with jargon hints) and Model sit beside the 4 fields a beginner needs. | Observed: AddAgentDialog.tsx:24-27, 329-362; before/05 | Yes (I3) |
| F8 | M | **The green primary button is Refresh or Rescan on six screens.** The one dominant action is a refresh, and Tasks has no "give a task" cue. | Observed: Shell.tsx:146, 181, 221, 236, 255, 274 | Yes (I4) |
| F9 | M | **Default interaction is Terminal, and the guide says an orchestrator task on a terminal agent "has no result text".** The guide also contradicts itself on whether terminal agents take orchestrator tasks. | Observed: AddAgentDialog.tsx:120; user-guide.md:82, 115, 237; taskView.ts:133-137 ("Finished without a final message."). Guess: reads as a silent failure. | No: needs a product decision |
| F10 | M | **MCP is a hidden prerequisite for external clients, and turning it on means editing `config.json` and restarting.** No in-app switch exists. | Observed: McpView.tsx:54, 68; user-guide.md:184. The `collaboration.mcp_off` code named in the brief does not exist at this HEAD (searched all `*.rs`, `*.ts`, `*.tsx` and git history). | Wording only; a switch needs a new Core API |
| F11 | M | **Dead UI in the shell:** disabled Pause button, Account menu of dashes, "My Account" and "Appearance" settings sections that say "not available". | Observed: AgentCard.tsx:199-201; Sidebar.tsx:224; SettingsView.tsx:116-119, 203-206 | No (4 dead nav items go; the rest is listed in section 6) |
| F12 | M | **Jargon in labels:** Runtimes, Orchestrator, Interaction, Behaviours, Hooks, Objective, Core, Automatic Decisions (four paragraphs of rules). | Observed: Sidebar.tsx:10-26; SettingsView.tsx:121-146. Guess: unfamiliar to a beginner. | Partly (error copy, checklist, dialog hints) |
| F13 | M | **The user guide is stale and untranslated in parts.** It says "There is no settings screen" and never mentions Approvals. Its design record points to ADRs written in Portuguese. | Observed: user-guide.md:5, 184 (0 mentions of Approvals); docs/adr/ (34 files, Portuguese names) | Sections touched by this pass |
| F14 | L | **Startup failures only offer a fix for `config.invalid`.** `instance.already_running` and `dirs.*` show the Core's text with no action. | Observed: Loader.tsx:41, 63-71 | Plain text only |
| F15 | L | **Windows wording in settings.** | Observed: SettingsView.tsx:290, 310; RuntimesView.tsx:366-370 | No |

Compliant already (no change needed): the routing and evidence explanations are native `<details>` that start closed
(RoutingDecision.tsx:57, 129; TaskEvidence.tsx:124), and `ErrorNotice` already collapses the code, correlation id and
causes (ErrorNotice.tsx:32-45), although its label is just "Details".

**Language check (Observed):** a search of every non-test `*.ts`, `*.tsx` and `*.rs` file for accented characters and for
common Portuguese words found no Portuguese in a string that reaches the UI. The only hit is a comment
(agentActions.ts:35). Portuguese remains in `docs/adr/` file names and text, which are not product UI.

## 4. Navigation decision

**Constraint:** exactly 5 sections in the main sidebar, everything else in a second sidebar inside Settings, at most 10
sections in total, nothing unreachable.

**Reading of "section":** a destination, not a group header. The 4 group headers are removed and the main sidebar becomes
a flat list of exactly 5 destinations. The Settings gear in the footer stays where it is: it is the doorway to the second
sidebar, not one of the 5.

**Main sidebar (5), chosen from the walkthrough:**

| Item | Why it is in the core loop |
| --- | --- |
| Agents | Steps 3 and 4: create, start, watch. |
| Tasks | Steps 5 and 6: give work, read the result. |
| Approvals | An agent that asks for permission is stuck until a person answers; it needs its badge. |
| Processes | "Observe execution": the only view of what Cortex is running right now, and where a failed start for hitting the process limit points. The weakest of the five; the runner-up was Skills. |
| Runtimes | Step 1: the hidden prerequisite (F2). It stays one click away, and the first-run redirect keeps working unchanged. |

**Configuration sidebar inside Settings (5):** General (the current Settings page), MCP, Skills, Hooks, Behaviours.
Total: 5 + 5 = **10**.

**Dropped:** Context, Resources, Events and Tools. Each was disabled and did nothing, so no capability is lost. They stay
on the roadmap in `Planning/`.
**Merged:** nothing. Dropping the four dead items was enough to reach 10.
**Kept reachable:** every live screen. `Screen` ids (`mcp`, `skills`, `hooks`, `behaviours`) still work in `navigate()`;
they now open Settings on that section. The pending-authorization badge moves to the Settings gear and the MCP item, so
a request waiting for approval is never hidden by the move.

## 5. Improvements, ranked

Impact for a new developer, risk of regression, and size. The two mandated items (navigation, errors) are listed for
completeness. The "other improvements" are the next four.

| Rank | Item | Impact | Risk | Size | Decision |
| --- | --- | --- | --- | --- | --- |
| 1 | Plain-English errors with collapsed "Show details" (F3, F4, F6) | H | M: 31 call sites | L | Implement (mandated) |
| 2 | 5-section navigation and Configuration sidebar (F5) | H | M: tests drive the sidebar | L | Implement (mandated) |
| 3 | **I2** First-run checklist on the empty Agents screen: detects the missing CLI or sign-in and fixes it in one click (F2) | H | M | M | Implement |
| 4 | **I1** Start on the card front (F1) | H | L | S | Implement |
| 5 | **I3** New agent dialog: Interaction and Model under "Advanced options", closed by default (F7) | M | L | S | Implement |
| 6 | **I4** Refresh and Rescan become secondary buttons (F8) | M | L | XS | Implement |
| 7 | Terminal vs structured default and result text (F9) | M | H: changes behaviour | M | Defer, product decision |
| 8 | Remove remaining dead UI (F11) | M | L | S | Defer, listed below |
| 9 | MCP on/off switch (F10) | M | H: new Core API, unbuildable here | M | Defer |

Large items (1 to 3) were designed from this audit before implementation. If a later pass has capacity, the order is
7 (needs an owner), 8, 9.

## 6. Not done, and why

- **F9:** whether new agents should default to structured is a product call with consequences for approvals and
  results. The guide contradicts itself, so it needs an owner first.
- **F10, MCP switch:** needs a Core command and Tauri wiring. Neither can be built or verified on Linux here.
- **F11, rest of the dead UI** (Pause button, Account menu, two inert Settings sections): small, but each has its own
  tests and none is on the core loop.
- **Folder picker for the project folder** (F2 and step 2): needs a Tauri dialog plugin and a capability change in the
  desktop crate, which cannot be built here.
- **Real-install verification:** nothing here was run on Windows.

## 7. Test baseline on a clean HEAD (before any change)

| Suite | Result | Note |
| --- | --- | --- |
| UI `vitest run` | 572 passed, **3 failed** | All in `agentCardResize.test.tsx`: it looks for a "Resize alpha" button, but the resize corner is `aria-hidden` (AgentCard.tsx:285-293). A stale test, not touched. |
| `cargo test --workspace --exclude cortex-desktop --no-fail-fast` | 1271 passed, **31 failed**, 11 ignored | The brief expected 7, so this is 24 more than briefed. 31 failures in 9 targets (`cortex-application`, `cortex-domain`, `cortex-infrastructure`, and the `cortex-bootstrap` tests `hooks`, `lifecycle`, `mcp`, `orchestration`, `tasks_mcp`, `worktrees`). **Guess:** many are Windows-bound judging by test names (DPAPI sealing, `windows_cmd`, `.exe` lookup, Windows paths); I did not triage each one, so I cannot confirm that all 31 are the "Windows-path/lifecycle" class. Plain `cargo test` stops at the first failing target and hides the rest. No Rust is changed in this pass, so the check afterwards is that the failing set is identical. Not touched. |

## 8. What was done (WIT-25)

All of it is in `apps/desktop/ui`; no Rust was changed.

| Brief | Done |
| --- | --- |
| Navigation | Main sidebar is a flat list of 5 (Agents, Tasks, Approvals, Processes, Runtimes). The gear opens Settings with a Configuration sidebar of 5 (General, MCP, Skills, Hooks, Behaviours). Total 10. Context, Resources, Events and Tools are gone. `navigate("mcp")` and the other ids still work and open Settings on that section. |
| Errors | `plainError.ts` turns a Core error into what happened, what to do and, for 5 codes, a one-click fix. `ErrorNotice`, the card, the terminal notice, the task wait and failure lines, approvals, hook runs, the install job, the router and settings problems, and the MCP off hint all stop showing codes, keys, ids or Core wording by default. The technical side sits behind **Show details** (`Details.tsx`): a button, closed on every render, rendering nothing while closed. |
| I1 | **Start** on the front of the card. A refusal also shows on the card front, in plain words, because no console is open to show it. |
| I2 | `FirstRunChecklist` replaces the bare empty state: checks the agent CLIs, installs the default one in a click (with the installer source, "no administrator rights" and the license notice beside the button), or shows the sign-in command to copy. |
| I3 | Interaction and Model are under "Advanced options", closed, with a summary of their values. |
| I4 | Refresh and Rescan are secondary buttons. |

**One rule worth knowing.** The Core's own sentence is used when it already reads as plain English (it knows the
specifics, for example "A stop interrupted the start"). When it contains a config key, a backtick, an id, an enum value,
JSON or a stack frame, the text kept here for its code is used; a code with none gets a general sentence for its category.
A link or a folder path does not count as jargon. A test checks that every text in the table passes its own filter.

**Behaviour changes worth a second look:**
- Hook runs no longer print their code in the table; a failed run has a "Show details" row under it.
- A tooltip never carries a code any more (card, tasks table, Orchestrator panel).
- The card front shows the refusal of a Start pressed on it, so two places can say the same thing when the console is
  also open. The console notice is unchanged.
- `Show details` appears under every task that has a wait or failure reason, in the Tasks table and in the panel.

**Not changed, and why:**
- The Runtimes table still prints each CLI's own check message (for example "The command was not found on PATH"). Those
  are its job, and the status label beside them is plain. Only the install job's raw line moved behind Show details.
- Routing and evidence disclosures are untouched: native `<details>`, already closed by default.
- When the details are open in the Console, the notice area scrolls (it was already capped at 40% of the panel).

## 9. Screenshots

Taken in a browser against the real UI with a fake Core, 1440 x 900. Not taken from a Windows install.

| Screen | Before | After |
| --- | --- | --- |
| First launch, CLI setup | `before/01-first-run-setup.png` | `after/01-first-run-setup.png` |
| Empty Agents, no CLI | `before/02-empty-agents-no-cli.png` | `after/02-empty-agents-no-cli.png` |
| Empty Agents, CLI ready | `before/03-empty-agents-cli-ready.png` | `after/03-empty-agents-cli-ready.png` |
| Sidebar and agent cards | `before/04-agents-navigation.png` | `after/04-agents-navigation.png` |
| New agent dialog | `before/05-add-agent-dialog.png` | `after/05-add-agent-dialog.png` |
| Start refused (console) | `before/06-error-start.png` | `after/06-error-start.png` |
| Same, details opened | n/a | `after/06b-error-show-details.png` |
| Start refused (card front only) | n/a | `after/06c-start-from-card-front.png` |
| Tasks: a wait and a failure | `before/07-tasks-waiting-and-failed.png` | `after/07-tasks-waiting-and-failed.png` |
| Settings | `before/08-settings.png` | `after/08-settings.png` |
| MCP | `before/09-mcp.png` | `after/09-mcp.png` |
| Failed install | `before/10-runtimes-install-failed.png` | `after/10-runtimes-install-failed.png` |

All files are in `docs/ux-audit/`. Not captured: Approvals, Hooks, Behaviours and Skills (their changes are a plain
reason line or a "Show details" row, covered by tests).

