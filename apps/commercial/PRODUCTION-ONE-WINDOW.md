# CORTEX AI — "ONE WINDOW" (vertical commercial, 9:16)

**Status (2026-10-31): silent captioned cut rendered, waiting for the requester's approval. No audio yet, by design.** Narration and score are generated only after approval (skill rule 7), so this film has no audio track and nothing here pretends otherwise. The cut is `out/cortex-one-window-9x16-silent.mp4` (git-ignored; see [Engine for the video](#engine-for-the-video-built)).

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
| 3 Mechanism | The three terminals slide together, the outlined frame (the signature device) draws around them, then their gaps close so they become three rows of one window, as tall as the real-UI frame | `GRAPHIC` |
| 4a Proof: states | Hard cut at frame 426, inside the same frame, to the real agent cards. A ring sweeps the four cards, then rings and large labels sit on the state lines: `READY`, `READY`, `STOPPED`, `CREATED`. Push-in 2 percent | `ACTUAL PRODUCT UI` |
| 4b Proof: controls | Cross-fades between three crops of the real console, each with one ring: the `Start` `Stop` `Restart` buttons, the output text, the composer (`Send an instruction to invoice-review`). The words are in the capture itself, so there are no overlay labels | `ACTUAL PRODUCT UI` |
| 5 Brand + CTA | The last crop fades into the unmodified `logo.png` inside the window frame (the product tag stays until the crop is gone, frame 730); `cortex-ai.pntr.dev` and `WINDOWS DESKTOP APP` sit below. The frame outline is the loop echo of the opening | none after frame 730 |

### Crops of `public/img/screen-agents.png` (2880x1800 original), checked visually
Source of truth: `REGIONS` in `src/one-window/config.ts`. None includes the sidebar (inert items, `v0.1.0`) or the header row, and each is drawn at a uniform scale with no stretch.
- Cards: x 410, y 190, 1740x1265. The first plan (x 420, 1720 wide) clipped the card borders under the push-in; the region was widened and the push cut to 2 percent.
- Console buttons: x 2160, y 0, 720x462 (cut before the next text line so none is half-clipped).
- Console output: x 2160, y 230, 720x462.
- Composer: x 2160, y 1338, 720x462.

### Copy deck (every on-screen string, listed once)
- Captions c01-c16 (table above).
- Labels: `GRAPHIC`, `ACTUAL PRODUCT UI`.
- Graphic terminal titles: `CLAUDE CODE`, `CODEX`, `OPENCODE`; graphic row marks: `PROCESS`, `STATE`, `LIFECYCLE`.
- Real-UI callouts (quoted from the UI, only on the small card grid): `READY`, `STOPPED`, `CREATED`. The console crops are large enough to read, so they carry rings only.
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
| 1 | 01-hook | not generated | deferred until approval |
| 2 | 02-problem | not generated | deferred until approval |
| 3 | 03-mechanism | not generated | deferred until approval |
| 4a | 04a-proof-states | not generated | deferred until approval |
| 4b | 04b-proof-controls | not generated | deferred until approval |
| 5 | 05-cta | not generated | deferred until approval |

Why: the requester asked for audio last, after approving the silent cut (skill rule 7). Route status, checked on 2026-10-31 for when that time comes:
- Route A (API): `ELEVENLABS_API_KEY` is not set, and the network policy denies `api.elevenlabs.io:443` (403 on CONNECT).
- Edge TTS: `speech.platform.bing.com:443` is denied the same way and `edge_tts` is not installed.
- Route B (connector): configured, and `creative_list_voices` works. One generation attempt for beat 1 was refused by ElevenLabs ("free generations are busy right now"): nothing started and nothing was charged. An empty flow, `1K8QHLHuCf7CSpH2LcCb` ("Cortex One Window - voiceover"), exists in the requester's ElevenLabs workspace and can be reused. Planned voice, taken from the connector's own voice list: Noah - Engaging American Ads & News Pro (`eY7L7u95SA4iCJN5wCSV`), model `eleven_v4`.

After approval, either ElevenLabs route works (`skills/cortex-commercial/references/narration.md`):
- **Route B, connector, no key needed.** The ElevenLabs connector is configured in the Claude session: `creative_list_voices` returned voices on 2026-10-31 (read-only, nothing generated). Not yet verified: that this container can download the generated audio from the host the connector returns.
- **Route A, API.** In the cloud environment's Network access, allow `api.elevenlabs.io`; add `ELEVENLABS_API_KEY` as an environment secret, optionally `ELEVENLABS_VOICE_ID`; start a new session. The voice id must come from the API or the requester, not from memory. Then:

```bash
python apps/commercial/skills/cortex-commercial/scripts/narrate.py \
  --beats apps/commercial/src/one-window/beats.json \
  --outdir apps/commercial/public/audio/voiceover/one-window
```

Generate once per beat (the script skips existing files). Test the hook take first, then re-time cues to measured durations.

## Engine for the video (built)

Remotion 4 in `src/one-window/` (`config.ts` holds the cues and crops as data, `parts.tsx`, `OneWindow.tsx`, `Root.tsx`), with its own entry point `src/one-window/index.ts` that calls `registerRoot`, so `src/index.ts` and `src/Root.tsx` stay untouched. Composition id `CortexOneWindow`, 840 frames.

```bash
cd apps/commercial
npx remotion render src/one-window/index.ts CortexOneWindow out/cortex-one-window-9x16-silent.mp4 \
  --browser-executable=/opt/pw-browsers/chromium --codec=h264 --image-format=png --pixel-format=yuv420p
```

`--browser-executable` points at the container's installed Chromium (Remotion cannot download its own here). `--image-format=png --pixel-format=yuv420p` give `yuv420p`; the project config renders JPEG frames, which produced `yuvj420p`. Both are CLI flags, so `remotion.config.ts` is untouched. A render takes about 90 s. The MP4 is in `out/`, which git ignores.

Why Remotion: `hyperframes-workflow.md` prefers it when the project, fonts, components and render pipeline already exist. HyperFrames would add a new package and a CDN workaround. `npm ci` already ran in `apps/commercial` (`node_modules` is git-ignored).

## Audio plan
After the silent cut is approved: VO from ElevenLabs (Edge TTS only as the last resort), then re-time the cues in `config.ts` to the measured speech. Score: new procedural generator (no samples), VO on top, score ducked 12-18 dB, target about -14 LUFS, no clipping.

## QA

### Pass 1: silent cut (my own assessment, for the requester's approval)

| Check | Result |
|---|---|
| ffprobe, final file | H.264 High, `yuv420p`, 1080x1920, 30 fps, 840 frames, 28.000 s, video stream only, 2.1 MB |
| eslint `src/one-window` | pass |
| tsc | 0 errors in `src/one-window`. 26 errors exist in `src/beta/` (`Easing.outBack` and `outCubic` are missing from the installed Remotion); they are not mine and untouched, so `npm run lint` for the whole project fails independently of this film |
| Frames inspected | final render: start and end of all 6 beats, plus frame 545 at full size. Previous render: 12 mid-beat frames |
| Rendered captions vs VO and doc table | pass: `config.ts`, this doc and `beats.json` agree (throwaway script, not committed) |
| Caption lines at most 15 characters, cards at least 45 frames, cues contiguous 0-839 | pass |

**Blockers: none found.**
- Claims: every string drawn is in the claim table or the copy deck.
- UI: crops checked at full size, with no sidebar, no `v0.1.0` and no stale region. The product tag covers every frame where real UI is visible (426-730); `GRAPHIC` covers 0-425.
- Secrets, personal data, invented URLs: none. The URL is the requester's.
- Existing files modified: none.
- Safe area: copy sits between y 262 and y 1440. The frame outline is at x 60, a device rather than copy (the copy margin is 80). Spelling checked.

Provisional score (Audio is not scored yet):

| Area | Pts | Mine | Note |
|---|---|---|---|
| Hook | 20 | 15 | Text and motion on frame 0, but the sentence only completes at 3.5 s; the tension is carried by the three separate terminals |
| Message clarity | 15 | 13 | A viewer can restate it: Cortex puts Claude Code, Codex and OpenCode in one window |
| Truthfulness | 15 | 14 | Everything sourced; one flagged caveat (claim 3 vs the Claude-only proof) |
| Product proof | 10 | 8 | Real, labelled, relevant; the card grid text is small, so the callouts carry the states |
| Pacing | 10 | 8 | Something new at least every 1.5 s, except about 2.3 s in beat 2 where only the typing moves |
| Visual/brand | 10 | 8 | Tokens, a mono display distinct from V1-V3, unmodified logo; the lower third is empty (platform UI zone) |
| CTA/ending | 10 | 7 | One real action, legible, about 3 s on screen; URL unverified live; loop echo is partial |
| Audio | 10 | - | Not scored |
| **Total** | 90 | **73** | |

Weakest areas: hook (15/20) and CTA (7/10). Clearing 85/100 after audio would need audio at 10/10 and about 2 more points elsewhere, so tightening the hook and the CTA before narration is worth doing if the requester agrees.

### Pass 2: after audio
Not done. Full score out of 100, loudness (`ebur128`), clipping (`astats`), ffprobe with video + aac, a phone-size read of the captions, and the frames re-checked once the cues are re-timed.

## Open items
1. Waiting for approval of the silent cut; audio comes after.
2. `cortex-ai.pntr.dev` is unverified live from this container.
3. Claim 3 names Codex and OpenCode while the proof shows only Claude Code agents (accurate per README, flagged for the requester's judgment).
4. Narration: route A is blocked by network and a missing key; route B is configured but ElevenLabs once reported free generations busy, and downloading the generated audio into this container is unverified.
5. 26 existing tsc errors in `src/beta/`, unrelated to this film.
