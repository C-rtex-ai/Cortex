# CORTEX — "THE ARCHITECTURE OF ORDER" — PRODUCTION REPORT

Internal production title. 40 s vertical brand film, Remotion, 1080 × 1920 @ 30 fps.

## Deliverables

| Item              | Path                                                                                                                    |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Final video       | `out/cortex-architecture-of-order.mp4`                                                                                  |
| Editable source   | `src/architecture/` (registered as `ArchitectureOfOrder` in `src/Root.tsx`)                                             |
| Final audio asset | `public/audio/architecture-score.wav`                                                                                   |
| Audio generator   | `scripts/make-architecture-audio.mjs`                                                                                   |
| QA tooling        | `scripts/qa-audio.mjs`, `scripts/qa-ascii.mjs`, `scripts/qa-metrics.mjs`, `scripts/qa-probe.mjs`, `scripts/lib/png.mjs` |

## Environment facts (verified before production)

- Windows, Node v24.20.0, npm 11.19.0, Remotion **4.0.534** (rspack bundler).
- The repo has **no Three.js / react-three-fiber** installed, and Remotion 4's
  renderer does not expose an R3F path here, so the monolith is built as a
  deterministic, depth-aware **SVG scene** rendered through Remotion's own
  renderer. Depth is produced by per-layer parallax weights, occlusion and
  lighting, not by a WebGL 3D pipeline. This is the "depth-based alternative"
  allowed by the brief and is disclosed as a limitation.
- **ElevenLabs is not available in this environment**: no `ELEVENLABS_API_KEY`
  or equivalent in the environment, no ElevenLabs MCP tools exposed to this
  session (only the OpenCode tool namespace), and the locally installed
  `@remotion/elevenlabs` package is a _reader_ for previously generated ElevenLabs
  output, not a generator. The score and every sound effect were therefore
  synthesized locally and deterministically with
  `scripts/make-architecture-audio.mjs` — the same approach already used by
  `scripts/make-audio-v*.mjs` in this repository. **No part of this film is
  claimed to come from ElevenLabs.**
- Brand assets reused unmodified: `public/img/logo.png` (official mark, end
  card) and the self-hosted woff2 fonts. Palette values are taken from
  `src/theme.ts`, which already matches the master specification exactly.

## The object

One SVG scene: four static framing modules (cap, two rails, base) and nine
moving modules, all symmetric about the structural axis at x = 540 (module
coordinates are top-left based):

| Module             | Final rect (x, y, w, h) | Parked    | Frames          |
| ------------------ | ----------------------- | --------- | --------------- |
| Cap (static)       | 400, 400, 280, 60       | —         | —               |
| Left rail (static) | 400, 460, 55, 820       | —         | —               |
| Right rail         | 625, 460, 55, 820       | 700, 460  | 690 → 800       |
| Layer 1            | 477, 460, 126, 180      | 270, 460  | 20 → 90         |
| Layer 2            | 477, 640, 126, 180      | 270, 640  | 120 → 200       |
| Layer 3            | 477, 820, 126, 180      | 270, 820  | 240 → 330       |
| Axis plate (left)  | 467, 1000, 68, 280      | 300, 1000 | 350 → 470       |
| Axis plate (right) | 545, 1000, 68, 280      | 712, 1000 | 520 → 640       |
| Base plate (left)  | 414, 1440, 110, 140     | 290, 1440 | 830 → 900       |
| Base plate (right) | 556, 1440, 110, 140     | 680, 1440 | 920 → 975       |
| Base (static)      | 400, 1420, 280, 180     | —         | —               |
| **Final module**   | 515, 1280, 50, 140      | 320, 1280 | **1020 → 1060** |

The vertical axis is interrupted between y = 1280 and y = 1420: the upper
section ends, the base begins, and the final module is parked to the left of
the slot it has to fill. It slides horizontally into place and closes the
discontinuity on frame 1060 — a real geometric gap, not a lighting effect.

## Camera

Focus point + scale, interpolated with an in-out bezier; each layer is
projected with its own depth weight (`PARALLAX = 0.14`), which produces true
relative motion between layers while the camera travels.

| Frame | Focus (x, y) | Scale | Intent                                   |
| ----- | ------------ | ----- | ---------------------------------------- |
| 0     | 436, 560     | 2.70  | extreme macro                            |
| 210   | 452, 600     | 2.40  | slow drift, still macro                  |
| 480   | 505, 800     | 1.88  | lateral sweep                            |
| 780   | 540, 970     | 1.60  | recede                                   |
| 990   | 540, 1000    | 1.42  | full reveal — then completely stationary |

## Sound design

One 48 kHz / 16-bit stereo WAV, 40.000 s, deterministic and cached.

- Instrumental bed: 55 Hz foundation, an eight-second chord cycle
  (A3–C#4 / G3–B3 / F3–A3) with attack/decay shaping, a mechanical pulse grid
  that tightens from 1.0 s to 0.5 s spacing, and a low structural ostinato that
  enters at 20 s. A single `intensity()` curve (0.34 → 0.95) carries the growth
  of the film and stops dead on the impact.
- Events, all tied to the visual frames: activation at f20; contacts at
  f90, f200, f330, f470, f640, f800, f900, f975; the deep impact at f1060.
- The score is cut at 35.33 s; the impact tail ends at 35.51 s, leaving a
  ≈ 0.49 s pocket of silence and a completely silent brand card, as required.

## Validation actually performed

Because the final MP4 must be judged, not assumed, the render was inspected
with purpose-built tooling that decodes frames from the exported file
(`out/cortex-architecture-of-order.mp4`):

- Container inspection (`ffprobe`): `h264` 1080 × 1920, `r_frame_rate=30/1`,
  `nb_frames=1200`, `aac` 48 kHz stereo, `duration=40.000000`, 4 088 162 bytes.
- Frames extracted from the delivered file at 1 fps plus exact-timestamp stills
  at 34.9 s, 35.333 s, 35.6 s, 36.0 s and the last frame.
- `scripts/qa-metrics.mjs` on full-resolution stills: silhouette bounding box,
  centre against the frame centre, and a mirror-difference score across the
  vertical axis.
  - frame 1060 (the impact frame): silhouette centre x = 539.5 against a frame
    centre of 540; mirror difference 0.17 — the completed structure is centred
    and symmetric.
  - frame 990 (before the final movement): silhouette centre x = 490.5 — the
    parked final module makes the composition deliberately asymmetric, exactly
    the "exterior composed, interior unfinished" contrast.
- Row scans through the axis at the gap height:
  - frame 1047 (00:34.90, module still travelling): the fin occupies x 467–538,
    visibly in motion toward the slot;
  - frame 1060 (00:35.333, impact): the fin is seated at x 504–575, centred on
    the axis at x = 540 — the gap is closed exactly on the impact frame;
  - frame 1068 (00:35.60): byte-identical segment (x 504–575) — no settling,
    no secondary movement, no drift.
- Brand card stillness: the frames at 36.0 s and at the end of the file have an
  identical content bounding box (x 224–844, y 551–1067) on background
  luminance 13.6 (`#0D0F0E`) — no animation, no fade, no residue.
- Audio decoded back out of the delivered MP4:
  - 34.0–36.5 s segment: bed at ≈ −30 dBFS RMS, impact peak 23 574 in the
    35.0–35.5 s bucket (the impact lands on frame 1060 = 00:35.333), tail gone
    by 35.51 s;
  - 36.0–39.95 s segment: complete digital silence (all buckets −∞, last
    audible sample 0.000 s) — the brand card is silent, and the pocket of
    silence between the end of the impact and the cut is ≈ 0.49 s.
- Source-level checks: `npx tsc` clean, `npx eslint src` clean, `prettier
--check` clean on the new files.

## Defects found during production and fixed

1. The camera wrapper rendered no children, so the first proof render was an
   empty void. Fixed by computing the projection inside the SVG instead.
2. Module coordinates were authored top-left but drawn centred, shifting the
   whole architecture by half a module. Fixed and re-verified numerically.
3. The architecture was asymmetric (channel off-centre), which broke the
   required centred final composition. Geometry rebuilt symmetric about x = 540.
4. The first score was dynamically flat and its impact tail bled under the
   brand card. Rewritten with a real intensity build and a tight, cut impact.
5. Scenes 1 and 3 contained several seconds of dead air; the chain was
   re-timed and two symmetric module pairs were added so every scene carries
   readable, staggered movement.

## Known limitations

- No WebGL 3D rendering: the monolith is a layered SVG scene with per-layer
  parallax. Motion, occlusion and lighting are coherent and deterministic, but
  the shading is stylised rather than physically based.
- The music is synthesized by script, not by ElevenLabs (see above).
- Automatic visual diffing is done with numeric silhouette/mirror metrics and
  ASCII luminance maps, not with human eye review of the frames.
