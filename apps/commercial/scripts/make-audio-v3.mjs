// V3 score: "ONE INSTRUCTION".
// Design is deliberately different from both prior films:
//   V1 = sub drone + pads + riser + reverbed 3-note bells
//   V2 = dry knocks/clicks, 3-vs-4 polyrhythm, near-silence, dry 2-note motif
//   V3 = breathing filtered-noise bed + quiet 3-note ostinato (forward motion,
//        not a static drone) + soft low-passed dispatch ticks + ascending
//        3-note resolve motif at the endcard. No reverb, no boom, no riser.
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

// --- breathing filtered-noise bed (0-30s, ducked at the break) --------------
{
  const rnd = mulberry32(31337);
  let lp = 0;
  let lp2 = 0;
  for (let i = 0; i < N; i++) {
    const t = i / SR;
    // breathing: cutoff wanders slowly; overall level swells into the payoff
    const breath = 0.5 + 0.5 * Math.sin(2 * Math.PI * 0.11 * t + 1.2);
    let fc = 180 + 420 * breath;
    let lvl = 0.055 * (0.65 + 0.35 * breath);
    if (t >= 8 && t < 11) {
      lvl *= 0.22; // the break drops the bed almost out
      fc = 160;
    } else if (t >= 11 && t < 21) {
      lvl *= 0.7;
    } else if (t >= 21 && t < 26.3) {
      lvl *= 1.25;
    } else if (t >= 26.3) {
      lvl *= Math.max(0, 1 - (t - 26.3) / 3.3); // tail out, never truncated
    }
    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    lp += (x - lp) * a;
    lp2 += (lp - lp2) * a;
    const v = lp2 * lvl;
    L[i] += v;
    R[i] += v * 0.82 + lp * lvl * 0.1;
  }
}

// --- quiet 3-note ostinato (A2 - C3 - E3), keeps forward motion --------------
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
for (let s = 0, t = 0.4; t < 26.2; s++, t += 0.66) {
  const section = t < 8 ? 1 : t < 11 ? 0.25 : t < 21 ? 0.75 : 1.1;
  ostNote(t, OST[s % 3], 0.085 * section, s % 2 === 0 ? -0.12 : 0.12);
}

// --- soft low-passed dispatch ticks (assignments, flips) --------------------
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
// send arms + thread starts
tick(0.15, 0.16, 0, 1400);
tick(2.3, 0.2, 0, 700);
// three lane assignments
tick(3.7, 0.22, -0.35, 800);
tick(4.0, 0.22, 0.0, 800);
tick(4.3, 0.22, 0.35, 800);
// the break: one dull drop, then air
tick(8.05, 0.3, 0, 260);
// status flips into the product section
tick(11.05, 0.14, 0, 1100);
tick(17.05, 0.14, 0, 1100);
// resolution flips
tick(22.4, 0.18, -0.3, 900);
tick(23.2, 0.18, 0.3, 900);
tick(24.1, 0.18, 0, 900);

// --- streaming micro-pips (very quiet, lane logs) ---------------------------
for (let t = 5.0; t < 8.0; t += 0.27) tick(t, 0.035, -0.2, 2600);
for (let t = 5.13; t < 8.0; t += 0.27) tick(t, 0.03, 0.2, 2600);
for (let t = 21.6; t < 24.6; t += 0.31) tick(t, 0.03, 0, 2600);

// --- one low soft thump at the break (not a boom) ---------------------------
{
  const i0 = Math.floor(8.0 * SR);
  const n = Math.floor(0.9 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * 58 * (1 - 0.25 * t)) / SR;
    const g = 0.16 * Math.exp(-t * 4.5) * Math.min(1, t / 0.008);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
}

// --- ascending resolve motif at the endcard (A3 - C4 - E4) ------------------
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
    const g = gain * Math.exp(-t * 1.5) * Math.min(1, t / 0.006);
    const v = (Math.sin(ph) + 0.18 * Math.sin(ph * 2) + 0.07 * Math.sin(ph * 3)) * g;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};
resolve(26.45, 220.0, 0.2, -0.15);
resolve(26.85, 261.63, 0.19, 0.0);
resolve(27.3, 329.63, 0.21, 0.15);
{
  const i0 = Math.floor(26.45 * SR);
  const n = Math.floor(3.2 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * 110) / SR;
    const g = 0.14 * Math.exp(-t * 0.9) * Math.min(1, t / 0.01);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
}

// --- master: normalize, soft clip, edge fades, 16-bit stereo WAV -------------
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
const out = path.join(here, "..", "public", "audio", "score-v3.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out}`);
