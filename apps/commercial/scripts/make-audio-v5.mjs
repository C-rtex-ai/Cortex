// V5 score: "ONE DEVELOPER. A WHOLE TEAM." (33 s).
// Same restrained family as V1-V4, distinct arrangement:
//   - breathing filtered-noise bed + 55 Hz sub from the cold open; one terminal
//     activates (soft thump + tick), copy beats land as ticks
//   - 5-12 s: rhythmic pulse layer starts (0.5 s grid) as the team assembles;
//     three entry ticks with a soft A3 note each
//   - 12-21 s: density rises; a task whoosh drops onto the wrong terminal
//     (dry buzz), correction whoosh with a clean green landing; output pips
//     into the review tray; a stalled pip for the pending output; quick
//     alternating attention ticks; then a held pocket 20.8-21.6 s
//   - 21.6-29 s: reorganisation sweep + three settling thumps, structural
//     ticks, dispatch pips with E3-G3-A3 landings, slow pad + 1 Hz pulse
//   - 29-33 s: endcard resolve E3-A3-C4 + 55 Hz tail, quiet url tick
// No reverb, no boom, no riser. Everything deterministic (seeded PRNG).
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
    if (t >= 5 && t < 12) {
      lvl *= 1.15;
    } else if (t >= 12 && t < 16) {
      lvl *= 1.3;
    } else if (t >= 16 && t < 20.8) {
      lvl *= 1.45;
    } else if (t >= 20.8 && t < 21.6) {
      lvl *= 0.18; // held breath before the reorganisation
      fc = 170;
    } else if (t >= 21.6 && t < 24) {
      lvl *= 1.1;
      fc += 100;
    } else if (t >= 24 && t < 28.5) {
      lvl *= 1.0;
      fc += 150; // cleaner, more open once the structure stands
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
  let ph = 0;
  const iEnd = Math.floor(21.6 * SR);
  for (let i = 0; i < iEnd; i++) {
    const t = i / SR;
    ph += (2 * Math.PI * 55) / SR;
    let g = 0.045 * (1 + 0.25 * Math.sin(2 * Math.PI * 0.35 * t));
    if (t < 0.4) g *= t / 0.4;
    if (t > 20.6) g *= Math.max(0, 1 - (t - 20.6) / 1.0);
    L[i] += Math.sin(ph) * g;
    R[i] += Math.sin(ph) * g;
  }
  let ph2 = 0;
  const j0 = Math.floor(21.6 * SR);
  for (let i = j0; i < N; i++) {
    const t = (i - j0) / SR;
    ph2 += (2 * Math.PI * 55) / SR;
    let g = 0.055;
    if (t > 8.9) g *= Math.max(0, 1 - (t - 8.9) / 1.2);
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

// scene 1 · one terminal activates (0.27 s), copy beats land
thump(0.27, 0.1, 120, 90, 5);
tick(0.28, 0.09, 0, 1800);
tick(0.87, 0.08, -0.1, 1600); // YOU DON'T NEED
tick(1.6, 0.09, 0.1, 1700); // task marker appears
note(1.6, 220.0, 0.04, 1.8, 0.1);
tick(2.07, 0.08, -0.05, 1600); // MORE HANDS.

// scene 2 · the team assembles; rhythmic layer begins
tick(5.73, 0.06, 0, 1500); // hero settles
tick(6.13, 0.1, -0.2, 1600); // IMPLEMENT enters
note(6.13, 220.0, 0.04, 1.8, -0.2);
tick(7.0, 0.1, 0.1, 1600); // TEST enters
note(7.0, 220.0, 0.04, 1.8, 0.1);
tick(7.87, 0.1, -0.1, 1600); // REVIEW enters
note(7.87, 220.0, 0.04, 1.8, -0.1);
for (let t = 5.0; t < 12.0; t += 0.5) thump(t, 0.055, 110, 85, 6);

// scene 3 · the cost
whoosh(12.87, 0.045, 500, 1400, 0.35, -0.15); // task departs
tick(12.9, 0.08, 0, 2000);
buzz(13.53, 0.055); // wrong terminal
tick(14.07, 0.05, 0, 900); // wrong line fades
whoosh(14.53, 0.05, 500, 1500, 0.35, 0.15); // correction
tick(14.6, 0.06, 0.1, 1800); // review tray header
tick(15.27, 0.1, 0, 2200); // green landing on REVIEW
note(15.27, 220.0, 0.05, 1.8, 0);
tick(15.73, 0.07, -0.1, 3000); // output pip 1
tick(16.87, 0.055, 0, 1800); // handoff stops short
tick(17.07, 0.07, 0.1, 3000); // output pip 2
tick(18.4, 0.05, 0, 2400); // third output stalls above the tray
tick(18.73, 0.05, 0, 2000); // pending label

// attentions compete (marker pings at 536/544/552/560/568/576 → /30)
for (let k = 0; k < 6; k++) {
  tick(17.87 + k * 0.267, 0.034, k % 2 === 0 ? -0.3 : 0.3, 2600);
}
thump(18.53, 0.05, 110, 85, 6); // white flash sweep 1
thump(19.27, 0.05, 110, 85, 6); // white flash sweep 2
for (let t = 15.0; t < 20.8; t += 0.33) tick(t, 0.016, t % 0.66 < 0.33 ? -0.25 : 0.25, 2400);
for (let t = 18.5; t < 20.6; t += 0.22) tick(t, 0.014, 0, 3200);
// (20.8-21.6 is the held pocket — bed only)

// scene 4 · the structure
whoosh(21.67, 0.05, 400, 1500, 0.9, 0);
thump(21.67, 0.09, 100, 80, 5);
thump(21.93, 0.09, 100, 80, 5);
thump(22.2, 0.09, 100, 80, 5);
tick(22.27, 0.055, 0, 2000); // ONE DEVELOPER.
tick(23.53, 0.05, -0.15, 1800); // trunk
tick(23.87, 0.05, 0.15, 1800); // rail
tick(24.33, 0.045, -0.1, 1800); // drops
tick(24.6, 0.06, 0, 2000); // A WHOLE TEAM.
tick(24.93, 0.1, 0, 2200); // pending output finally lands
note(24.93, 220.0, 0.05, 1.8, 0.1);
// dispatch pips, then green landings E3 - G3 - A3
tick(25.07, 0.08, -0.15, 2000);
whoosh(25.07, 0.03, 600, 1500, 0.5, -0.15);
tick(26.17, 0.08, 0, 2000);
whoosh(26.17, 0.03, 600, 1500, 0.4, 0);
tick(26.73, 0.08, 0.15, 2000);
whoosh(26.73, 0.03, 600, 1500, 0.5, 0.15);
tick(26.1, 0.1, 0, 2200);
note(26.1, 164.81, 0.055, 1.8, -0.1);
tick(26.67, 0.1, 0, 2200);
note(26.67, 196.0, 0.055, 1.8, 0);
tick(27.77, 0.1, 0, 2200);
note(27.77, 220.0, 0.06, 1.9, 0.1);

// resolution bed: clean pad + calm pulse
pad(23.0, 10.0, 0.05);
for (let t = 24.5; t < 28.6; t += 1.0) thump(t, 0.042, 105, 82, 7);

// scene 5 · endcard: quiet resolve, E3 - A3 - C4 + 55 Hz tail
note(29.03, 164.81, 0.13, 1.6, -0.12);
note(29.27, 220.0, 0.14, 1.7, 0);
note(29.53, 261.63, 0.13, 1.9, 0.12);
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
tick(31.2, 0.05, 0, 2000); // url appears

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
const out = path.join(here, "..", "public", "audio", "score-v5.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out}`);
