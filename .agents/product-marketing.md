# Product Marketing Context

**Document version:** v1
**Last updated:** 2026-10-17

Shared context for the marketing skills (copywriting, cro, competitor-profiling…). Every product claim here was
checked against the repository on 2026-10-17 (code, tests, `docs/reference.md`, ADRs 0001–0015). Where the user guide
and the code disagree (MCP tool count, skills), the code wins. Competitor facts are dated snapshots from first-party
pages; re-check before reuse.

## Product Overview
**One-liner:** A native Windows desktop app that runs Claude Code, Codex and OpenCode as processes it owns, records each agent's state, and runs your tasks in dependency order, passing each result to the tasks that need it.
**What it does:** Starts each agent CLI inside a Windows Job Object it owns (created suspended, recorded, then resumed), shows the recorded state of every agent (CREATED, STARTING, READY, BUSY, STOPPING, STOPPED, FAILED, CRASHED), runs objectives of 1–10 user-written tasks with dependencies (2 in parallel and 1 retry by default; a completed task's final message, cut at 4,096 characters, is added to each dependent task's prompt), and exposes the same core over a local MCP server (127.0.0.1:47821, 15 tools). Also: Claude Code terminal mode (its own UI in the card, ConPTY), a Runtimes screen that detects and installs the CLIs, and global skills (approved Markdown folders offered to every runtime at start).
**Product category:** Local control plane / desktop orchestrator for CLI coding agents.
**Product type:** Windows desktop app (Tauri), early beta. Installer 0.2.0, x64, per-user, not code-signed, beta-only.
**Business model:** None stated. No pricing exists; do not claim "free".

## Target Audience
**Target users:** Individual developers and technical early adopters on Windows who already use two or more CLI coding agents (or one agent heavily) and understand terminals, processes, task dependencies and MCP.
**Primary use case:** Getting different vendors' CLIs to work on one objective in order, without relaying results by hand.
**Jobs to be done:**
- Hand one agent's result to the next agent without copy-paste ("Claude writes, Codex reviews" style pairings).
- Know which agent is working, waiting, failed or finished without reading every terminal.
- Start and stop agents without leftover processes on Windows.
- Drive agents from a script or another MCP client.
**Anti-persona:** Non-technical users; macOS/Linux users; teams that need agents editing code in parallel worktrees with diff review and PRs; anyone who needs agents to keep running after the window closes; buyers looking for enterprise governance.

## Problems & Pain Points (from public developer discussions, 2026; see Customer Language)
**Core problem:** Each CLI works alone; the developer is the relay between them and the monitor of all of them.
**Why alternatives fall short:**
- Terminal tabs / tmux: state lives in scrollback; handoff is manual; DIY glue to maintain.
- Claude Code Agent View: Claude sessions only; sessions report to the user, no task chaining across vendors.
- Worktree desktop tools (Superset, Conductor: Mac-first; Emdash, Nimbalyst: cross-platform): built for many agents editing in parallel with review; no declared dependency graph with result passing observed.
**Emotional tension:** Losing track, missed permission prompts, distrust of tools that touch files or send data, Windows treated as an afterthought.

## Competitive Landscape (snapshot 2026-10-17)
| Product | Platforms | Agents | Model | Core story | Dependent tasks with result passing |
|---|---|---|---|---|---|
| Superset | macOS (Linux exp.), no Windows | ~20 CLIs | local + cloud, source-available, paid tiers | parallel agents in worktrees, review, automations, remote, mobile; rename announced | not observed |
| Conductor | macOS, iOS, cloud | Claude Code, Codex, Cursor, OpenCode | proprietary, paid tiers | team of agents in isolated workspaces, cloud, multiplayer | not observed (API docs show a plan→implement handoff pattern) |
| Emdash | macOS, Windows, Linux | 25+ CLIs | Apache-2.0, free | open-source agentic dev environment, worktrees, tickets, review | not observed |
| Nimbalyst (ex-Crystal) | macOS, Windows, Linux | Claude Code, Codex (+ alpha) | MIT + paid wiki | visual workspace, sessions board, diffs | not observed |
| Warp Agents / Oz | terminal on all OSes; Oz cloud | Claude Code, Codex, OpenCode, Gemini + own | commercial, usage-based | one terminal for many agents; cloud agent fleet for orgs | not observed |
| Claude Code Agent View | where Claude Code runs (research preview) | Claude Code only | first-party, plan quota | manage background Claude sessions: working, needs input, done | no (sessions report to the user) |
| Vibe Kanban | — | many | company shut down 2026-04-10; community OSS | plan, prompt, review on a board | not observed |
**Lessons:** concrete jobs or one real run make orchestration tangible; name the supported CLIs explicitly; put a one-step start in the first screen; use simple state words over real UI; candid status (preview labels, dated limits) builds more trust than logo walls. Avoid: unaudited user counts and logo strips, stale version/state, vague outcome language and scattered CTAs.
**Not unique to Cortex:** supporting Claude Code + Codex + OpenCode (Warp, Conductor, Emdash); Windows support (Emdash, Nimbalyst, Warp).

## Differentiation (verified)
- Cross-vendor objectives: tasks with dependencies across Claude Code, Codex and OpenCode, results passed automatically.
- Process ownership on Windows: Job Object per CLI, whole tree ended on stop, verified leftover cleanup after a crash (PID + creation time + path).
- Recorded state, not screen-scraping.
- The same core over a local MCP server (15 tools); agents it starts get read-only credentials.
- Native Windows, no WSL; no cloud service, account, telemetry or update check in the app.
**Do not pretend to match:** worktree isolation, diff review/merge, agents editing files (structured mode is read-only), background survival after the window closes, mobile/remote/cloud, automations, breadth of agents, social proof.

## Objections
| Objection | Response |
|---|---|
| Why not tmux / tabs / my own script? | Tabs keep state in scrollback and handoff manual; Cortex records state and passes results in dependency order, on Windows, without glue to maintain. |
| Claude Code already has Agent View | It manages Claude sessions only and does not chain tasks; Cortex coordinates three vendors' CLIs in one objective. |
| Does it edit my files? | Not in structured mode (read and answer only); terminal mode (Claude Code) uses the CLI's own approvals. |
| Will it touch my subscription or credentials? | It runs the official CLIs you installed, signed in with your own account; it never reads, stores or proxies their logins. Do not make ToS claims. |
| Does it send my code anywhere? | The app has no cloud, account, telemetry or update check; CLIs talk to their own providers. The beta form is separate. |
| Mac-first tools never work on Windows | Native Windows app; macOS/Linux not supported. |
| How do I make multi-task objectives? | Over MCP (`create_objective`); the window makes one task per instruction. |

## Switching Dynamics
**Push:** juggling terminals, manual relay, orphaned processes on Windows. **Pull:** one window, results handed on, recorded state. **Habit:** tmux/tabs, Agent View, own scripts. **Anxiety:** file safety, unsigned installer, beta stability, subscription rules, data leaving the machine.

## Customer Language
**Problem, as developers say it:** "which one needs me", "waiting for input", "copy-paste between agents", "re-establish context", "Claude writes, Codex reviews", "juggling terminals", "orphaned processes", "Mac-only", "WSL".
**Use:** copy-paste, hand off, result, task, depends on, state, Windows, agent CLI, process tree.
**Avoid:** AI-powered, autonomous, revolutionary, 10x, seamless, works with every agent, safe/sandboxed (beyond what is verified), "tmux for agents", slang like "meat proxy". "Message bus" at most once.
**Glossary:** Agent = a configured CLI instance (runtime + project + mode). Objective = a list of tasks. Task = one instruction for one agent. Attempt = one try at a task. Structured mode = Cortex drives the CLI over pipes, read-only. Terminal mode = the CLI's own UI in the card (Claude Code only).

## Brand Voice
| Attribute | Means | Doesn't mean |
|---|---|---|
| Exact | Numbers, states and limits as the code has them | Hedging every line |
| Plain | Short sentences, verbs, sentence case | Dumbed down; developers know what a process tree is |
| Candid | Limits next to claims, dated | Apologetic or self-deprecating |
| Calm | No hype, no exclamation marks | Flat; one punchy line per page is fine |
**Never use:** emoji, "AI-powered" as value, invented social proof or metrics.

## Proof Points
**Metrics:** none (one external beta tester as of 2026-10-17 is a milestone, not traction; never cite it as a testimonial).
**Evidence:** the recorded run of 2026-10-13 (`apps/landing/evidence/`): one objective, three tasks on Claude Code → Codex and OpenCode, all COMPLETED in 20.7 s, read-only. Real screenshots in `apps/landing/public/shots/` (captured on 0.1.0).

## Goals
**Business goal:** recruit qualified Windows beta testers who already use agent CLIs.
**Conversion action:** beta registration → email code confirmed → installer downloaded.
**Measurement (no analytics exists; none added):** read the funnel server-side first: `beta.participants` (pending / expired / verified counts and timestamps) gives registrations, confirmations and drop-off without client tracking. Downloads would need a counter in the `download` route (not present). If client analytics is ever added, use a cookieless tool, update the privacy text first, and track only: `cta_beta_clicked {location}`, `beta_form_started`, `beta_code_requested`, `beta_verified`, `beta_download_requested`, `beta_full_shown`. Never send email, name, codes, tokens or URLs.

## Learnings
| Date | Learning | Evidence | Applies to | Status |
|---|---|---|---|---|
| 2026-10-17 | Lead with the copy-paste handoff, not "see all your agents": status views are commoditised (tmux hooks, Agent View) | VOC: status pain High but solved by many; handoff pain High and unsolved across vendors | hero, comparison | watch |

## Changelog
- v1 (2026-10-17) — Initial context, drafted from the repository, a claims audit and a competitor/VOC sweep for the landing rebuild.
