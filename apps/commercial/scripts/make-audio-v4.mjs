// V4 score: "MORE AI. MORE WORK?" (33 s).
// Design (distinct from V1/V2/V3 while staying in the same restrained family):
//   - breathing filtered-noise bed + very low sub (55 Hz) from the cold open
//   - soft escalating pulse (every 0.5 s) that gains density 4 s -> 17 s
//   - a brief musical texture shift when "MORE WORK?" lands (2.2 s)
//   - scene 3: whooshes for the task token, pips for pending outputs,
//     a short dry failure buzz for the mis-routed line, a clean correction tick
//   - the turning point: bed ducks to near-silence (17.0-18.4 s) then a soft
//     airy sweep and three column thumps as the windows reorganise
//   - a slow A2+E3 pad and a calm 1 Hz pulse under the insight
//   - quiet ascending resolve (E3-A3-C4) + 55 Hz tail for the endcard.
// No reverb, no boom, no riser. Everything is deterministic (seeded PRNG).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DUR = 33;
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

// --- breathing filtered-noise bed -------------------------------------------
{
  const rnd = mulberry32(90301);
  let lp = 0;
  let lp2 = 0;
  for (let i = 0; i < N; i++) {
    const t = i / SR;
    const breath = 0.5 + 0.5 * Math.sin(2 * Math.PI * 0.09 * t + 0.7);
    let fc = 200 + 380 * breath;
    let lvl = 0.05 * (0.65 + 0.35 * breath);
    if (t >= 2.2 && t < 3.2) {
      lvl *= 1.2;
      fc += 250; // brief texture shift under "MORE WORK?"
    } else if (t >= 3.2 && t < 10) {
      lvl *= 1.15;
    } else if (t >= 10 && t < 17) {
      lvl *= 1.4;
    } else if (t >= 17 && t < 18.4) {
      lvl *= 0.18; // the turning-point pocket
      fc = 170;
    } else if (t >= 18.4 && t < 28.5) {
      lvl *= 1.05;
      fc += 150; // cleaner, more open after the reorganisation
    } else if (t >= 28.5 && t < 31.4) {
      lvl *= 0.95;
    } else if (t >= 31.4) {
      lvl *= Math.max(0, 1 - (t - 31.4) / 1.5);
    }
    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    lp += (x - lp) * a;
    lp2 += (lp - lp2) * a;
    const v = lp2 * lvl;
    L[i] += v;
    R[i] += v * 0.85 + lp * lvl * 0.08;
  }
}

// --- sub 55 Hz foundation ----------------------------------------------------
{
  const i0 = 0;
  const iEnd = Math.floor(18.5 * SR);
  let ph = 0;
  for (let i = i0; i < iEnd; i++) {
    const t = i / SR;
    ph += (2 * Math.PI * 55) / SR;
    let g = 0.045 * (1 + 0.25 * Math.sin(2 * Math.PI * 0.35 * t));
    if (t < 0.4) g *= t / 0.4;
    if (t > 16.8) g *= Math.max(0, 1 - (t - 16.8) / 1.7);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
  let ph2 = 0;
  const j0 = Math.floor(18.5 * SR);
  for (let i = j0; i < N; i++) {
    const t = (i - j0) / SR;
    ph2 += (2 * Math.PI * 55) / SR;
    let g = 0.055;
    if (t > 10.0) g *= Math.max(0, 1 - (t - 10.0) / 1.2);
    L[i] += Math.sin(ph2) * g;
    R[i] += Math.sin(ph2) * g;
  }
}

// --- note: soft sine with faint partials ------------------------------------
const note = (t0, freq, gain, decay, pan) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(Math.min(3.5, decay * 2.6) * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const g = gain * Math.exp(-t * decay) * Math.min(1, t / 0.01);
    const v = (Math.sin(ph) + 0.18 * Math.sin(ph * 2) + 0.06 * Math.sin(ph * 3)) * g;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};

// --- tick: low-passed noise click ------------------------------------------
const tick = (t0, gain, pan = 0, bright = 1500) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const rnd = mulberry32(110 + Math.floor(t0 * 977));
  const n = Math.floor(0.07 * SR);
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const env = Math.exp(-t * 60) * Math.min(1, t / 0.0015);
    L[i] += y * env * gain * gl;
    R[i] += y * env * gain * gr;
  }
};

// --- thump: soft pitch-dropping sine (never a boom) -------------------------
const thump = (t0, gain, f0 = 120, f1 = 88, decay = 6) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(0.6 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const f = f0 + (f1 - f0) * Math.min(1, t / 0.2);
    ph += (2 * Math.PI * f) / SR;
    const g = gain * Math.exp(-t * decay) * Math.min(1, t / 0.008);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
};

// --- whoosh: soft rising low-passed noise swell ------------------------------
const whoosh = (t0, gain, f0, f1, dur, pan = 0) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  const rnd = mulberry32(220 + Math.floor(t0 * 733));
  let y = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const f = f0 + (f1 - f0) * (t / dur);
    const a = 1 - Math.exp((-2 * Math.PI * f) / SR);
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const env = Math.sin(Math.PI * (t / dur)) * gain;
    L[i] += y * env * gl;
    R[i] += y * env * gr;
  }
};

// --- buzz: short, dry "wrong route" signal -----------------------------------
const buzz = (t0, gain) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(0.5 * SR);
  let ph = 0;
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * 190) / SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * 148) / SR;
    const sq = Math.sin(ph) > 0 ? 1 : -1;
    y += (sq - y) * a;
    const env = Math.exp(-t * 9) * Math.min(1, t / 0.01);
    L[i] += y * env * gain;
    R[i] += y * env * gain;
  }
};

// --- pad: A2 + E3, slow attack -----------------------------------------------
const pad = (t0, dur, gain) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  const freqs = [110.0, 164.81];
  const phs = [0, 0.9];
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const attack = Math.min(1, t / 1.8);
    const release = t > dur - 1.8 ? Math.max(0, (dur - t) / 1.8) : 1;
    const env = attack * release * gain;
    let v = 0;
    for (let j = 0; j < freqs.length; j++) {
      v += Math.sin(phs[j]) * (j === 0 ? 0.75 : 0.5);
      phs[j] += (2 * Math.PI * freqs[j]) / SR;
    }
    const trem = 1 + 0.08 * Math.sin(2 * Math.PI * 0.22 * t);
    L[i] += v * env * trem;
    R[i] += v * env * trem * 0.92;
  }
};

// ============================ SCHEDULE ======================================

// cold open: mechanical activation
thump(0.1, 0.12, 130, 95, 5);
tick(0.12, 0.09, 0, 1800);
// terminals appear
tick(0.33, 0.11, -0.1, 1500);
tick(1.0, 0.11, 0.15, 1500);
tick(1.6, 0.11, -0.05, 1500);
// "MORE WORK?" — brief texture shift, muted low note
note(2.2, 116.54, 0.09, 1.1, 0);

// scene 2 clicks for the three added streams
tick(5.0, 0.11, -0.2, 1600);
tick(6.07, 0.11, 0.2, 1600);
tick(7.13, 0.11, -0.1, 1600);

// escalating pulse: sparse -> dense
for (let t = 4.0; t < 10.0; t += 0.5) thump(t, 0.05, 110, 85, 6);
for (let t = 10.0; t < 17.0; t += 0.5) thump(t, 0.065, 110, 85, 6);
for (let t = 10.25; t < 17.0; t += 0.5) tick(t, 0.028, t % 1 < 0.5 ? -0.25 : 0.25, 2400);
for (let t = 13.125; t < 16.9; t += 0.25) tick(t, 0.02, 0, 3200);

// scene 3: task token whooshes + landings
whoosh(10.53, 0.045, 500, 1400, 0.35, -0.15);
tick(11.33, 0.1, 0, 2200);
note(11.33, 220.0, 0.045, 2.0, -0.15);
tick(11.47, 0.055, 0.1, 1800); // review tray header
tick(11.73, 0.07, -0.1, 3000); // output pip 1
whoosh(11.6, 0.05, 500, 1500, 0.35, 0.15);
tick(12.2, 0.1, 0, 2200);
note(12.2, 220.0, 0.045, 2.0, 0.15);
whoosh(13.07, 0.055, 500, 1600, 0.4, 0);
tick(13.4, 0.07, 0.15, 3000); // output pip 2
tick(14.0, 0.1, 0, 2200);
note(14.0, 220.0, 0.045, 2.0, 0);
tick(14.93, 0.07, -0.2, 3000); // output pip 3

// attention pulses: twelve quick demands
for (let k = 0; k < 12; k++) {
  tick(14.0 + k * 0.1, 0.032, k % 2 === 0 ? -0.3 : 0.3, 2600);
}

// mis-routed handoff + correction
buzz(15.07, 0.06);
tick(15.6, 0.11, 0, 600);
tick(16.2, 0.1, 0, 2400);
note(16.2, 220.0, 0.05, 1.6, 0.1);

// turning point: airy sweep, three columns land
whoosh(18.2, 0.05, 400, 1500, 0.9, 0);
thump(18.27, 0.09, 100, 80, 5);
thump(18.53, 0.09, 100, 80, 5);
thump(18.8, 0.09, 100, 80, 5);

// structural draws
tick(20.1, 0.05, -0.15, 1800);
tick(20.5, 0.05, 0.15, 1800);
tick(20.9, 0.05, -0.1, 1800);
tick(21.3, 0.05, 0.1, 1800);
tick(21.7, 0.05, 0, 1800);

// insight bed: clean pad + calm pulse
pad(18.5, 10.3, 0.05);
for (let t = 21.0; t < 28.6; t += 1.0) thump(t, 0.042, 105, 82, 7);

// insight beats
tick(23.5, 0.06, 0, 2000); // NOT JUST MORE AGENTS
note(26.7, 220.0, 0.09, 1.1, -0.1);
note(27.05, 329.63, 0.09, 1.2, 0.1);
tick(28.0, 0.055, 0, 1800); // green rule draws

// endcard: quiet resolve, E3 - A3 - C4 + 55 Hz tail
note(29.0, 164.81, 0.13, 1.6, -0.12);
note(29.28, 220.0, 0.14, 1.7, 0);
note(29.58, 261.63, 0.13, 1.9, 0.12);
{
  const i0 = Math.floor(29.0 * SR);
  const n = Math.floor(3.4 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * 55) / SR;
    const g = 0.12 * Math.exp(-t * 1.0) * Math.min(1, t / 0.01);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
}
tick(31.13, 0.05, 0, 2000); // url appears

// --- master: normalize, soft clip, edge fades, 16-bit stereo WAV -------------
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const norm = 0.62 / (peak || 1);
const pcm = Buffer.alloc(N * 4);
const fadeIn = Math.floor(0.04 * SR);
const fadeOut = Math.floor(31.6 * SR);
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
const out = path.join(here, "..", "public", "audio", "score-v4.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out}`);
