# Production report — "MORE AGENTS. ONE DIRECTION."

Composition `CortexMoreAgentsOneDirection` · `src/v6/` · 1080 × 1920 · 30 fps ·
900 frames = 30.000 s.

Deliverable: `out/cortex-more-agents-one-direction.mp4` (11 327 151 bytes).

Every number in this document was measured from that file, not estimated. The
commands that produced them are in the "Verification" section.

---

## 1 · Container

```
node scripts/qa-v6-probe.mjs out/cortex-more-agents-one-direction.mp4
```

| Check | Expected | Measured | Result |
| --- | --- | --- | --- |
| Resolution | 1080 × 1920 | 1080 × 1920 | PASS |
| Frame rate | 30 fps | 30/1 | PASS |
| Frame count | exactly 900 | 900 | PASS |
| Picture duration | 30.000 s | 30.000 s | PASS |
| Stray frames past 900 | none | none | PASS |
| Audio track | AAC 48 kHz | aac 2 ch 48000 Hz | PASS |
| Audio covers programme | ≥ 30.000 s | 30.016 s | PASS |
| Container duration | 30 s | 30.016 s | PASS |

**On the 30.016 s.** The AAC encoder inserts 768 priming samples (16 ms) at the
head of the stream, which `ffprobe` counts into the container duration. The
picture is exactly 900 frames / 30.000 s and the audio programme runs to
29.671 s, inside it. There is no clipped content and no black tail.

---

## 2 · Mix

```
node scripts/qa-v6-mix.mjs out/cortex-more-agents-one-direction.mp4 \
  public/audio/score-v6.wav public/audio/voiceover_v6/trim/v6_11_explore.wav
```

| Measure | Value |
| --- | --- |
| True peak | **−1.64 dBFS** |
| Samples at or above −0.02 dBFS | **0** |
| Overall RMS | −19.30 dBFS |
| Last moment above −58 dBFS | 29.671 s |

### Level envelope

| Window | RMS |
| --- | --- |
| narration lead-in 0.00–0.20 s | −20.13 dBFS |
| **held breath 15.60–15.90 s** | **−116.71 dBFS** |
| reveal impact 16.00–16.50 s | −13.56 dBFS |
| narration running 16.50–17.50 s | −20.64 dBFS |
| score only 19.00–21.00 s | −16.46 dBFS |
| proof hold 21.93–22.86 s | −16.37 dBFS |
| resolved tail 28.00–29.90 s | −32.86 dBFS |

### Balance (derived from the stems and the composition's gains)

| Element | Level |
| --- | --- |
| score stem, narration window | −11.73 dBFS |
| score in mix, ducked | −28.56 dBFS |
| voice stem | −22.42 dBFS |
| voice in mix | −21.59 dBFS |
| **voice over ducked bed** | **+7.0 dB** |

### Checks

| Check | Result |
| --- | --- |
| Audio covers the full 30.000 s programme | PASS — 30.016 s |
| Nothing clipped | PASS — 0 samples |
| Held breath is silent (< −50 dBFS) | PASS — −116.7 dBFS |
| Breath is ≥ 20 dB under the reveal | PASS — −103.2 dB |
| Score steps back for the narration (≥ 3 dB) | PASS — −4.2 dB |
| Programme runs to the end | PASS — 29.67 s |
| Narration leads the score bed by ≥ 6 dB | PASS — +7.0 dB |

### How the breath was made exact

The score's macro shape (`SCORE_SHAPE` in `src/v6/timeline.ts`) drops from 1.0
to 0.006 across frames **430 → 462 → 466**, holds at 0.006 through 478 and
returns to 1.0 on 480.

Cutting on 466 rather than 468 is deliberate. The AAC encoder rings down over
the first ~20 ms after a step; a step at 468 would leave that ring-down
*inside* the breath window. Cutting at 466 puts the entire ring-down on frames
466–467, so frames 468–477 are true digital silence.

This was verified with the script's fine-envelope mode, which measures at
50 ms resolution:

```
node scripts/qa-v6-mix.mjs out/cortex-more-agents-one-direction.mp4 --profile
```

The envelope shows −∞ from 15.60 s, the AAC ring-down spike across the
467 → 468 boundary (−44.3 dB, 20 ms only), and the score returning from
15.95 s as `SCORE_SHAPE` ramps back up at frame 478. The QA window is
therefore measured over **15.60–15.90 s** — strictly inside the silence, and
stopping short of 478 where the ramp begins. Duration: **0.40 s**, inside the
~0.35 s target and well inside the 0.5 s ceiling.

### Gains

Read out of `src/v6/timeline.ts` by the QA script, so the report cannot drift
from the mix:

| Constant | Value |
| --- | --- |
| `SCORE_BASE` | 0.60 |
| `VOICE_DUCK` | 0.24 |
| `VOICE_GAIN` | 1.10 |
| `SFX_GAIN` | 0.85 |

`VOICE_GAIN` is capped at 1.10 because the loudest stem,
`v6_07_parallel.wav`, peaks at −2.15 dBFS. Any value above ~1.15 clips.

---

## 3 · Assets

| Asset | Origin |
| --- | --- |
| `public/audio/score-v6-source.mp3` | **ElevenLabs Music** — flow `tCj3FqpYfS3esjdpDozE`, generation `WCUbn8rLbVpTgQtBIlPT`, 450 credits |
| `public/audio/score-v6.wav` | decoded working copy of the above |
| `public/audio/sfx-v6.wav` | synthesized, 30.000 s, 30 events, peak −2.85 dBFS |
| `public/audio/voiceover_v6/*.mp3` | raw narration takes |
| `public/audio/voiceover_v6/trim/*.wav` | same takes, ~30 ms head / 60 ms tail |
| `public/img/grain-v6.png` | seeded 512 × 512 grain plate |
| `public/img/logo.png` | official Cortex mark, used unmodified |
| `public/fonts/*.woff2` | self-hosted Space Grotesk 700, JetBrains Mono, Inter |

### Narration — edge-tts fallback

ElevenLabs **speech** was not available for this production. The API returned:

> Unusual activity has been detected on your account, so Free Tier access has
> been disabled.

It was not retried. The 16 takes were synthesized with **edge-tts**, voice
`en-US-ChristopherNeural`, pitch −2 Hz, per-line rate from +2% to +8%, by
`scripts/generate-voiceover-v6.py`. Three voices were auditioned on the same
passage (`voice-test-{guy,eric,christopher}.mp3`) and Christopher was chosen
for its flat, technical register, which sits under the score without
performing.

ElevenLabs **music** *was* available, and the score in this film is the result
of that generation.

### Sound design

`scripts/make-audio-v6.mjs` reads the `SFX` object directly out of
`src/v6/timeline.ts` with a regex, so the synthesised events cannot drift from
the picture they punctuate. Keep that object as plain number literals.

A pre-impact whoosh was generated and then **removed** from the stem: with the
riser already ending at 15.55 s, a whoosh on top of it crowded the drop rather
than setting it up. The riser is `dur: 1.55`.

---

## 4 · Design decisions worth recording

### The mission plate travels with its command

The first pass had the plate fixed at its resting position (`CHIP.y = 300`)
while the typed command rose into it. On a full-res still that reads as two
unrelated objects: an empty bordered bar parked at the top of frame, and a
sentence floating 275 px below it with an underline that was already at the
plate's width.

Now every element derives from a single `rise` value, so the type, the plate
around it and its underline move as one block:

| | start | rest |
| --- | --- | --- |
| text | y 866, 40 px | y 315, 22 px |
| plate | 910 × 76 @ y 854 | 620 × 56 @ y 300 |
| underline | 160 px | 620 px |

The plate has to start at 910 px wide because "Build a product analytics
dashboard." is 36 mono glyphs and measures ~871 px at 40 px — a 620 px plate
cannot hold it.

### The spine's turn rides under the plate

Anchoring the trunk to a fixed `trunkBottom = 420` was correct only while the
plate was assumed to be at rest. Once the plate travels, `plateBottom` is
*below* 420 for most of the ascent, which makes the trunk run **backwards and
upwards, straight through the command text**.

The turn is now always `plateBottom + 64`. The segment leaves the block
travelling down in every frame, and once the plate settles the arithmetic is
exactly what it was: 356 + 64 = 420. Frames 80 onward are unchanged.

### Benefit headlines are two lines

"COORDINATED WORKFLOW" measures ~1055 px at 64 px in Space Grotesk 700. The
safe width is 920 px, and on a full-res still it was visibly cut mid-glyph at
the frame edge. Dropping the type far enough to fit a single line would put it
at ~55 px — *smaller than the brand wordmark on the end card*, inverting the
hierarchy.

Each benefit is therefore set on its own words, two lines at 64 px. The longest
word is 11 glyphs (~588 px), which also clears the spine rail at x = 120. The
headline sits at `BENEFIT.x = 180`, the same x the agent panels occupy, so it
reads as a caption on the stage rather than a title floating over it. The
`0N / 03` index and its rule share one flex row, so the accent costs no
vertical space between plate and panel.

### The end card was repositioned

The vertical balance was rebuilt around a 1080 × 1920 frame rather than a
centred block: signature at 520 (94 px, 128 leading), rule at 802, mark at 846
/ wordmark 76 / wordmark top 944, `BUILD WITH CORTEX.` at 1068, `JOIN THE
BETA` at 1168 (360 × 76 plate), domain at 1308.

An `AGENT RUNTIME` caption was drafted and then **removed**: it was copy the
briefing did not specify, and adding unrequested words to a locked end card is
a worse sin than a slightly barer composition.

---

## 5 · Documented deviations

| Deviation | Reason |
| --- | --- |
| Agent 01's panel enters at **frame 78 (2.60 s)**, not 3.00 s | Needed to keep the dashboard reveal landing on exactly frame 480. The panel still leads its narrated line ("One builds the interface.", frame 80) by the intended three frames. |
| `SCORE_SHAPE` drops on frame **466**, not 468 | Puts the encoder's ring-down outside the breath window (§2). |
| Pre-impact whoosh removed from `sfx-v6.wav` | Crowded the riser rather than setting up the drop (§3). |
| `AGENT RUNTIME` caption dropped from the end card | Off-spec copy (§4). |
| Narration is edge-tts, not ElevenLabs | ElevenLabs Free Tier was blocked (§3). |

---

## 6 · Compliance

- **No** real people, AI faces, stock footage, robots, mascots, emojis or QR
  code.
- **No** limited-spots claims, invented testimonials or invented product
  metrics presented as real.
- The analytics dashboard is a **demonstrative mock-up**, labelled `DEMO DATA`
  on screen. Every figure is deterministic and constructed for the film.
- Agents are named by role — `INTERFACE`, `DATA`, `TESTS` — and numbered
  `AGENT 01 / 02 / 03`. No external tool logos.
- Copy is exactly `MORE AGENTS.` / `ONE DIRECTION.` on two lines, CTA `BUILD
  WITH CORTEX. JOIN THE BETA`, domain `cortex-ai.pntr.dev`.
- Palette is the locked set: `#0D0F0E`, `#151816`, `#1C201D`, `#2A2E2B`,
  `#315C46`, `#548565`, `#A3D6B1`, `#F2F3F2`, `#8F9991`. No neon, blue, purple
  or orange anywhere.
- All fonts are self-hosted woff2 with local fallbacks. Nothing is fetched from
  a URL at render time.
- The composition is fully frame-driven — no timers, no randomness, no
  `Math.random()` — so every render is identical.

---

## 7 · Verification record

All of the following were inspected, not assumed.

| What | Artifact |
| --- | --- |
| Full arc, 25 frames | `out/v6/delivery-review.png` (and full-res `out/v6/delivery-sheet.png`) |
| Transformation, freeze, dashboard, causal filter change, end card | `out/v6/sheet1.png`, `sheet2.png`, `sheetA.png`, `sheetB.png` |
| Act 1 after the contrast and plate changes | `out/v6/sheetC.png` |
| Benefit overflow (before/after) | `out/v6/chk-0408.png` vs `out/v6/chk2-0405.png` |
| End card repositioned | `out/v6/sheetB.png` |
| Plate / command travelling as one block | `out/v6/sheetD.png`, `sheetE.png` |
| Spine clearing the command text | `out/v6/sheetF.png` (frames 68, 74, 80) |
| Container and mix | `scripts/qa-v6-probe.mjs`, `scripts/qa-v6-mix.mjs` output, §1–2 |

### Toolchain constraints

- `ffmpeg` / `ffprobe` are **not on PATH**. Both live inside the Remotion
  compositor package:
  `node_modules/@remotion/compositor-win32-x64-msvc/ffmpeg(.exe)`.
- That build is minimal: no `tile`, `silenceremove`, `volumedetect` or
  `astats`. Everything those filters would do is a dependency-free Node script
  under `scripts/` — including `contact-sheet.mjs`, a from-scratch PNG decoder,
  grid compositor and encoder.
- PowerShell mangles `-vf` / `select` quoting. Frame extraction works reliably
  as `-i <file> -ss <seconds> -frames:v 1` (output seek).

---

## 8 · Reproducing from scratch

```console
npm install

node scripts/generate-voiceover-v6.py     # narration (needs edge-tts + network)
node scripts/prepare-v6-audio.mjs         # trim takes to ~30 ms head / 60 ms tail
node scripts/make-texture-v6.mjs          # grain plate
node scripts/make-audio-v6.mjs            # sound design, from the SFX table

npx remotion render CortexMoreAgentsOneDirection out/cortex-more-agents-one-direction.mp4 --overwrite

node scripts/qa-v6-probe.mjs out/cortex-more-agents-one-direction.mp4
node scripts/qa-v6-mix.mjs   out/cortex-more-agents-one-direction.mp4 public/audio/score-v6.wav public/audio/voiceover_v6/trim/v6_11_explore.wav
```

The score is **not** regenerated by a script — it is an ElevenLabs Music
generation kept as `score-v6-source.mp3`. Re-deriving it would require another
generation and would not reproduce the same audio.
