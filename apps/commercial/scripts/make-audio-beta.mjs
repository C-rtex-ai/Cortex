// Beta score — "ONE DIRECTION".
// Dark electronic/cinematic bed in the house style of the earlier generators:
//   V1 = sub drone + pads + riser + reverbed bells
//   V2 = dry knocks, polyrhythm, near-silence
//   V3 = breathing filtered-noise bed + 3-note ostinato + dispatch ticks
//   BETA = low two-note drone bed + sparse pulse at scene cuts + ostinato that
//          only enters with the product demo (momentum) + soft typographic
//          ticks + a full hush at 22.5-23.4 before "The beta is open." +
//          ascending resolve motif under the endcard CTA.
// The bed is ducked under every narration window (times below match
// the narration timeline exactly) so the voice always sits on top.
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DUR = 30;
const N = SR * DUR;
const L = new Float64Array(N);
const R = new Float64Array(N);

const mulberry32 = (seed) => () => {
  seed |= 0;
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const pans = (pan) => [
  Math.cos(((pan + 1) * Math.PI) / 4),
  Math.sin(((pan + 1) * Math.PI) / 4),
];

// --- narration + accent windows (seconds) ------------------------------------
// Speech spans measured from public/audio/voiceover/beta/prep/*.wav.
const SPEECH = [
  [0.13, 1.63],   // beta-01-hook        "You're still using one agent?"
  [2.33, 3.83],   // beta-02-possibility "What if your agents worked together?"
  [7.3, 8.22],    // beta-03-thesis      "More agents."
  [9.2, 10.01],   //                     "One direction."
  [17.6, 18.47],  // beta-04-demo        "Every agent."
  [19.43, 20.28], //                     "One screen."
  [23.53, 24.63], // beta-05-release     "The beta is open."
  [27.13, 27.93], // beta-06-cta         "Join the beta."
  [28.89, 29.81], //                     "Cortex AI."
];
const HUSH = [22.5, 23.4]; // full drop before the release line

const ramp = (t, a, b) => Math.min(1, Math.max(0, (t - a) / (b - a)));
const bedGain = (t) => {
  let g = 1;
  for (const [a, b] of SPEECH) {
    g *= 1 - 0.45 * (ramp(t, a - 0.08, a) * (1 - ramp(t, b, b + 0.18)));
  }
  g *= 1 - 0.88 * (ramp(t, HUSH[0] - 0.25, HUSH[0]) * (1 - ramp(t, HUSH[1], HUSH[1] + 0.3)));
  return g;
};

// --- low drone bed (A1 + E2, slow breathing cutoff) ---------------------------
{
  const rnd = mulberry32(424242);
  let lp = 0;
  let lp2 = 0;
  for (let i = 0; i < N; i++) {
    const t = i / SR;
    const breath = 0.5 + 0.5 * Math.sin(2 * Math.PI * 0.09 * t + 0.8);
    const fc = 140 + 260 * breath;
    let lvl = 0.05 * (0.6 + 0.4 * breath);
    // arrangement envelope: sparse open -> swell through the demo -> release lift -> tail
    if (t < 2) lvl *= 0.55 + 0.45 * ramp(t, 0, 2);
    else if (t < 7) lvl *= 0.85;
    else if (t < 12) lvl *= 1.0;
    else if (t < 22.5) lvl *= 0.9 + 0.35 * ramp(t, 12, 22.5);
    else if (t < 23.4) lvl *= 0.3; // double-supported hush
    else if (t < 27) lvl *= 1.25;
    else if (t < 29.2) lvl *= 1.1;
    else lvl *= Math.max(0, 1 - (t - 29.2) / 0.8);
    lvl *= bedGain(t);
    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    lp += (x - lp) * a;
    lp2 += (lp - lp2) * a;
    const drone = 0.55 * Math.sin(2 * Math.PI * 55 * t) + 0.3 * Math.sin(2 * Math.PI * 82.4 * t + 1.1);
    const v = (lp2 * 0.8 + drone * 0.5) * lvl;
    L[i] += v;
    R[i] += v * 0.86 + lp * lvl * 0.08;
  }
}

// --- scene-cut pulse: soft low thump, never a boom ----------------------------
const thump = (t0, freq, gain, decay = 4.5) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(0.9 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq * (1 - 0.25 * t)) / SR;
    const g = gain * Math.exp(-t * decay) * Math.min(1, t / 0.008);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
};
thump(0.0, 52, 0.14);
thump(2.0, 55, 0.12);
thump(7.0, 55, 0.13);
thump(9.2, 58, 0.1); // "One direction."
thump(12.0, 55, 0.12);
thump(22.5, 49, 0.16, 3.2); // into the hush
thump(27.0, 55, 0.13);

// --- soft low-passed typographic ticks ----------------------------------------
const tick = (t0, gain, pan = 0, bright = 900) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const rnd = mulberry32(90 + Math.floor(t0 * 733));
  const n = Math.floor(0.08 * SR);
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const env = Math.exp(-t * 55) * Math.min(1, t / 0.0015);
    L[i] += y * env * gain * gl;
    R[i] += y * env * gain * gr;
  }
};
// S1: headline reveal
tick(0.13, 0.15, 0, 1400);
// S2 cut + hub + connect lines
tick(2.05, 0.16, 0, 1200);
tick(2.4, 0.11, -0.2, 1600);
tick(2.95, 0.1, 0.2, 1600);
tick(3.15, 0.1, -0.2, 1600);
// S3: the two statements + accent rule
tick(7.05, 0.15, 0, 900);
tick(7.35, 0.12, -0.15, 1100);
tick(9.25, 0.15, 0, 1000);
tick(10.35, 0.1, 0.1, 1300);
// S4 cut + context line + demo VO anchors
tick(12.05, 0.13, 0, 1100);
tick(13.1, 0.09, -0.15, 1500);
tick(17.62, 0.1, 0, 1200);
// streaming pips accelerate toward the release (19.2-22.3)
for (let t = 19.2, g = 0.03, s = 0.31; t < 22.3; t += s, s *= 0.94, g *= 1.06) tick(t, g, 0, 2600);
// one soft high tick at the top of the hush (the "air" moment)
tick(22.62, 0.07, 0, 3200);
// S5: release scale-in
tick(23.55, 0.16, 0, 1100);
// S6: CTA + URL reveal
tick(27.1, 0.16, 0, 1000);
tick(28.05, 0.11, 0.15, 1400);

// --- ostinato: enters only with the product demo (12s), grows, resolves -------
const OST = [110.0, 130.81, 164.81];
const ostNote = (t0, freq, gain, pan) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(1.1 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const g = gain * Math.exp(-t * 2.1) * Math.min(1, t / 0.01);
    const v = (Math.sin(ph) + 0.22 * Math.sin(ph * 2)) * g;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};
for (let s = 0, t = 12.3; t < 22.4; s++, t += 0.62) {
  const section = t < 17 ? 0.7 : 1.0;
  ostNote(t, OST[s % 3], 0.075 * section * bedGain(t), s % 2 === 0 ? -0.12 : 0.12);
}

// --- ascending resolve motif under the CTA (A3 - C4 - E4) ----------------------
const resolve = (t0, freq, gain, pan) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(2.2 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const g = gain * Math.exp(-t * 1.5) * Math.min(1, t / 0.006) * bedGain(t0);
    const v = (Math.sin(ph) + 0.18 * Math.sin(ph * 2) + 0.07 * Math.sin(ph * 3)) * g;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};
resolve(27.5, 220.0, 0.17, -0.15);
resolve(27.95, 261.63, 0.16, 0.0);
resolve(28.45, 329.63, 0.18, 0.15);
thump(28.45, 110, 0.09, 0.9); // low root under the motif

// --- master: normalize, soft clip, edge fades, 16-bit stereo WAV ---------------
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const norm = 0.7 / (peak || 1);
const pcm = Buffer.alloc(N * 4);
const fadeIn = Math.floor(0.03 * SR);
const fadeOut = Math.floor(29.2 * SR);
for (let i = 0; i < N; i++) {
  let f = 1;
  if (i < fadeIn) f = i / fadeIn;
  if (i >= fadeOut) f = Math.max(0, (N - i) / (N - fadeOut));
  const l = Math.tanh(L[i] * norm * 1.05) * f;
  const r = Math.tanh(R[i] * norm * 1.05) * f;
  pcm.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(l * 32767))), i * 4);
  pcm.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(r * 32767))), i * 4 + 2);
}
const header = Buffer.alloc(44);
header.write("RIFF", 0);
header.writeUInt32LE(36 + pcm.length, 4);
header.write("WAVE", 8);
header.write("fmt ", 12);
header.writeUInt32LE(16, 16);
header.writeUInt16LE(1, 20);
header.writeUInt16LE(2, 22);
header.writeUInt32LE(SR, 24);
header.writeUInt32LE(SR * 4, 28);
header.writeUInt16LE(4, 32);
header.writeUInt16LE(16, 34);
header.write("data", 36);
header.writeUInt32LE(pcm.length, 40);
const here = path.dirname(fileURLToPath(import.meta.url));
const out = path.join(here, "..", "public", "audio", "score-beta.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out}`);
