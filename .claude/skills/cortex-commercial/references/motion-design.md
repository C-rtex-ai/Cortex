# Motion Design

Reference implementations: `apps/commercial/src/v3/` (best current), `apps/commercial/src/v2/`, `apps/commercial/src/theme.ts` (`ease`, `ramp`, `SAFE`).

## Principles
- **Show consequence, not decoration.** Each motion is the visible result of the previous one (instruction -> dispatch -> lanes -> completion).
- One signature device per film (a pinned strip, a rail, a thread). Do not stack devices.
- Hierarchy: one focal element per beat; everything else dims (opacity .35-.5) or stills.
- Restraint: slow draws and slides, one settle per beat. No bounces, shakes, glows, lens flares, particle bursts.
- Distinct from prior films: check the grammar table in `apps/commercial/PRODUCTION-V3.md` and change at least type treatment, signature device and composition.

## Timing (30 fps)
- Entrance 12-20 frames, `ease.arrive`. Exits 8-12 frames, `ease.out`. Scene hold >= 45 frames for any text card (read time ~ words/3 s + 0.5 s).
- Cuts on audio accents when scoring; transitions <= 12 frames.
- Text and key device present at frame 0; no black lead-in.

## Layout (1080x1920)
Safe area: keep copy between y=250 and y=1520; side margin >= 80. Left-aligned display type reads as engineering; centre only the end lockup.

## Type
Display >= 96 px, 2-line stacks; mono labels 28-34 px uppercase with letter-spacing; UI text never below 24 px. Contrast >= 4.5:1 on `bg`.

## Product shots
Use real captures only (`public/img/screen-agents.png`). Push-in <= 6% scale over the beat. Label with `ACTUAL PRODUCT UI`. Crop away stale regions (see asset-library).

## Audio-visual sync
Score in 4/4 or free-time; place ticks on dispatch moments. See `apps/commercial/scripts/make-audio-v3.mjs` for a generated-score pattern (procedural, no samples, no licensing issue).

## Performance
Avoid per-frame blur on large layers and huge box-shadows; they slow renders and flicker. Prefer opacity/transform.
