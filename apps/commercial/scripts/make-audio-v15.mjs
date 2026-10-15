// Custom procedural audio score for CORTEX V1.5 product presentation (45 seconds @ 48kHz stereo)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DUR = 45.0; // 45 seconds = 1350 frames @ 30fps
const N = Math.floor(SR * DUR);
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

// 1. Atmosphere: Filtered noise bed + sub drone
{
  const rnd = mulberry32(101515);
  let lp = 0;
  let lp2 = 0;
  for (let i = 0; i < N; i++) {
    const t = i / SR;
    let gain = 0.038;
    let fc = 200;

    // Breathing dynamics
    const breath = 0.5 + 0.5 * Math.sin(2 * Math.PI * 0.08 * t);
    fc = 160 + 260 * breath;

    if (t < 7.0) {
      gain = 0.032 * (t / 1.5);
    } else if (t >= 7.0 && t < 14.0) {
      gain = 0.042;
    } else if (t >= 14.0 && t < 26.0) {
      gain = 0.048;
    } else if (t >= 26.0 && t < 33.5) {
      // Product UI demo: clean, unobtrusive
      gain = 0.028;
    } else if (t >= 33.5 && t < 39.5) {
      gain = 0.045;
    } else {
      // Brand hold
      gain = 0.035 * Math.max(0, 1 - (t - 41.5) / 3.5);
    }

    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    lp += (x - lp) * a;
    lp2 += (lp - lp2) * a;

    // 55Hz sub drone
    const subGain = t >= 39.5 ? 0.03 * Math.max(0, 1 - (t - 42.0) / 3.0) : 0.03;
    const sub = Math.sin(2 * Math.PI * 55.0 * t) * subGain;

    L[i] += (lp2 * gain + sub) * 0.95;
    R[i] += (lp2 * gain + sub) * 0.85 + lp * gain * 0.1;
  }
}

// 2. High-precision mechanical ticks (task dispatches, status changes)
const addTick = (t0, gain = 0.14, pan = 0, bright = 2600, decay = 85) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const dur = 0.05;
  const n = Math.floor(dur * SR);
  const rnd = mulberry32(Math.floor(t0 * 7777) + 3);
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);

  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const env = Math.exp(-t * decay) * Math.min(1, t / 0.001);
    const v = y * env * gain;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};

// 3. Low-frequency cinematic thumps / drops
const addDrop = (t0, gain = 0.22, freq = 75, decay = 10) => {
  const i0 = Math.floor(t0 * SR);
  const dur = 0.7;
  const n = Math.floor(dur * SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const f = freq * Math.exp(-t * 6);
    const env = Math.exp(-t * decay) * Math.min(1, t / 0.005);
    const v = Math.sin(2 * Math.PI * f * t) * env * gain;
    L[i] += v;
    R[i] += v;
  }
};

// 4. Harmonic chimes / tones
const addChime = (t0, dur, freq, gain = 0.14, pan = 0, decay = 1.8) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const env = Math.min(1, t / 0.015) * Math.exp(-t * decay);
    const v = (Math.sin(ph) + 0.2 * Math.sin(ph * 2)) * env * gain;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};

// --- SCENE CUES ---
// Scene 1: Independent pulses (t = 0.8, 1.8, 2.8, 4.2)
addDrop(0.1, 0.25, 65, 8);
addTick(0.8, 0.12, -0.3, 1400);
addTick(1.8, 0.12, 0.0, 1600);
addTick(2.8, 0.12, 0.3, 1800);
addTick(4.5, 0.16, 0.0, 2200);

// Scene 2: Connected transition (t = 7.0s)
addDrop(7.0, 0.3, 58, 6);
addChime(7.05, 2.5, 220.0, 0.18, 0); // A3
// Objective drop & task links
addTick(8.2, 0.16, 0.0, 3000);
addTick(9.0, 0.18, -0.25, 3200);
addTick(9.6, 0.18, 0.0, 3400);
addTick(10.2, 0.18, 0.25, 3600);

// Scene 3: Four Pillars (t = 14.0s - 26.0s)
addDrop(14.0, 0.28, 60, 7);
// Pillar 1: Runtimes
addChime(14.1, 2.0, 293.66, 0.14, -0.2); // D4
addTick(15.2, 0.15, -0.2, 2800);
addTick(16.5, 0.15, 0.2, 2800);

// Pillar 2: Tasks
addTick(18.2, 0.18, 0.0, 3400);
addChime(19.0, 2.2, 329.63, 0.15, 0.1); // E4

// Pillar 3: MCP
addTick(21.4, 0.16, -0.15, 3200);
addChime(22.0, 2.0, 392.00, 0.15, 0.0); // G4

// Pillar 4: Skills
addTick(23.8, 0.16, 0.2, 3000);
addChime(24.4, 2.0, 440.00, 0.16, 0.2); // A4

// Scene 4: Real UI (t = 26.0s)
addDrop(26.0, 0.24, 70, 9);
addTick(26.1, 0.14, 0, 1800);
// Terminal micro-ticks
for (let t = 27.5; t < 33.0; t += 0.55) {
  addTick(t, 0.03, ((t * 7) % 2 === 0 ? -0.15 : 0.15), 3600);
}

// Scene 5: Positioning Shift (t = 33.5s)
addDrop(33.5, 0.32, 52, 6);
addChime(33.55, 3.0, 220.0, 0.22, 0); // A3
addChime(33.55, 3.0, 329.63, 0.18, 0.1); // E4
addTick(35.2, 0.18, 0.0, 2800);
addTick(37.0, 0.18, 0.0, 3200);

// Scene 6: Brand Reveal (t = 39.5s - 45.0s)
// Ascending resolve chord (A major 9th: A2, E3, A3, C#4, E4, G#4)
const brandChord = [
  { f: 110.0, g: 0.26, pan: 0 },
  { f: 164.81, g: 0.22, pan: -0.2 },
  { f: 220.0, g: 0.20, pan: 0.2 },
  { f: 277.18, g: 0.18, pan: -0.1 },
  { f: 329.63, g: 0.16, pan: 0.1 },
  { f: 415.30, g: 0.12, pan: 0.25 },
];
brandChord.forEach((note) => {
  addChime(39.6, 5.4, note.f, note.g, note.pan, 0.5);
});
addTick(39.6, 0.15, 0, 4200, 40);

// --- Master Normalization & 16-bit WAV Export ---
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const norm = 0.76 / (peak || 1);
const pcm = Buffer.alloc(N * 4);
const fadeIn = Math.floor(0.04 * SR);
const fadeOut = Math.floor(44.2 * SR);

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
const outPath = path.join(here, "..", "public", "audio", "score-v15.wav");
fs.writeFileSync(outPath, Buffer.concat([header, pcm]));
console.log(`Generated score-v15.wav (${(fs.statSync(outPath).size / 1024 / 1024).toFixed(2)} MB)`);
