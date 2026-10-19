# CORTEX AI — "ONE DEVELOPER. A WHOLE TEAM." (V5)

## Deliverable

| File | Format | Spec |
|---|---|---|
| `out/cortex-v5-one-dev-whole-team-9x16.mp4` | 9:16 vertical master | 1080×1920, 30 fps, 33.0 s, H.264 + AAC 48 kHz stereo |

Source: `src/v5/` (new: `OneDevWholeTeam.tsx`, `theme.ts`, `layout.ts`, `ui.tsx`).
Registered as composition `CortexWholeTeam` in `src/Root.tsx` (990 frames @ 30 fps).
All prior films (V1–V4) are untouched. `out/v5-preview.mp4` is the QA preview, not the deliverable.

## Phase 1 audit (facts)

- Env: Windows, Node v24.20.0, npm 11.19.0, Remotion **4.0.534** (bundled ffmpeg/ffprobe via `npx remotion ffmpeg|ffprobe`; no system ffmpeg; bundled build has no `null` muxer encoder — audio QA done by decoding segments to WAV + Node RMS).
- **ElevenLabs**: no `ELEVENLABS_API_KEY` / `XI_API_KEY` in this environment and no MCP audio tools exposed → `scripts/generate-voiceover-v5.py` uses the project's established neural TTS fallback (**edge-tts, en-US-ChristopherNeural**, pitch −2 Hz), the same narration identity as V1.5/V4. The script auto-switches to ElevenLabs (voice ID Daniel) when a key is present.
- Brand assets reused unmodified: `public/img/logo.png` (official mark, endcard), fonts Inter / JetBrains Mono / Space Grotesk / Archivo Black (self-hosted woff2). Palette from `src/theme.ts` — exactly the master-spec values (`#0D0F0E #151816 #1C201D #2A2E2B #F2F3F2`, accent `#315C46`).
- Predecessors intentionally not repeated: V4 ("More AI. More Work?") froze a stream field into a coordination graph; V3 ("One Instruction") propagated one instruction through three lanes; V1/V2 covered drift→converge and chaos→reset. V5 introduces the **team metaphor**: independent agent terminals that only become a *team* when coordinated.

## Script (locked copy deck — every on-screen string)

| # | Time | Frames | Beat | On-screen copy |
|---|---|---|---|---|
| V5-1 | 0.0–5.0 | 0–149 | Hook: one `WORKSPACE` terminal activates, task marker `task · retry-fix` appears, copy in two beats | `YOU DON'T NEED` · `MORE HANDS.` |
| V5-2 | 5.0–12.0 | 150–359 | The team appears: hero terminal repositions; `IMPLEMENT` / `TEST` / `REVIEW` terminals enter at chosen positions, each with its own task marker | `YOU NEED` · `THE RIGHT TEAM.` |
| V5-3 | 12.0–21.0 | 360–629 | The cost: task routed to the wrong terminal (failure flash → correction), outputs pile into a `review` tray while one stays `pending`, a handoff line stops short, six markers compete — then everything holds frozen at 20.87 s | `A TEAM WITHOUT COORDINATION` · `IS JUST MORE WORK.` |
| V5-4 | 21.0–29.0 | 648–869 | The structure: terminals align under one trunk → rail → three drops; tasks dispatch in order (E3–G3–A3 landings); pending output lands; quiet flow pips keep the system alive | `ONE DEVELOPER.` · `A WHOLE TEAM.` (green period) |
| V5-5 | 29.0–33.0 | 870–989 | Brand lockup, long hold | `CORTEX` · `INTELLIGENCE, ORCHESTRATED.` · `cortex-ai.pntr.dev` |

The film never implies that AI replaces a team of human developers — the depicted agents are conceptual `IMPLEMENT/TEST/REVIEW` roles, not providers or verified workflows. No provider logos, no metrics, no unimplemented UI.

## Voiceover (measured, 48 kHz after mix)

| Line | Seconds | Starts at |
|---|---|---|
| "You don't need more hands." | 2.352 | frame 16 |
| "You need the right team." | 2.112 | frame 160 |
| "But a team without coordination is just more work." | 3.720 | frame 372 |
| "Cortex turns independent agents into one coordinated team." | 4.368 | frame 668 |
| "One developer. A whole team." | 3.744 | frame 806 (rides into endcard) |

## Visual grammar (new metaphor, same brand language)

| Device | Role |
|---|---|
| Graphite terminal cards + mono titles | one UI language for developer & agents |
| Green core task markers `task · retry-fix` (outlined square + core + mono label) | the ONE task, visible on every terminal |
| Diamond tokens on elbow routes | dispatch / correction in flight |
| Green trunk → rail → drops | the coordination structure that turns agents into a team |
| Muted `#CF7B73` failure flash | the one moment of mis-routing — green is only used purposefully |
| Frozen live clock at frame 626 | the held breath that makes the cost legible |
| Flow pips (sin-faded, 8 px) | the pipeline stays alive after the reorganisation |

## Asset manifest

| Asset | Source | Use | Status |
|---|---|---|---|
| `img/logo.png` | repo (official mark) | endcard, unmodified | verified |
| `audio/score-v5.wav` | `scripts/make-audio-v5.mjs` (deterministic, seeded) | full bed + event sounds | original |
| `audio/voiceover_v5/v5_line1..5.mp3` | `scripts/generate-voiceover-v5.py` (edge-tts fallback) | narration | generated this run |
| fonts | local woff2 | all type | OFL, self-hosted |

## Reproduce

1. `python scripts/generate-voiceover-v5.py` (ElevenLabs when keyed, edge-tts otherwise)
2. `node scripts/make-audio-v5.mjs`
3. `npx remotion render CortexWholeTeam out/cortex-v5-one-dev-whole-team-9x16.mp4 --overwrite`

## QA record

- 23 stills sampled (preview 1st pass: f60–f960; fix pass: r60/r640/r830/r860; transitions t146–t200 & t630–t700; final master f110/f830 at full res) — inspected visually.
- Defects found & fixed: hero dispatch row rendered above task rows → moved below; `review` tray header faded out during reorg (decoFade leak) → persists; competing marker (704,1290) collided with REVIEW label → moved to (240,1460); hero row type raised to 18/32 for mobile legibility; flow pips enlarged to 8 px.
- ffprobe on master: h264 1080×1920 30/1 + aac 48000 Hz stereo, duration **33.003 s**, 3.7 MB.
- Audio presence verified by decoding 3 segments to WAV and measuring RMS in Node: bed-only 0.066 → VO1 0.100 → VO5 0.109 (voice present, ducked bed, no clipping — score peak-normalized at 0.62).
- `npx tsc` and `npx eslint src` clean.
- Readable without sound: every scene carries its argument in on-screen copy (see deck above).
