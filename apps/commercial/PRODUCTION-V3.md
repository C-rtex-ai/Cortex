# CORTEX AI — "NOT ANOTHER AI" · CREATIVE RESET V3 ("ONE INSTRUCTION")

## Deliverable (new file, V1 + V2 preserved)

| File | Format | Spec |
|---|---|---|
| `out/cortex-v3-one-instruction-9x16.mp4` | 9:16 vertical master | 1080×1920, 30 fps, ~30 s, H.264 + AAC |

Source: `src/v3/` (new). Registered as composition `CortexDispatch` in `src/Root.tsx`.
V1 (`src/Commercial.tsx`, `CortexCommercial`) and V2 (`src/v2/`, `CortexReset`) untouched.

## Phase 1 audit (facts)

- Env: Windows, Node v24.20.0, npm 11.19.0, Remotion **4.0.534** (incl. bundled ffmpeg/ffprobe via `npx remotion ffmpeg|ffprobe`). No system ffmpeg — bundled build is used.
- Previous renders inspected (frames extracted at 12 timestamps for V2, 8 for V1):
  - V1 `CortexCommercial.mp4` 1920×1080: centered Inter headlines, drifting windows collapse, wireframe→logo reveal, converging lines into a hub, centered scaling logo endcard.
  - V2 `cortex-reset-v2-9x16.mp4` 1080×1920, 30.00 s, h264+aac: all-caps Archivo Black left-aligned sentences, mono kickers + hairline at top, flat square cards with quantized jitter, pause card, grid reframe, three hard-cut screenshot crops, bottom rules stack, left-aligned endcard.
- Product truth (verified in `apps/desktop/ui` source + ADR 0011):
  - Screens that exist: **Agents, Tasks, Processes, MCP**. Sidebar marks `Context, Resources, Events, Tools, Skills, Hooks, Behaviours` are inert — never shown.
  - Real strings used on screen: `New agent`, `Hide console`, `Start/Stop/Restart`, `Send an instruction to <agent>`, `Enter to send`, `Send`, `context: workspace`, `Instruct the orchestrator`, agent line `READY · Claude Code · billing-service`, states `READY/STOPPED/CREATED/…`, table columns `PID · PPID · Command · Owner · Kind · Started · Memory`.
  - Runtimes in code: Claude Code, Codex, OpenCode. No provider logos used.
  - Screenshots: `public/img/screen-agents.png`, `screen-processes.png` (2880×1800). `screen-processes.png` right panel says `The orchestrator is not available yet.` (stale vs ADR 0011) → **that region is never shown**; only the agents screen is used.
  - No Tasks screenshot exists → the task/status story is told with **explicitly graphic** lane devices (outlined chips, mono), never passed off as UI. Product shots are labelled `ACTUAL PRODUCT UI`.
- Logo: `public/img/logo.png` (1024×1024, white mark) — used unmodified as an image layer.
- Fonts available locally (OFL, self-hosted): Inter, JetBrains Mono, Space Grotesk, Archivo Black. **V3 switches display face to Space Grotesk 700 mixed-case** (V2 was Archivo Black all-caps).

## Phase 2 — concepts considered (3, materially different)

1. **THE SPLIT** — one held split-screen: left half = many windows degrading, right half = Cortex; ends when the left collapses. Judged: strong contrast, but "before/after split" is a common app-ad device and still frames the story around *chaos vs calm* like V2.
2. **COUNT** — numeric escalation: `12 windows → 7 terminals → 1 screen`, numerals as the protagonist. Judged: very legible on mobile, but thin narrative; risks feeling like a stat gimmick without product depth.
3. **ONE INSTRUCTION** (selected) — causal chain: a single instruction is sent once, and every shot is its *consequence* propagating (instruction → assignment → parallel lanes → one lane fails → real product proof → completion → brand). The instruction is the protagonist; a pinned instruction strip anchors the whole film.

Selection: concept 3 is the only one whose *narrative structure* (causal propagation of one object) differs from V2's structure (independent editorial statements in sequence) and V1's structure (drift → collapse → converge). It is also the most product-truthful (it mirrors the real orchestrator → objective → agents loop) and ends circularly on the product's own composer.

## Script (locked copy deck — every on-screen string)

| # | Time | Frames | Beat | On-screen copy |
|---|---|---|---|---|
| V3-1 | 0.0–3.0 | 0–89 | Hook: rule + sentence already on frame; instruction strip rises; Send arms green; thread starts | kicker `INSTRUCTION — 1 OF 1` · `One instruction.` · strip `fix the flaky retry in webhooks` + `Send` · label `ORCHESTRATOR · WORKSPACE` |
| V3-2 | 3.0–8.0 | 90–239 | Dispatch: thread rises to a rail, three drops, lane headers, streaming log lines | kicker `01 — DISPATCH` · `One line in.` / `Three agents out.` · lanes `agent-01 · build`, `agent-02 · review`, `agent-03 · migrate` · label `OBJECTIVE · RUNNING` |
| V3-3 | 8.0–11.0 | 240–329 | Break: middle lane fails, others dim and slow, motion settles | kicker `02 — BREAK` · `One fails.` / `The thread holds.` · chip `FAILED` |
| V3-4 | 11.0–17.0 | 330–509 | Product 01: authentic Agents crop (invoice-review card + real terminal text) | `● ACTUAL PRODUCT UI — 01` · `Every agent.` / `One screen.` · `state · output · runtime` |
| V3-5 | 17.0–21.0 | 510–629 | Product 02: authentic Console panel (READY, Start/Stop/Restart, live output, instruction composer) | `● ACTUAL PRODUCT UI — 02` · `Start.` / `Instruct.` / `Watch.` · `console · output · cancel` |
| V3-6 | 21.0–26.0 | 630–779 | Resolution: lanes return, statuses flip to `COMPLETED` (lane 02 via `RETRY`), thread pulses | kicker `03 — RESOLUTION` · `Send once.` / `Watch everything.` · label `OBJECTIVE · COMPLETED` |
| V3-7 | 26.0–30.0 | 780–899 | Brand: static lockup, exact logo asset, long hold | `CORTEX AI` · `NOT ANOTHER AI.` · `INTELLIGENCE, ORCHESTRATED.` |

All lines verified for spelling; no metrics, testimonials, URLs, handles, provider logos, or unimplemented controls.

## Visual grammar (deliberately unlike V1 and V2)

| Dimension | V1 | V2 | V3 |
|---|---|---|---|
| Display type | Inter 600, centered, sentence case | Archivo Black, all-caps, left | **Space Grotesk 700, mixed case, left, 2-line stacks** |
| Signature device | floating windows | flat jitter cards + top kicker/hairline | **pinned instruction strip + right-edge thread → top rail → three drops** (wiring motif) |
| Motion | smooth push-ins, converging lines | hard cuts, quantized jitter, snaps | **slow draws, slides, continuous log streaming, one settle** |
| Composition | centered | left-stacked sentences | **three vertical lanes on a rail; copy in upper register; device pinned at bottom** |
| Product shot | centered push-in | 3 hard asymmetric crops | **2 large deliberate windows (agent card, console panel), slow push + horizontal push transitions** |
| Endcard | centered scaling logo | left-aligned stack | **centered static lockup: mark → wordmark → rule → two mono lines** |
| Sound | drone + pads + riser + reverb bells | dry knocks, polyrhythm, near-silence | **breathing filtered-noise bed + 3-note ostinato + soft dispatch ticks + ascending resolve motif** |

Shared with prior films (intentional brand continuity only): palette values from `src/theme.ts`, the real logo file, the real screenshots.

## Asset manifest

| Asset | Source | Use | Status |
|---|---|---|---|
| `img/logo.png` | repo (real Cortex mark, 1024²) | endcard, unmodified | verified, reused |
| `img/screen-agents.png` | repo (authentic 2880×1800 capture) | V3-4 agent-card crop, V3-5 console crop | verified, reused |
| `img/screen-processes.png` | repo | **not used** (stale orchestrator string in right panel) | documented |
| `audio/score-v3.wav` | generated by `scripts/make-audio-v3.mjs` | full bed | original, self-generated |
| fonts | existing local woff2 (Inter, JetBrains Mono, Space Grotesk) | all type | OFL, self-hosted |

Cropped in-composition via `overflow:hidden` windows + uniform scale (no non-uniform stretching). No generated imagery; no external URLs at render time.

## Reproduce

1. `node scripts/make-audio-v3.mjs`
2. `npx remotion render CortexDispatch out/cortex-v3-one-instruction-9x16.mp4 --overwrite`

## QA

Recorded in the final section after the render + review loop (frames sampled every whole second, all scene boundaries, headline midpoints; automated stream/decode checks via bundled ffprobe/ffmpeg).
