// Complete custom sound design and score for "DON'T FEED THE CHAOS" (35 seconds @ 48kHz stereo)
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DUR = 35.0; // 35 seconds
const N = Math.floor(SR * DUR);
const L = new Float64Array(N);
const R = new Float64Array(N);

const clamp01 = (v) => Math.min(1, Math.max(0, v));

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

// 1. Atmosphere: Subtle filtered noise bed & warm sub drone
// Cuts down sharply at 16.5s - 18.5s (Scene 3 freeze / deadpan stare)
{
  const rnd = mulberry32(424242);
  let lp = 0;
  let lp2 = 0;
  for (let i = 0; i < N; i++) {
    const t = i / SR;
    let gain = 0.04;
    let fc = 220;

    if (t < 4.5) {
      gain = 0.035 * (t / 1.5);
    } else if (t >= 4.5 && t < 11.0) {
      gain = 0.045 + 0.015 * Math.sin(2 * Math.PI * 0.25 * t);
      fc = 300;
    } else if (t >= 11.0 && t < 16.5) {
      gain = 0.06;
      fc = 350;
    } else if (t >= 16.5 && t < 18.5) {
      // THE FREEZE / NEAR SILENCE
      gain = 0.003;
      fc = 100;
    } else if (t >= 18.5 && t < 27.0) {
      // TRANSFORMATION - warm harmonic presence
      gain = 0.05;
      fc = 450;
    } else {
      // BRAND REVEAL - spacious, clean
      gain = 0.04 * Math.max(0, 1 - (t - 31.0) / 4.0);
      fc = 350;
    }

    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const x = rnd() * 2 - 1;
    lp += (x - lp) * a;
    lp2 += (lp - lp2) * a;

    // Sub drone (55Hz / A1)
    let sub = 0;
    if (t < 16.5 || t >= 18.5) {
      const subGain = (t >= 16.5 && t < 18.5) ? 0 : 0.04;
      sub = Math.sin(2 * Math.PI * 55.0 * t) * subGain;
    }

    L[i] += (lp2 * gain + sub) * 0.95;
    R[i] += (lp2 * gain + sub) * 0.85 + lp * gain * 0.1;
  }
}

// 2. Mechanical Click Generator (keystrokes, terminal snaps, tab pops)
const addClick = (t0, gain = 0.15, pan = 0, bright = 2400, decay = 80) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const dur = 0.06;
  const n = Math.floor(dur * SR);
  const rnd = mulberry32(Math.floor(t0 * 98765) + 11);
  let y = 0;
  const a = 1 - Math.exp((-2 * Math.PI * bright) / SR);

  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const x = rnd() * 2 - 1;
    y += (x - y) * a;
    const env = Math.exp(-t * decay) * Math.min(1, t / 0.001);
    // tiny resonant ping
    const ping = Math.sin(2 * Math.PI * (bright * 0.75) * t) * Math.exp(-t * 120) * 0.3;
    const v = (y + ping) * env * gain;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};

// 3. Heavy Mechanical Thump / Servo Clank
const addThump = (t0, gain = 0.2, freq = 80, decay = 12) => {
  const i0 = Math.floor(t0 * SR);
  const dur = 0.6;
  const n = Math.floor(dur * SR);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    const f = freq * Math.exp(-t * 5);
    const env = Math.exp(-t * decay) * Math.min(1, t / 0.005);
    const v = Math.sin(2 * Math.PI * f * t) * env * gain;
    L[i] += v;
    R[i] += v;
  }
};

// 4. Harmonic Tone / Monolith Entry / Resolve Chord
const addTone = (t0, dur, freq, gain = 0.15, pan = 0, attack = 0.02, decay = 2.0) => {
  const [gl, gr] = pans(pan);
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  let ph = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const t = k / SR;
    ph += (2 * Math.PI * freq) / SR;
    const env = Math.min(1, t / attack) * Math.exp(-t * decay);
    const harm = Math.sin(ph) + 0.25 * Math.sin(ph * 2) + 0.1 * Math.sin(ph * 3);
    const v = harm * env * gain;
    L[i] += v * gl;
    R[i] += v * gr;
  }
};

// --- SCENE 1 SFX (0 - 4.5s) ---
// Keystrokes
const keyTimes = [1.0, 1.25, 1.45, 1.7, 1.9, 2.15];
keyTimes.forEach((kt, idx) => {
  addClick(kt, 0.12, (idx % 2 === 0 ? -0.15 : 0.15), 3200, 120);
});
// Terminal expands snap
addClick(2.4, 0.22, 0, 1800, 60);
addThump(2.4, 0.15, 95, 15);

// --- SCENE 2 SFX (4.5 - 11.0s) Multiplication ---
const multTimes = [
  { t: 4.8, pan: 0.3, f: 1600 },
  { t: 5.4, pan: -0.35, f: 1700 },
  { t: 6.0, pan: 0.2, f: 1900 },
  { t: 6.5, pan: -0.25, f: 2100 },
  { t: 7.0, pan: 0.4, f: 2300 },
  { t: 7.4, pan: -0.4, f: 2400 },
  { t: 7.8, pan: 0.1, f: 2600 },
  { t: 8.2, pan: -0.2, f: 2800 },
  { t: 8.5, pan: 0.3, f: 3000 },
  { t: 8.8, pan: -0.3, f: 3100 },
  { t: 9.1, pan: 0.2, f: 3200 },
  { t: 9.4, pan: -0.1, f: 3400 },
  { t: 9.7, pan: 0.35, f: 3500 },
  { t: 10.0, pan: -0.35, f: 3600 },
  { t: 10.3, pan: 0.0, f: 3800 },
  { t: 10.5, pan: 0.2, f: 4000 },
  { t: 10.7, pan: -0.2, f: 4200 },
];
multTimes.forEach((m) => {
  addClick(m.t, 0.14, m.pan, m.f, 75);
  if (m.t % 1 < 0.2) addThump(m.t, 0.08, 120, 20);
});

// --- SCENE 3 SFX (11.0 - 18.5s) Tab Monster ---
// Sudden mechanical monster assembly
addThump(11.05, 0.32, 65, 8);
addClick(11.05, 0.25, -0.2, 1400, 40);
addClick(11.12, 0.22, 0.2, 1800, 45);

// Monster footsteps & awkward mechanical movements
const monsterStomps = [11.8, 12.6, 13.5, 14.3, 15.2];
monsterStomps.forEach((st, idx) => {
  addThump(st, 0.18, 55, 12);
  addClick(st + 0.04, 0.15, (idx % 2 === 0 ? -0.25 : 0.25), 900, 50);
});

// Close button click [X] -> rapid error spawn
addClick(14.6, 0.25, 0.1, 4000, 150);
addClick(14.75, 0.2, -0.3, 2200, 60);
addClick(14.85, 0.2, 0.3, 2400, 60);
addThump(14.85, 0.16, 110, 15);

// Monster blink / mechanical double tick
addClick(16.7, 0.08, -0.05, 3000, 140);
addClick(16.85, 0.08, 0.05, 3000, 140);
// Silence holds from 16.9 to 18.5s!

// --- SCENE 4 SFX (18.5 - 27.0s) Cortex Monolith & Transformation ---
// Monolith arrives: deep cinematic sub drop & crystalline green harmonic resonance
addThump(18.55, 0.38, 48, 6);
addTone(18.55, 3.5, 220.0, 0.22, 0, 0.04, 0.8); // A3
addTone(18.55, 3.5, 329.63, 0.18, 0.1, 0.05, 0.9); // E4
addTone(18.55, 3.5, 440.0, 0.14, -0.1, 0.06, 1.0); // A4

// Origami folding cascade & magnetic snap docking
const dockTimes = [
  19.8, 20.2, 20.5, 20.8, 21.1, 21.4, 21.7, 22.0, 22.3, 22.6, 22.9, 23.3, 23.7, 24.1, 24.5
];
dockTimes.forEach((dt, i) => {
  const pan = ((i % 5) - 2) * 0.2;
  addClick(dt, 0.16, pan, 1500 + i * 120, 65);
  addThump(dt, 0.07, 130 + i * 5, 25);
});

// Sync pulse
addTone(24.8, 2.5, 440.0, 0.18, 0, 0.02, 1.2);
addTone(24.8, 2.5, 554.37, 0.15, 0.1, 0.02, 1.2); // C#5
addTone(24.8, 2.5, 659.25, 0.15, -0.1, 0.02, 1.2); // E5

// --- SCENE 5 SFX (27.0 - 35.0s) Brand Reveal & Resolve ---
// Rich, warm, majestic resolve chord (A major 9th: A2, E3, A3, C#4, E4, G#4)
const chord = [
  { f: 110.0, g: 0.28, pan: 0 },       // A2
  { f: 164.81, g: 0.24, pan: -0.2 },   // E3
  { f: 220.0, g: 0.22, pan: 0.2 },    // A3
  { f: 277.18, g: 0.20, pan: -0.1 },   // C#4
  { f: 329.63, g: 0.18, pan: 0.1 },    // E4
  { f: 415.30, g: 0.12, pan: 0.25 },   // G#4
];

chord.forEach((note) => {
  addTone(27.2, 7.5, note.f, note.g, note.pan, 0.08, 0.45);
});
// Subtle final metallic ring
addClick(27.2, 0.14, 0, 4500, 40);

// --- Master output: normalize, soft-clip, 16-bit WAV ---
let peak = 0;
for (let i = 0; i < N; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const norm = 0.75 / (peak || 1);
const pcm = Buffer.alloc(N * 4);
const fadeIn = Math.floor(0.04 * SR);
const fadeOut = Math.floor(34.2 * SR);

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
header.writeUInt16LE(1, 20); // PCM
header.writeUInt16LE(2, 22); // 2 channels
header.writeUInt32LE(SR, 24);
header.writeUInt32LE(SR * 4, 28);
header.writeUInt16LE(4, 32);
header.writeUInt16LE(16, 34);
header.write("data", 36);
header.writeUInt32LE(pcm.length, 40);

const here = path.dirname(fileURLToPath(import.meta.url));
const outPath = path.join(here, "..", "public", "audio", "chaos-score.wav");
fs.writeFileSync(outPath, Buffer.concat([header, pcm]));
console.log(`Generated high-fidelity score: ${outPath} (${(fs.statSync(outPath).size / 1024 / 1024).toFixed(2)} MB)`);
