# CORTEX AI — "NOT ANOTHER AI." Commercial · Production Notes

## Deliverables (in `out/`)

| File | Format | Spec |
|---|---|---|
| `cortex-not-another-ai-16x9.mp4` | 16:9 master | 1920×1080, 30 fps, 30.0 s, H.264 + AAC |
| `cortex-not-another-ai-9x16.mp4` | 9:16 social master | 1080×1920, 30 fps, 30.0 s, H.264 + AAC |

Prior renders (`CortexCommercial.mp4`, `cortex-commercial.mp4`) are superseded.

## Script / Storyboard (900 frames @ 30 fps)

| # | Frames | Time | Beat | On-screen copy |
|---|---|---|---|---|
| 1 | 0–105 | 0.0–3.5 s | Hook: darkness → provocation → payoff + agent chips | "NOT ANOTHER AI." → "You already run powerful agents." + CLAUDE CODE / CODEX / OPENCODE READY chips |
| 2 | 105–210 | 3.5–7.0 s | Problem: fragmented agent windows drift, then collapse | "Several agents means managing several of everything." → "One window per agent. You are the switchboard." |
| 3 | 210–330 | 7.0–11.0 s | Turning point: wireframe mark resolves into Cortex logo | "CORTEX — A control plane between you and your agents." |
| 4 | 330–510 | 11.0–17.0 s | Product reveal: real Cortex Agents screenshot, slow push-in | "One interface. Multiple AI agents." + "START · STOP · RESTART · INSTRUCT" |
| 5 | 510–660 | 17.0–22.0 s | Orchestrated execution: three agent lines converge into one hub | "Output and state, in one place." |
| 6 | 660–795 | 22.0–26.5 s | Statement over faint mark | "Cortex manages agents, not terminals." |
| 7 | 795–900 | 26.5–30.0 s | Brand moment / endcard: logo, slogan, follow line | "CORTEX — Intelligence, orchestrated. — FOLLOW CORTEX AS IT DEVELOPS" |

Audio: `public/audio/score.wav` (generated via `scripts/make-audio.mjs`), full-timeline bed.

## Assets used (all local, no stock, no AI-fabricated UI)

- `public/img/logo.png` — real Cortex logo (5-node mark), used as-is, never redrawn.
- `public/img/screen-agents.png` — genuine Cortex desktop Agents screenshot (agent cards, statuses, live terminal text).
- `public/img/screen-processes.png` — genuine product screenshot (available; Scene 4 uses screen-agents).
- `public/audio/score.wav` — original synthesized score (no licensed music; safe to publish).
- Fonts: Inter + JetBrains Mono (local woff2 in `public/fonts`, loaded via `src/fonts.ts`).
- Agent labels (Claude Code / Codex / OpenCode) are neutral typographic chips, not provider logos. No partnerships implied. No metrics, testimonials, URLs, or handles invented.

## Production method

- Primary: **Remotion 4.0.534** (`src/Commercial.tsx`, `src/Root.tsx`, `src/scenes/`, `src/components/`, `src/theme.ts`). Deterministic React composition, no video-generation services.
- 16:9 master: `npx remotion render CortexCommercial out/cortex-not-another-ai-16x9.mp4 --overwrite`
- 9:16 master: FFmpeg letterbox of the 16:9 render onto a solid `#0D0F0E` (brand bg) canvas — no cropping, all text/UI fully visible:
  `ffmpeg -i <16x9> -filter_complex "color=#0D0F0E:s=1080x1920:d=31:r=30[bg];[0:v]scale=1080:-2[fg];[bg][fg]overlay=(W-w)/2:(H-h)/2:shortest=1:format=yuv420[v]" -map "[v]" -map 0:a -c:v libx264 -crf 18 -preset medium -c:a aac -b:a 160k <9x16>`
- QA: extracted frames at 1 s (hook), 3 s (payoff+chips), 12 s (product), 24 s (statement), 29 s (endcard) + vertical 12 s; verified stream specs (resolution, fps, duration, audio present) for both outputs.

## Known limitations / next steps

1. The 9:16 master is a seamless letterbox adaptation, not a reframed vertical edit. A native 1080×1920 Remotion composition (re-laid-out scenes) would fill the frame better — recommended before paid promotion.
2. No Remotion skill was installed in the environment (checked `.claude/`, `.agents/`, project tree); worked from Remotion 4.0 official patterns already established in this repo.
3. `screen-processes.png` is unused in the current cut; candidate for an extended 45 s version.
4. Suggested publish step: upload the 9:16 master as the social cut; keep the 16:9 for YouTube/landing.
