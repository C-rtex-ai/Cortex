import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const SR = 48000;
const DUR = 30;
const N = SR * DUR;

const dry = [new Float64Array(N), new Float64Array(N)];
const wet = [new Float64Array(N), new Float64Array(N)];

const clamp01 = (v) => Math.min(1, Math.max(0, v));

const seg = (t, points) => {
  if (t <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    if (t <= points[i][0]) {
      const [t0, v0] = points[i - 1];
      const [t1, v1] = points[i];
      return v0 + ((v1 - v0) * (t - t0)) / (t1 - t0);
    }
  }
  return points[points.length - 1][1];
};

const mulberry32 = (seed) => () => {
  seed |= 0;
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

const addOsc = (
  t0,
  dur,
  freq,
  gainFn,
  { pan = 0, harmonics = [[1, 1]], dest = dry } = {},
) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  const gl = Math.cos(((pan + 1) * Math.PI) / 4);
  const gr = Math.sin(((pan + 1) * Math.PI) / 4);
  const phases = harmonics.map(() => 0);
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const absT = t0 + k / SR;
    const f = typeof freq === "function" ? freq(absT) : freq;
    const g = gainFn(absT);
    if (g === 0) {
      for (let h = 0; h < harmonics.length; h++) {
        phases[h] += (2 * Math.PI * f * harmonics[h][0]) / SR;
      }
      continue;
    }
    let v = 0;
    for (let h = 0; h < harmonics.length; h++) {
      phases[h] += (2 * Math.PI * f * harmonics[h][0]) / SR;
      v += Math.sin(phases[h]) * harmonics[h][1];
    }
    const s = v * g;
    dest[0][i] += s * gl;
    dest[1][i] += s * gr;
  }
};

const addNoise = (
  t0,
  dur,
  gainFn,
  { cutoffFn = () => 800, pan = 0, dest = dry, seed = 1234 } = {},
) => {
  const i0 = Math.floor(t0 * SR);
  const n = Math.floor(dur * SR);
  const gl = Math.cos(((pan + 1) * Math.PI) / 4);
  const gr = Math.sin(((pan + 1) * Math.PI) / 4);
  const rnd = mulberry32(seed);
  let yl = 0;
  let yr = 0;
  for (let k = 0; k < n; k++) {
    const i = i0 + k;
    if (i < 0 || i >= N) continue;
    const absT = t0 + k / SR;
    const g = gainFn(absT);
    const fc = cutoffFn(absT);
    const a = 1 - Math.exp((-2 * Math.PI * fc) / SR);
    const xl = rnd() * 2 - 1;
    const xr = rnd() * 2 - 1;
    yl += (xl - yl) * a;
    yr += (xr - yr) * a;
    dest[0][i] += yl * g * gl;
    dest[1][i] += yr * g * gr;
  }
};

// --- A. sub drone -------------------------------------------------------
addOsc(
  0,
  30,
  55,
  (t) =>
    seg(t, [
      [0, 0],
      [0.5, 0.11],
      [6.9, 0.11],
      [7.14, 0.025],
      [7.5, 0.055],
      [9.0, 0.13],
      [22.0, 0.15],
      [26.3, 0.15],
      [26.46, 0],
      [30, 0],
    ]),
  { harmonics: [[1, 1], [2, 0.16]] },
);

// --- B. pads ------------------------------------------------------------
const pad = (t0, dur, freqs, env) => {
  freqs.forEach((f, index) => {
    addOsc(t0, dur, f, env, {
      pan: index % 2 === 0 ? -0.45 : 0.45,
      harmonics: [
        [1, 0.55],
        [1.0035, 0.4],
        [0.9965, 0.4],
        [2, 0.09],
      ],
      dest: wet,
    });
  });
};

pad(
  7.3,
  12.0,
  [110, 164.81, 220, 261.63],
  (t) =>
    seg(t, [
      [7.3, 0],
      [8.8, 0.055],
      [17.0, 0.055],
      [18.8, 0],
    ]),
);
pad(
  17.0,
  9.6,
  [87.31, 130.81, 174.61, 220],
  (t) =>
    seg(t, [
      [17.0, 0],
      [18.8, 0.055],
      [26.3, 0.07],
      [26.45, 0],
    ]),
);

// --- C. fragmentation texture (3.5s - 7.05s) ----------------------------
addNoise(
  3.5,
  3.6,
  (t) =>
    seg(t, [
      [3.5, 0],
      [4.6, 0.05],
      [6.5, 0.09],
      [7.0, 0.09],
      [7.1, 0],
    ]),
  { cutoffFn: (t) => 400 + 1500 * clamp01((t - 3.5) / 3.5), seed: 7 },
);
addOsc(
  4.0,
  3.1,
  110,
  (t) =>
    seg(t, [
      [4.0, 0],
      [5.0, 0.03],
      [6.9, 0.03],
      [7.05, 0],
    ]),
  { pan: -0.4 },
);
addOsc(
  4.0,
  3.1,
  116.6,
  (t) =>
    seg(t, [
      [4.0, 0],
      [5.0, 0.03],
      [6.9, 0.03],
      [7.05, 0],
    ]),
  { pan: 0.4 },
);

// --- D. ticks on panel entrances ---------------------------------------
const tick = (t0, gain, pan) => {
  addOsc(
    t0,
    0.06,
    2100,
    (t) => gain * Math.exp(-(t - t0) * 110) * Math.min(1, (t - t0) / 0.003),
    { pan, harmonics: [[1, 1], [1.7, 0.35]] },
  );
  addNoise(
    t0,
    0.04,
    (t) => 0.5 * gain * Math.exp(-(t - t0) * 150),
    { cutoffFn: () => 5000, pan, seed: 99 + Math.floor(t0 * 100) },
  );
};
[1.6, 2.0, 2.4, 3.6, 4.4, 5.6].forEach((t0, index) =>
  tick(t0, 0.05, index % 2 === 0 ? -0.3 : 0.3),
);

// --- E. brand-turn impact (7.35s) --------------------------------------
addOsc(
  7.35,
  2.2,
  (t) => 96 - 52 * clamp01((t - 7.35) / 0.4),
  (t) =>
    t < 7.35
      ? 0
      : 0.3 * Math.exp(-(t - 7.35) * 3.4) * Math.min(1, (t - 7.35) / 0.005),
  { harmonics: [[1, 1], [2, 0.12]] },
);
addNoise(
  7.35,
  0.6,
  (t) => 0.09 * Math.exp(-(t - 7.35) * 7),
  { cutoffFn: () => 320, seed: 4242, dest: wet },
);

// --- F. pulse bed (11s - 26.4s) ----------------------------------------
for (let t = 11.0; t < 26.4; t += t >= 22.0 ? 0.4 : 0.8) {
  const gain = t >= 22.0 ? 0.095 : 0.08;
  addOsc(
    t,
    0.4,
    (tt) => 62 - 18 * clamp01((tt - t) / 0.12),
    (tt) =>
      tt < t
        ? 0
        : gain * Math.exp(-(tt - t) * 10) * Math.min(1, (tt - t) / 0.005),
    { harmonics: [[1, 1], [3, 0.06]] },
  );
}

// --- G. build to the climax (22s - 26.4s) -------------------------------
addOsc(
  22.0,
  4.45,
  (t) => 170 * Math.pow(2, (clamp01((t - 22) / 4.4) * 1.7)),
  (t) =>
    seg(t, [
      [22.0, 0],
      [25.4, 0.055],
      [26.3, 0.065],
      [26.42, 0],
    ]),
  { pan: -0.15 },
);
addNoise(
  22.0,
  4.45,
  (t) =>
    seg(t, [
      [22.0, 0],
      [25.6, 0.04],
      [26.3, 0.05],
      [26.42, 0],
    ]),
  {
    cutoffFn: (t) => 500 + 4200 * clamp01((t - 22) / 4.4),
    seed: 31337,
    dest: wet,
  },
);

// --- H. gate the body right before the signature ------------------------
const gate = (t) =>
  seg(t, [
    [0, 1],
    [26.36, 1],
    [26.5, 0],
    [30, 0],
  ]);
for (let i = 0; i < N; i++) {
  const g = gate(i / SR);
  dry[0][i] *= g;
  dry[1][i] *= g;
  wet[0][i] *= g;
  wet[1][i] *= g;
}

// --- I. signature motif (26.7s - 30s) -----------------------------------
const motif = [new Float64Array(N), new Float64Array(N)];
[
  [26.72, 440, -0.25],
  [27.12, 523.25, 0],
  [27.55, 659.25, 0.25],
].forEach(([t0, f, pan]) => {
  addOsc(
    t0,
    30 - t0,
    f,
    (t) =>
      t < t0
        ? 0
        : 0.16 * Math.exp(-(t - t0) * 1.5) * Math.min(1, (t - t0) / 0.004),
    { pan, harmonics: [[1, 1], [2, 0.22], [3, 0.07]], dest: motif },
  );
});
const delaySamples = Math.floor(0.16 * SR);
for (let i = delaySamples; i < N; i++) {
  motif[0][i] += motif[1][i - delaySamples] * 0.3;
  motif[1][i] += motif[0][i - delaySamples] * 0.28;
}
for (let i = 0; i < N; i++) {
  dry[0][i] += motif[0][i];
  dry[1][i] += motif[1][i];
  wet[0][i] += motif[0][i] * 0.5;
  wet[1][i] += motif[1][i] * 0.5;
}

// final sub note
addOsc(
  28.05,
  1.95,
  55,
  (t) =>
    seg(t, [
      [28.05, 0],
      [28.2, 0.1],
      [29.3, 0.09],
      [30, 0],
    ]),
  { harmonics: [[1, 1], [2, 0.2]] },
);

// --- J. light reverb on the wet bus -------------------------------------
const combs = [
  [0.0297, 0.7],
  [0.0371, 0.67],
  [0.0411, 0.65],
  [0.0437, 0.62],
];
for (let ch = 0; ch < 2; ch++) {
  const input = wet[ch];
  const out = new Float64Array(N);
  for (const [time, fb] of combs) {
    const d = Math.floor(time * SR);
    const line = new Float64Array(d);
    let idx = 0;
    let lp = 0;
    for (let i = 0; i < N; i++) {
      const delayed = line[idx];
      out[i] += delayed;
      lp += (input[i] + delayed * fb - lp) * 0.35;
      line[idx] = lp;
      idx = (idx + 1) % d;
    }
  }
  dry[ch].set(
    Float64Array.from(dry[ch], (v, i) => v + (out[i] / combs.length) * 0.42),
  );
}

// --- K. master -----------------------------------------------------------
let peak = 0;
for (let i = 0; i < N; i++) {
  peak = Math.max(peak, Math.abs(dry[0][i]), Math.abs(dry[1][i]));
}
const normalise = 0.72 / (peak || 1);
const fadeIn = Math.floor(0.25 * SR);
const fadeOutStart = Math.floor(29.3 * SR);
const smootherstep = (x) => x * x * (3 - 2 * x);

const pcm = Buffer.alloc(N * 4);
const stats = [];
let secPeak = 0;
let secSum = 0;
for (let i = 0; i < N; i++) {
  let fade = 1;
  if (i < fadeIn) fade = smootherstep(i / fadeIn);
  if (i >= fadeOutStart) fade = smootherstep((N - i) / (N - fadeOutStart));
  const l = Math.tanh(dry[0][i] * normalise * 1.05) * fade;
  const r = Math.tanh(dry[1][i] * normalise * 1.05) * fade;
  pcm.writeInt16LE(Math.max(-32768, Math.min(32767, Math.round(l * 32767))), i * 4);
  pcm.writeInt16LE(
    Math.max(-32768, Math.min(32767, Math.round(r * 32767))),
    i * 4 + 2,
  );
  secPeak = Math.max(secPeak, Math.abs(l), Math.abs(r));
  secSum += l * l + r * r;
  if ((i + 1) % SR === 0) {
    stats.push(
      `t=${String((i + 1) / SR).padStart(2)}s peak=${secPeak.toFixed(3)} rms=${Math.sqrt(secSum / (2 * SR)).toFixed(4)}`,
    );
    secPeak = 0;
    secSum = 0;
  }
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
const out = path.join(here, "..", "public", "audio", "score.wav");
fs.writeFileSync(out, Buffer.concat([header, pcm]));
console.log(`wrote ${out} (${(44 + pcm.length) / 1e6 | 0} MB, ${DUR}s @ ${SR}Hz)`);
console.log(stats.join("\n"));
