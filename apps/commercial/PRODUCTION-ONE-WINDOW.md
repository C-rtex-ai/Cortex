# CORTEX AI — "ONE WINDOW" (vertical commercial, 9:16)

**Status (2026-10-31): script and captions stage only. No audio, no render.** Narration could not run in the build container (see [Narration status](#narration-status)). Per the brief, work stopped at script + captions. Nothing here pretends to be audio or a finished video.

Tracking: Linear WIT-23.

## Brief

| Field | Value |
|---|---|
| Type | vertical-commercial |
| Single message | Every agent CLI in one window: Cortex runs Claude Code, Codex and OpenCode as managed agents, controlled from one window |
| CTA | `Join the beta.` + `cortex-ai.pntr.dev` (confirmed by the requester; **not verified live**, the build sandbox cannot reach the host) |
| Hook pattern | 1, pain statement, taken from the README: "Each coding-agent CLI is a separate terminal session" |
| Language | English (captions and VO) |
| Format | 28 s = 840 frames, 1080x1920, 30 fps, H.264 + AAC, burned-in captions, must work muted |
| Audience | developers who run coding-agent CLIs |

## Claim table

Every factual statement in the film. A claim without a source was deleted, not softened.

| Claim on screen / in VO | Source | Safe? |
|---|---|---|
| Each agent CLI is its own terminal session | README "What problem it solves": "Each coding-agent CLI is a separate terminal session with its own process, state and lifecycle." | yes |
| Each has its own process, state and lifecycle | same sentence | yes |
| Cortex runs Claude Code, Codex and OpenCode as managed agents, from one window | README intro; `docs/user-guide.md:3` | yes, with a condition: Codex and OpenCode agents are created through MCP `create_agent`, not from the window (README "What it does today"). The film never shows or implies creating them in the window, and its real-UI proof shows only Claude Code agents |
| See every agent and its state on one screen | README "What it does today" (Agent state tracked: CREATED ... CRASHED); Agents screen in `public/img/screen-agents.png`; `apps/desktop/ui/src/components/AgentGrid.tsx` | yes |
| Start, stop, restart | README "What it does today" (Start / Stop / Restart from the window); `apps/desktop/ui/src/components/AgentControls.tsx` | yes |
| Read the output | README "What problem it solves" ("read their output"); console panel in `screen-agents.png` | yes |
| Send an instruction | `apps/desktop/ui/src/components/AgentConsole.tsx:127` (`Send an instruction to ${agent.display_name}`); README ("hand work to agents") | yes |
| Join the beta, cortex-ai.pntr.dev | Requester's decision in this session. Supporting code: `apps/landing/supabase/functions/beta/index.ts:18` (production site origin), `docs/adr/0015-instalador-beta-e-configuracao-de-agentes.md` ("Download do beta (landing)") | yes by requester confirmation; **unverified live** |
| WINDOWS DESKTOP APP | README intro and Limitations ("Windows only") | yes |
| State words `READY`, `STOPPED`, `CREATED` | `apps/desktop/ui/src/api/types.ts` (AgentState); visible in the real capture | yes |
| Runtime names `CLAUDE CODE`, `CODEX`, `OPENCODE` (text only) | README "What it does today" (three runtime adapters) | yes |

### Deleted for lack of source
"Zero overview", "no shared view", any count of agents or tools, any speed or productivity claim, "download the installer" as a CTA (see below).

### Limitations respected
| README limitation | How the film respects it |
|---|---|
| Windows only | Endcard label `WINDOWS DESKTOP APP`; no cross-platform claim |
| Installer is not code-signed | The film makes no download or signing claim. The installer is published only to verified beta testers (private bucket, no public link), so the CTA is `Join the beta.`, not "download" |
| Sidebar `Context`, `Resources`, `Events`, `Tools` are inert; account menu inert | Cropped out of every shot |
| Hooks and Behaviours are read-only | Not shown |
| Structured agents cannot do anything that needs approval | Not claimed |
| Sessions and output are in memory | Not claimed |

### Facts found and not used
- `screen-agents.png` footer shows `v0.1.0`; the product is 0.2.0 (README). Cropped out with the sidebar.
- `Hide console` is visible in the capture but the literal string was not found in the UI source. Not used in copy; the crop plan below also excludes the header row.
- Beta capacity (15 places) comes from a SQL migration, outside the allowed sources. Not used.
- `screen-processes.png`: stale region ("The orchestrator is not available yet."). **Unused.**

## Beats

Timing is **provisional**: estimated at 2.5 words/s with 0.2 to 0.3 s of lead. Re-time every cue to the measured VO once audio exists.

| # | Time (s) | Frames | Beat | VO |
|---|---|---|---|---|
| 1 | 0.0-3.5 | 0-104 | Hook | Every agent CLI is its own terminal. |
| 2 | 3.5-7.9 | 105-236 | Problem | Each one has its own process, state and lifecycle. |
| 3 | 7.9-14.2 | 237-425 | Mechanism | Cortex runs Claude Code, Codex and OpenCode as managed agents, from one window. |
| 4a | 14.2-18.7 | 426-560 | Proof: states (real UI) | See every agent and its state on one screen. |
| 4b | 18.7-24.0 | 561-719 | Proof: controls (real UI) | Start, stop, restart. Read the output. Send an instruction. |
| 5 | 24.0-28.0 | 720-839 | Brand + CTA | Cortex AI. Join the beta. |

VO budget (2.5 words/s): 7, 9, 13, 9, 9, 5 words give about 2.8, 3.6, 5.2, 3.6, 4.2 (with pauses), 2.0 s. Counting a 0.3 s lead and a 0.2 s tail, every line fits its beat; the smallest margin is 0.2 s, in beat 1 (the hook), so measure that take first.

## Captions (burned in, equal to VO word for word)

`/` marks a line break. Mono display at 96 px fits 15 characters per line inside the 80 px side margins; every line below is 15 characters or fewer. Every card holds at least 45 frames.

| Cue | Time (s) | Frames | Text |
|---|---|---|---|
| c01 | 0.0-1.7 | 0-50 | Every agent CLI |
| c02 | 1.7-3.5 | 51-104 | is its own / terminal. |
| c03 | 3.5-5.8 | 105-173 | Each one has / its own |
| c04 | 5.8-7.9 | 174-236 | process, state / and lifecycle. |
| c05 | 7.9-9.7 | 237-290 | Cortex runs / Claude Code, |
| c06 | 9.7-11.2 | 291-335 | Codex and / OpenCode |
| c07 | 11.2-12.7 | 336-380 | as managed / agents, |
| c08 | 12.7-14.2 | 381-425 | from one / window. |
| c09 | 14.2-15.7 | 426-470 | See every agent |
| c10 | 15.7-17.2 | 471-515 | and its state |
| c11 | 17.2-18.7 | 516-560 | on one screen. |
| c12 | 18.7-20.5 | 561-614 | Start, stop, / restart. |
| c13 | 20.5-22.0 | 615-659 | Read the / output. |
| c14 | 22.0-24.0 | 660-719 | Send an / instruction. |
| c15 | 24.0-25.5 | 720-764 | Cortex AI. |
| c16 | 25.5-28.0 | 765-839 | Join the beta. |

## Visual plan

| Beat | On screen | Label (non-VO) |
|---|---|---|
| 1 Hook (frame 0) | Three outlined terminals already on frame, each titled `CLAUDE CODE`, `CODEX`, `OPENCODE`, drawn as abstract line bars (no invented output). Caption c01 present on frame 0 | `GRAPHIC` |
| 2 Problem | The three terminals stay separate; per cue, a row in each is marked `PROCESS`, then `STATE`, then `LIFECYCLE` | `GRAPHIC` |
| 3 Mechanism | The three terminals slide together and a single outlined frame (the signature device) closes around them; rows `CLAUDE CODE`, `CODEX`, `OPENCODE` stack inside | `GRAPHIC` |
| 4a Proof: states | Crop of the real agent cards; a ring moves card to card: `READY`, `STOPPED`, `CREATED`. Push-in at most 6 percent | `ACTUAL PRODUCT UI` |
| 4b Proof: controls | Crop of the real console: `Start` `Stop` `Restart` row, then the output text, then the composer `Send an instruction to invoice-review` | `ACTUAL PRODUCT UI` |
| 5 Brand + CTA | Window frame holds the unmodified `logo.png`; below it `Join the beta.`, `cortex-ai.pntr.dev`, `WINDOWS DESKTOP APP`. Last frame keeps the frame outline, which the first frame re-opens into three terminals (loop echo) | none |

### Crop plan for `public/img/screen-agents.png` (2880x1800 original; the viewer showed 2000x1250, multiply by 1.44)
Planned from the displayed image and **not yet visually verified**; confirm when building.
- Cards: x 432-2128, y 200-1430. Excludes the sidebar (x < 400: inert items and `v0.1.0`) and the header row.
- Console top band: x 2160-2880, y 0-225 (tabs, `invoice-review`, READY, Start/Stop/Restart).
- Console output: x 2160-2880, y 245-634.
- Composer: x 2160-2880, y 1526-1800.

### Copy deck (every on-screen string, listed once)
- Captions c01-c16 (table above).
- Labels: `GRAPHIC`, `ACTUAL PRODUCT UI`.
- Graphic terminal titles: `CLAUDE CODE`, `CODEX`, `OPENCODE`; graphic row marks: `PROCESS`, `STATE`, `LIFECYCLE`.
- Real-UI callouts (quoted from the UI): `READY`, `STOPPED`, `CREATED`, `Start`, `Stop`, `Restart`, `Send an instruction to invoice-review`.
- Endcard: `cortex-ai.pntr.dev`, `WINDOWS DESKTOP APP` (the words "Cortex AI." and "Join the beta." come from captions c15 and c16).

## Visual grammar vs prior films

| Dimension | V1 | V2 | V3 | One Window |
|---|---|---|---|---|
| Display type | Inter 600, centered | Archivo Black, caps | Space Grotesk 700, mixed case | **JetBrains Mono 500, left, captions are the headlines** |
| Signature device | floating windows | flat jitter cards | instruction strip + rail | **three terminals closing into one outlined frame; corner tag switches `GRAPHIC` / `ACTUAL PRODUCT UI`** |
| Composition | centered | left-stacked sentences | three lanes on a rail | **copy in the upper register, device centred, real UI in a framed window** |
| Endcard | centered scaling logo | left-aligned stack | centered static lockup | **logo inside the window frame, CTA stack below** |

Fonts: `JetBrains Mono` 400/500 and `Inter` are already loaded by `src/fonts.ts`; no new font files.

## Narration status

| Beat | Text id | Engine | Result |
|---|---|---|---|
| 1 | 01-hook | not generated | no audio |
| 2 | 02-problem | not generated | no audio |
| 3 | 03-mechanism | not generated | no audio |
| 4a | 04a-proof-states | not generated | no audio |
| 4b | 04b-proof-controls | not generated | no audio |
| 5 | 05-cta | not generated | no audio |

Why, checked in the container on 2026-10-31:
- `ELEVENLABS_API_KEY` is not set.
- The network policy denies `api.elevenlabs.io:443` (403 on CONNECT), so ElevenLabs is unreachable even with a key.
- Edge TTS fallback: `speech.platform.bing.com:443` is denied the same way, and the `edge_tts` module is not installed (PyPI is reachable, the Microsoft host is not).
- Rule 4 of the brief: with neither engine reachable, stop at script + captions and do not fake audio.

To unblock, either ElevenLabs route works (`skills/cortex-commercial/references/narration.md`):
- **Route B, connector, no key needed.** The ElevenLabs connector is configured in the Claude session: `creative_list_voices` returned voices on 2026-10-31 (read-only, nothing generated). Not yet verified: that this container can download the generated audio from the host the connector returns.
- **Route A, API.** In the cloud environment's Network access, allow `api.elevenlabs.io`; add `ELEVENLABS_API_KEY` as an environment secret, optionally `ELEVENLABS_VOICE_ID`; start a new session. The voice id must come from the API or the requester, not from memory. Then:

```bash
python apps/commercial/skills/cortex-commercial/scripts/narrate.py \
  --beats apps/commercial/src/one-window/beats.json \
  --outdir apps/commercial/public/audio/voiceover/one-window
```

Generate once per beat (the script skips existing files). Test the hook take first, then re-time cues to measured durations.

## Engine for the video (decided, not built)

Remotion 4 in `src/one-window/`, with its own entry point `src/one-window/index.ts` that calls `registerRoot`, so `src/index.ts` and `src/Root.tsx` stay untouched. Composition id `CortexOneWindow`.

```bash
npx remotion render src/one-window/index.ts CortexOneWindow out/cortex-one-window-9x16.mp4
```

Why Remotion: `hyperframes-workflow.md` prefers it when the project, fonts, components and render pipeline already exist. HyperFrames would add a new package and a CDN workaround. `npm ci` already ran in `apps/commercial` (`node_modules` is git-ignored).

## Audio plan
VO from ElevenLabs (Edge TTS only as the script's automatic fallback). Score: new procedural generator (no samples), VO on top, score ducked 12-18 dB, target about -14 LUFS, no clipping.

## QA

**Not scored: no render exists.** A score would be invented. Checks done at script level:

| Check | Result |
|---|---|
| Every claim has a source | pass (table above) |
| Limitations respected | pass |
| Captions equal VO word for word | pass (checked per beat against `src/one-window/beats.json` with a throwaway script, not committed) |
| Cue frames contiguous, 0 to 839, seconds agree with frames | pass (same script) |
| Caption lines at most 15 characters | pass |
| Every caption card at least 45 frames | pass |
| Words per beat fit the beat at 2.5 words/s | pass (estimate) |
| Existing files in `apps/commercial/` modified | none |
| Secrets in files | none |

Still to do after audio: the 100-point score in `quality-control.md`, `npm run lint`, ffprobe spec check (1080x1920, 30 fps, H.264 + AAC, 28 s), a frame at the start and end of every beat, loudness (`ebur128`) and clipping (`astats`), and a phone-size read of the captions.

## Open items
1. Narration blocked by network (above).
2. `cortex-ai.pntr.dev` unverified live from this container.
3. Crop coordinates unverified visually.
4. Claim 3 names Codex and OpenCode while the proof shows only Claude Code agents (accurate per README, flagged for the requester's judgment).
