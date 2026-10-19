// "THE ARCHITECTURE OF ORDER" — soundtrack and sound design.
//
// ElevenLabs is not available in this environment (no ELEVENLABS_API_KEY, no
// ElevenLabs MCP tools exposed to this session), so the score and every sound
// effect are synthesized locally and deterministically, using the same
// approach as the earlier `make-audio-v*.mjs` scripts in this repo: a seeded,
// sample-accurate generator written in Node. The result is cached as
// public/audio/architecture-score.wav and reused by the render.
//
// Structure (48 kHz stereo, 40 s):
//   00:00–00:07  deep tonal bed, one activation click, one contact
//   00:07–00:16  restrained mechanical pulse enters, two contacts
//   00:16–00:26  density rises, pulse tightens, deeper tonal layers
//   00:26–00:33  pulse at half the spacing, structure register, contact
//   00:33–00:35.33  highest intensity, the final module travels
//   00:35.33     the deep impact, on the exact completion frame (1060)
//   00:35.8–00:40  silence (brand card)
//
// Everything below is tied to the frame numbers in src/architecture/timeline.ts.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DURATION = 40;
const N = SR * DURATION;
const OUT_PATH = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "../public/audio/architecture-score.wav",
);

/** Frames from src/architecture/timeline.ts, converted to seconds. */
const FPS = 30;
const f = (frame) => frame / FPS;
const IMPACT_AT = f(1060); // 35.333 s — the completion frame of the final module
const MUSIC_END = IMPACT_AT; // the score stops exactly on the impact
const TAIL = 0.18; // the impact is cut tight: 0.5 s of silence before the card
const FADE = 0.008; // click-free end of the tail

const L = new Float64Array(N);
const R = new Float64Array(N);

const mulberry32 = (seed) => () => {
  seed |= 0;
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const addStereo = (i, value, pan = 0) => {
  const a = Math.cos(((pan + 1) * Math.PI) / 4);
  const b = Math.sin(((pan + 1) * Math.PI) / 4);
  L[i] += value * a;
  R[i] += value * b;
};

const iAt = (seconds) => Math.floor(seconds * SR);

/**
 * Instrumental intensity over time — the single control that makes the score
 * grow with the structure and stop dead on the impact.
 */
const intensity = (t) => {
  if (t < 1.2) {
    return 0.34 * Math.min(1, t / 1.2);
  }
  if (t < f(210)) {
    return 0.4;
  }
  if (t < f(480)) {
    return 0.52;
  }
  if (t < f(780)) {
    return 0.66;
  }
  if (t < f(990)) {
    return 0.82;
  }
  return 0.95;
};

// --- 1 · deep tonal foundation ----------------------------------------------
{
  let phase = 0;
  for (let i = 0; i < iAt(MUSIC_END); i++) {
    const t = i / SR;
    phase += (2 * Math.PI * 55) / SR;
    const breath = 0.94 + 0.06 * Math.sin(2 * Math.PI * 0.11 * t);
    const value = Math.sin(phase) * 0.055 * intensity(t) * breath;
    addStereo(i, value, 0);
  }
}

// --- 2 · slow tonal pad ------------------------------------------------------
const PAD_CHORDS = [
  [220.0, 277.2, 329.6],
  [196.0, 246.9, 293.7],
  [174.6, 220.0, 261.6],
];
{
  const chordDur = 8.5;
  for (let start = 0, step = 0; start < MUSIC_END; start += chordDur, step++) {
    const chord = PAD_CHORDS[step % PAD_CHORDS.length];
    const t0 = start;
    const length = Math.min(chordDur + 2.5, MUSIC_END - start);
    for (let k = 0; k < chord.length; k++) {
      const freq = chord[k];
      const level = k === 0 ? 1 : k === 1 ? 0.62 : 0.44;
      let phase = 0;
      for (let i = 0; i < length * SR; i++) {
        const sample = start * SR + i;
        if (sample >= N) break;
        phase += (2 * Math.PI * freq) / SR;
        const t = i / SR;
        const attack = Math.min(1, t / 1.4);
        const release = Math.exp(-t * 0.55);
        const value =
          (Math.sin(phase) +
            0.14 * Math.sin(phase * 2) +
            0.04 * Math.sin(phase * 3)) *
          attack *
          release *
          0.03 *
          level *
          intensity(t0 + t);
        addStereo(sample, value, 0.04 * (k - 1));
      }
    }
  }
}

// --- 3 · restrained mechanical pulse ----------------------------------------
/** Dry, short, slightly different every time — designed, not looped. */
const tick = (seconds, gain, pan, bright) => {
  const t0 = iAt(seconds);
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  let y = 0;
  const rnd = mulberry32(2000 + Math.floor(seconds * 331));
  const length = Math.floor(0.085 * SR);
  for (let i = 0; i < length; i++) {
    const sample = t0 + i;
    if (sample >= N) break;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const t = i / SR;
    const env = Math.exp(-t * 58) * Math.min(1, t / 0.008);
    addStereo(sample, y * env * gain, pan);
  }
};

{
  const sections = [
    { from: 6.5, to: f(210), step: 1.0, gain: 0.026, bright: 1500 },
    { from: f(210), to: f(480), step: 1.0, gain: 0.032, bright: 1700 },
    { from: f(480), to: f(780), step: 0.75, gain: 0.034, bright: 1900 },
    { from: f(780), to: f(990), step: 0.5, gain: 0.038, bright: 2200 },
    { from: f(990), to: MUSIC_END, step: 0.5, gain: 0.042, bright: 2400 },
  ];
  let index = 0;
  for (const section of sections) {
    for (
      let t = section.from;
      t < Math.min(section.to, MUSIC_END);
      t += section.step
    ) {
      const jitter = ((index * 37) % 11) / 400;
      tick(
        t + jitter,
        section.gain * (0.85 + ((index * 13) % 7) / 30),
        ((index % 5) - 2) * 0.08,
        section.bright + ((index * 29) % 260),
      );
      index += 1;
    }
  }
}

// --- 4 · structural low ostinato (only in the last third) -------------------
{
  const notes = [110, 110, 146.8, 110, 98, 98, 130.8, 110];
  let index = 0;
  for (let t = f(600); t < MUSIC_END; t += 0.75) {
    const freq = notes[index % notes.length];
    index += 1;
    const t0 = iAt(t);
    let phase = 0;
    const length = Math.floor(0.62 * SR);
    for (let i = 0; i < length; i++) {
      const sample = t0 + i;
      if (sample >= N) break;
      phase += (2 * Math.PI * freq) / SR;
      const time = i / SR;
      const env = Math.min(1, time / 0.01) * Math.exp(-time * 6.5);
      addStereo(
        sample,
        (Math.sin(phase) + 0.1 * Math.sin(phase * 2)) *
          env *
          0.05 *
          intensity(t),
        0,
      );
    }
  }
}

// --- 5 · synchronized mechanical events ------------------------------------

/** Dry, precise contact between two modules. */
const contact = (seconds, gain = 0.14, pan = 0, bright = 2600) => {
  const t0 = iAt(seconds);
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  let y = 0;
  const rnd = mulberry32(7000 + Math.floor(seconds * 137));
  const length = Math.floor(0.075 * SR);
  for (let i = 0; i < length; i++) {
    const sample = t0 + i;
    if (sample >= N) break;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const t = i / SR;
    const env = Math.exp(-t * 62) * Math.min(1, t / 0.008);
    addStereo(sample, y * env * gain, pan);
  }
  // A short low thud gives the contact weight without an impact-heavy sound.
  let phase = 0;
  const thud = Math.floor(0.12 * SR);
  for (let i = 0; i < thud; i++) {
    const sample = t0 + i;
    if (sample >= N) break;
    phase += (2 * Math.PI * 96) / SR;
    const t = i / SR;
    const env = Math.exp(-t * 42) * Math.min(1, t / 0.004);
    addStereo(sample, Math.sin(phase) * env * gain * 0.5, pan);
  }
};

/** The one deep, tightly controlled impact of the film. */
const impact = (seconds) => {
  const t0 = iAt(seconds);
  const length = Math.floor(TAIL * SR);
  // A short fade at the very end keeps the hard stop click-free.
  const fadeSamples = Math.max(1, Math.floor(FADE * SR));
  const fadeOut = (i) =>
    i < length - fadeSamples ? 1 : (length - i) / fadeSamples;
  let phase = 0;
  for (let i = 0; i < length; i++) {
    const sample = t0 + i;
    if (sample >= N) break;
    phase += (2 * Math.PI * 74) / SR;
    const t = i / SR;
    const drop = Math.max(0.2, 1 - t / (TAIL * 0.7));
    const body =
      Math.sin(phase) * Math.exp(-t * 13) * drop +
      0.45 * Math.sin(phase * 2) * Math.exp(-t * 19) * drop +
      0.18 * Math.sin(phase * 3) * Math.exp(-t * 28) * drop;
    addStereo(sample, body * 0.62 * fadeOut(i), 0);
  }
  // Contact texture: short, bright, immediately gone.
  const bright = 5200;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  let y = 0;
  const rnd = mulberry32(4242);
  const noise = Math.floor(0.08 * SR);
  for (let i = 0; i < noise; i++) {
    const sample = t0 + i;
    if (sample >= N) break;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const t = i / SR;
    addStereo(
      sample,
      y * Math.exp(-t * 40) * Math.min(1, t / 0.004) * 0.2 * fadeOut(i),
      0,
    );
  }
};

/** Events sit on the frames chosen for the visuals. */
const EVENTS = [
  { at: f(20), kind: "activate" }, // the first module begins to move
  { at: f(90), kind: "contact" }, // module 1 lands
  { at: f(200), kind: "contact" }, // module 2 lands
  { at: f(330), kind: "contact" }, // module 3 lands
  { at: f(470), kind: "contact" }, // the axis plate closes the slot
  { at: f(640), kind: "contact" }, // the axis slot is complete
  { at: f(800), kind: "contact" }, // the interior rail lands
  { at: f(900), kind: "contact" }, // base plate lands
  { at: f(975), kind: "contact" }, // the lower section closes
  { at: IMPACT_AT, kind: "impact" }, // the final module closes the axis
];

for (const event of EVENTS) {
  if (event.kind === "activate") {
    contact(event.at, 0.1, 0, 3400);
  } else if (event.kind === "contact") {
    contact(event.at, 0.15, 0, 2600);
  } else {
    impact(event.at);
  }
}

// The score is cut on the impact; only the short impact tail survives, and it
// is gone well before the brand card at 00:36.
const hardEnd = iAt(IMPACT_AT) + Math.floor(TAIL * SR);
for (let i = hardEnd; i < N; i++) {
  L[i] = 0;
  R[i] = 0;
}

let peak = 0;
for (let i = 0; i < N; i++) {
  peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
}
const gain = peak === 0 ? 1 : 0.72 / peak;
for (let i = 0; i < N; i++) {
  L[i] *= gain;
  R[i] *= gain;
}

// --- write 16-bit PCM stereo WAV -------------------------------------------

const HEADER_BYTES = 44;
const bytesPerSample = 2;
const dataBytes = N * 2 * bytesPerSample;
const buffer = Buffer.alloc(HEADER_BYTES + dataBytes);
buffer.write("RIFF", 0, "ascii");
buffer.writeUInt32LE(36 + dataBytes, 4);
buffer.write("WAVE", 8, "ascii");
buffer.write("fmt ", 12, "ascii");
buffer.writeUInt32LE(16, 16);
buffer.writeUInt16LE(1, 20);
buffer.writeUInt16LE(2, 22);
buffer.writeUInt32LE(SR, 24);
buffer.writeUInt32LE(SR * 2 * bytesPerSample, 28);
buffer.writeUInt16LE(2 * bytesPerSample, 32);
buffer.writeUInt16LE(8 * bytesPerSample, 34);
buffer.write("data", 36, "ascii");
buffer.writeUInt32LE(dataBytes, 40);
for (let i = 0; i < N; i++) {
  const left = Math.max(-1, Math.min(1, L[i]));
  const right = Math.max(-1, Math.min(1, R[i]));
  buffer.writeInt16LE(Math.round(left * 32767), HEADER_BYTES + i * 4);
  buffer.writeInt16LE(Math.round(right * 32767), HEADER_BYTES + i * 4 + 2);
}

fs.mkdirSync(path.dirname(OUT_PATH), { recursive: true });
fs.writeFileSync(OUT_PATH, buffer);
console.log(
  `wrote ${OUT_PATH} (music 0–${MUSIC_END.toFixed(2)} s, silence after)`,
);
