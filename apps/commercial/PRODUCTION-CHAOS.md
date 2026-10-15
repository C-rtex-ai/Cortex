# CORTEX — "DON'T FEED THE CHAOS" · MASTER PRODUCTION DELIVERABLE

## 1. Master Deliverable

| File | Format | Spec | Status |
|---|---|---|---|
| `out/cortex-dont-feed-the-chaos.mp4` | 16:9 Master Commercial | 1920×1080, 30 FPS, 35.0 s (1050 frames), H.264 + AAC 48kHz Stereo | **Verified & Rendered** (9.4 MB) |

- **Composition ID**: `CortexDontFeedTheChaos` in `src/Root.tsx`
- **Source Directory**: `src/chaos/`
  - `CortexDontFeedTheChaos.tsx` (Timeline orchestration & audio mix)
  - `theme.ts` (Official palette, typography, easings)
  - `fonts.ts` (OFL self-hosted font registrations)
  - `components/TerminalWindow.tsx` (2.5D procedural terminal with status pills, header controls, realistic graphite depth)
  - `scenes/Scene1Opening.tsx` (0.0s – 4.5s: The lone task, blinking cursor, keystrokes)
  - `scenes/Scene2Multiplication.tsx` (4.5s – 11.0s: Escalating window multiplication, collisions, agent status tags)
  - `scenes/Scene3TabMonster.tsx` (11.0s – 18.5s: The mechanical Tab Monster, spawner arms, [X] click-split, deadpan freeze)
  - `scenes/Scene4CortexTransformation.tsx` (18.5s – 27.0s: Deep forest green Cortex monolith entry, origami folding, modular orchestrator lanes)
  - `scenes/Scene5BrandReveal.tsx` (27.0s – 35.0s: Cortex emblem reveal, tagline lockup, URL, resolve chord)

---

## 2. Creative Concept & Positioning

- **Positioning**: **NOT ANOTHER AI.**
- **Value Proposition**: Cortex brings order and coordination to coding agents, developer CLIs, and tools.
- **Narrative Arc**:
  $$\text{Curiosity (One Task)} \longrightarrow \text{Escalation (Multiplication)} \longrightarrow \text{Absurdity (The Tab Monster)} \longrightarrow \text{Recognition (Deadpan Freeze)} \longrightarrow \text{Satisfaction (Origami Transformation)} \longrightarrow \text{Brand Recall (Cortex)}$$
- **Tagline**: **DON'T FEED THE CHAOS. ORCHESTRATE IT.**
- **Punchline**: *"And somehow, you're not building software."*

---

## 3. Brand Palette & Visual Grammar

- **Background**: `#0D0F0E` (Graphite black)
- **Surfaces**: `#151816` (Deep matte surface), `#1C201D` (Elevated header), `#2A2E2B` (Precision border)
- **Primary Text**: `#F2F3F2` (Clean chalk white)
- **Brand Green**: `#315C46` (Deep forest green — visual symbol of order)
- **Emerald Accent**: `#3DD68C` (Circuit traces, active status, focus glow)
- **Terminal Accents**: `#E05666` (Red error/close target), `#E6C07B` (Yellow wait/warning), `#98C379` (Green success)
- **Typography**: Space Grotesk 700 (Headlines), JetBrains Mono (Terminal & technical copy), Inter (Badges & descriptions).

---

## 4. Audio Architecture & Voiceover Manifest

Audio is produced with a dual-layer approach:

### A. Neural Voiceover Narration
Generated via neural voice synthesis (`en-US-ChristopherNeural`, deep authoritative tech narrator tone):
1. `scene1_task.mp3` (f=40): *"It started with one task."*
2. `scene2_agents.mp3` (f=150): *"Then one agent. Then another."*
3. `scene3_army.mp3` (f=360): *"Now you're managing a small army of very talented tabs."*
4. `scene3_software.mp3` (f=480): *"And somehow, you're not building software."*
5. `scene4_orchestrate.mp3` (f=585): *"Don't feed the chaos. Orchestrate it."*
6. `scene5_cortex.mp3` (f=840): *"Cortex. Not another A.I."*

### B. Custom Synthesized Sound Design & Musical Score (`chaos-score.wav`)
Generated procedurally by `scripts/make-audio-chaos.mjs` (48 kHz 16-bit stereo):
- **Scene 1 (0–4.5s)**: Analog room tone, precise mechanical keystrokes, terminal spring snap.
- **Scene 2 (4.5–11.0s)**: Escalating ratchet clicks, servo pans, cascading window collision thumps.
- **Scene 3 (11.0–18.5s)**: Mechanical monster assembly latch, rhythmic footstep stomps, cursor [X] click-split error burst, and a dead cutoff to near-silence during the freeze stare.
- **Scene 4 (18.5–27.0s)**: Sub drop & harmonic chime on monolith entrance, rapid origami snap clicks as windows dock into columns.
- **Scene 5 (27.0–35.0s)**: Rich, warm, majestic resolve chord (A major 9th: A2, E3, A3, C#4, E4, G#4) with long analog decay.

---

## 5. Reproduction Instructions

To re-generate all audio and render the master video from scratch:

```bash
# 1. Generate Voiceover narration clips
python scripts/generate-voiceover.py

# 2. Synthesize custom score & SFX
node scripts/make-audio-chaos.mjs

# 3. Typecheck & lint validation
npm run lint

# 4. Render master MP4
npx remotion render CortexDontFeedTheChaos out/cortex-dont-feed-the-chaos.mp4 --pixel-format=yuv420p --overwrite
```
