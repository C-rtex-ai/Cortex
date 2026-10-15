// V2 score: "NOT ANOTHER AI" reset.
// Editorial percussion: dry knocks + clicks, competing polyrhythms in the
// friction section, near-silence at the pause (8-11s), stable pulse for the
// reframe/product, dry two-note signature. Deliberately different from V1
// (which used sub drone + pads + riser + reverbed 3-note motif).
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

// Woody knock: pitched sine burst, fast decay. Anti-trailer: no boom.
const knock = (t0, freq, gain, pan = 0) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(0.35 * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq * Math.exp(-t * 6)) / SR;
    const g =
      gain * Math.exp(-t * 22) * Math.min(1, t / 0.002) +
      0.35 * gain * Math.exp(-t * 60) * Math.sin(ph * 2.7);
    L[i] += Math.sin(ph) * g * gl;
    R[i] += Math.sin(ph) * g * gr;
  }
};

// Dry click: short high sine pip + noise snap.
const click = (t0, gain, pan = 0, freq = 3200) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const rnd = mulberry32(1000 + Math.floor(t0 * 997));
  const n = Math.floor(0.05 * SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const env = Math.exp(-t * 160);
    const v = Math.sin(2 * Math.PI * freq * t) * 0.6 + (rnd() * 2 - 1) * 0.5;
    L[i] += v * env * gain * gl;
    R[i] += v * env * gain * gr;
  }
};

// Filtered noise hat.
const hat = (t0, gain, pan = 0, bright = 7000) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const rnd = mulberry32(5000 + Math.floor(t0 * 613));
  const n = Math.floor(0.09 * SR);
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const hp = x - y;
    const env = Math.exp(-t * 70);
    L[i] += hp * env * gain * gl;
    R[i] += hp * env * gain * gr;
  }
};

// Sparse sub thump.
const sub = (t0, freq, dur, gain) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const g = gain * Math.exp(-t * 5) * Math.min(1, t / 0.006);
    L[i] += Math.sin(ph) * g * 0.8;
    R[i] += Math.sin(ph) * g * 0.8;
  }
};

// --- 0-3s opening: driving knock + offbeat clicks (percussive, no build) ---
for (let b = 0; b < 6; b++) {
  const t = b * 0.5;
  knock(t, 200, b === 0 ? 0.5 : 0.38, b % 2 === 0 ? -0.15 : 0.15);
  click(t + 0.25, 0.16, b % 2 === 0 ? 0.3 : -0.3);
  if (b % 2 === 1) hat(t + 0.125, 0.1, -0.2);
  if (b === 5) click(t + 0.375, 0.2, 0.35, 4200);
}

// --- 3-8s friction: competing 3-vs-4 polyrhythm + irregular thumps ---
for (let t = 3.0; t < 8.0; t += 0.3) click(t, 0.13, -0.4); // 3-pattern voice
for (let t = 3.0; t < 8.0; t += 0.4) click(t + 0.05, 0.13, 0.4, 2600); // 4-pattern voice
[3.7, 5.1, 6.2, 7.4].forEach((t, i) =>
  knock(t, 150 - i * 8, 0.3, i % 2 === 0 ? 0.2 : -0.2),
);
// tension bed that is cut dead at 8s
{
  const rnd = mulberry32(77);
  const i0 = Math.floor(3 * SR);
  const n = Math.floor(5 * SR);
  let y = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    const t = k / SR;
    const fc = 500 + 2500 * (t / 5);
    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const g = 0.05 * Math.min(1, t / 1.5);
    L[i] += (x - y) * g;
    R[i] += (x - y) * g * 0.8;
  }
}

// --- 8-11s pause: near-silence, one soft time-marking tick ---
click(9.5, 0.05, 0, 1800);

// --- 11-21s reframe/product: stable pulse, sparse sub ---
for (let t = 11.0; t < 21.0; t += 0.5) {
  knock(t, 190, 0.34, 0);
  hat(t + 0.25, 0.09, t % 1 === 0 ? -0.25 : 0.25);
}
[11.0, 13.0, 15.0, 17.0, 19.0].forEach((t) => sub(t, 55, 0.5, 0.22));

// --- 21-26s payoff: brighter octave layer, resolve ---
for (let t = 21.0; t < 26.0; t += 0.5) {
  knock(t, 190, 0.36, 0);
  knock(t, 380, 0.12, 0.2);
  hat(t + 0.25, 0.11, -0.2);
}
[21.0, 23.0, 25.0].forEach((t) => sub(t, 65.4, 0.5, 0.24));
click(25.75, 0.18, 0, 4200); // resolve tick

// --- 26.5-30s signature: dry two-note woody motif + final sub (no reverb) ---
knock(26.7, 196, 0.5, -0.1);
knock(27.15, 147, 0.5, 0.1);
sub(28.0, 55, 1.6, 0.4);
click(28.0, 0.1, 0, 2400);

// --- master: normalize, edge fades, 16-bit stereo WAV ---
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const norm = 0.72 / (peak || 1);
const pcm = Buffer.alloc(N * 4);
const fadeIn = Math.floor(0.02 * SR);
const fadeOut = Math.floor(29.3 * SR);
for (let i = 0; i < N; i++) {
  let f = 1;
  if (i < fadeIn) f = i / fadeIn;
  if (i >= fadeOut) f = (N - i) / (N - fadeOut);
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
const out = path.join(here, "..", "public", "audio", "score-v2.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out}`);
