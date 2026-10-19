/**
 * Synthesises the sound-design stem for the V6 commercial.
 *
 *   node scripts/make-audio-v6.mjs
 *
 * Every effect is synthesised from seeded noise and simple oscillators -- no
 * samples, no libraries, no network. The result is a 30.000 s, 48 kHz stereo WAV
 * with one event per entry in the `SFX` table of src/v6/timeline.ts.
 *
 * The event list is read out of the TypeScript source rather than duplicated
 * here, so the audio cannot drift from the picture: change a frame in the
 * timeline and the effect follows on the next run.
 *
 * Design notes
 * - Restrained by intent: transients are short and the low end is reserved for
 *   three moments only (the Enter, the reveal impact, the signature). Nothing
 *   should read as a sci-fi interface.
 * - Stems are deliberately mixed at moderate level; the composition applies
 *   SFX_GAIN on top, and the mix is verified against the rendered MP4.
 */
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.join(HERE, "..");
const SRC = path.join(ROOT, "src", "v6", "timeline.ts");
const OUT = path.join(ROOT, "public", "audio", "sfx-v6.wav");

const SR = 48000;
const FPS = 30;
const DURATION = 900;
const FRAMES = Math.round((SR * DURATION) / FPS); // 1 440 000 samples

// --- read the event table out of the timeline -------------------------------
const source = readFileSync(SRC, "utf8");
const match = source.match(/export const SFX = \{([\s\S]*?)\n\} as const;/);
if (!match) {
  throw new Error("Could not locate `export const SFX` in src/v6/timeline.ts");
}
const SFX = new Function(`"use strict"; return ({${match[1]}});`)();
const at = (name) => {
  if (typeof SFX[name] !== "number") throw new Error(`SFX.${name} is missing from the timeline`);
  return SFX[name] / FPS;
};

// --- a seeded noise source, so every run is identical ------------------------
const mulberry32 = (a) => () => {
  a |= 0;
  a = (a + 0x6d2b79f5) | 0;
  let t = Math.imul(a ^ (a >>> 15), 1 | a);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const noise = mulberry32(0xc07e7e);

const L = new Float32Array(FRAMES);
const R = new Float32Array(FRAMES);

const add = (i, l, r) => {
  if (i >= 0 && i < FRAMES) {
    L[i] += l;
    R[i] += r;
  }
};

/** Render `fn(i, n) -> [l, r]` starting at `sec`, for `dur` seconds. */
const render = (sec, dur, fn) => {
  const start = Math.round(sec * SR);
  const n = Math.round(dur * SR);
  for (let i = 0; i < n; i++) {
    const [l, r] = fn(i, n);
    add(start + i, l, r);
  }
};

/** Percussive envelope: instant attack, exponential decay. */
const hit = (t, dur, curve = 1) => {
  const x = Math.max(0, Math.min(1, t / dur));
  return Math.pow(1 - x, curve);
};

/** Swelling envelope: ramps up, then falls away. */
const swellEnv = (t, dur) => {
  const x = Math.max(0, Math.min(1, t / dur));
  return Math.sin(Math.PI * x) ** 1.6;
};

// --- voices -------------------------------------------------------------------

/** A dry, high transient. Fingers on a keyboard, a cursor settling. */
const tick = (sec, { gain = 0.16, color = 0.62, freq = 2400, body = 0.3 } = {}) =>
  render(sec, 0.07, (i, n) => {
    const e = hit(i, n, 3.4);
    const nz = (noise() * 2 - 1) * e;
    const ring = Math.sin((2 * Math.PI * freq * i) / SR) * e * e * body;
    const l = nz * color * gain + ring * gain;
    const r = nz * color * gain * 0.9 + ring * gain;
    return [l, r];
  });

/** A key press: transient plus a short, rounded low body. */
const key = (sec, { gain = 0.2, freq = 165 } = {}) =>
  render(sec, 0.11, (i, n) => {
    const e = hit(i, n, 4.2);
    const nz = (noise() * 2 - 1) * hit(i, n, 7) * 0.7;
    const lo = Math.sin((2 * Math.PI * freq * i) / SR) * hit(i, n, 2.2);
    const hi = Math.sin((2 * Math.PI * 3100 * i) / SR) * e * 0.25;
    return [(nz + lo * 0.85 + hi) * gain, (nz * 0.8 + lo * 0.85 + hi) * gain];
  });

/** A line break: the key, then a deeper confirming thump. */
const thump = (sec, { gain = 0.42, freq = 92, dur = 0.55 } = {}) =>
  render(sec, dur, (i, n) => {
    const e = hit(i, n, 2.6);
    // Slight downward pitch bend gives weight without a pitch sweep artefact.
    const f = freq * (1 + 0.35 * Math.min(1, i / (SR * 0.08)));
    const s = Math.sin((2 * Math.PI * f * i) / SR) * e;
    const click = (noise() * 2 - 1) * hit(i, n, 26) * 0.5;
    return [(s + click) * gain, (s + click) * gain];
  });

/** Filtered noise that opens up: a panel arriving, a block retracting. */
const whoosh = (sec, { gain = 0.2, dur = 0.4, rise = true, pan = 0 } = {}) => {
  // Filter state is local to each call, so events never bleed into one another.
  let fl = 0;
  let fr = 0;
  return render(sec, dur, (i, n) => {
    const x = i / n;
    const e = swellEnv(i, n);
    // Time-varying one-pole: the cutoff climbs across the gesture.
    const cut = rise ? 0.06 + 0.5 * x : 0.55 - 0.45 * x;
    const a = noise() * 2 - 1;
    const b = noise() * 2 - 1;
    fl += (a - fl) * cut;
    fr += (b - fr) * cut;
    const l = fl * e * gain * (1 - Math.max(0, pan));
    const r = fr * e * gain * (1 + Math.min(0, pan));
    return [l, r];
  });
};

/** A short, clean sine ping with one harmonic. Confirms without shouting. */
const ping = (sec, { gain = 0.16, freq = 1180, dur = 0.3, pan = 0 } = {}) =>
  render(sec, dur, (i, n) => {
    const e = hit(i, n, 3);
    const a = Math.sin((2 * Math.PI * freq * i) / SR) * e;
    const b = Math.sin((2 * Math.PI * freq * 2.01 * i) / SR) * e * 0.3;
    const v = (a + b) * gain;
    return [v * (1 + pan * 0.4), v * (1 - pan * 0.4)];
  });

/** Two-step confirmation, used once when the third agent lands. */
const confirm = (sec, { gain = 0.14 } = {}) => {
  ping(sec, { gain, freq: 740, dur: 0.12 });
  ping(sec + 0.07, { gain, freq: 1110, dur: 0.22 });
};

/** An incoming riser: builds energy towards a moment that has not happened yet. */
const riser = (sec, { gain = 0.24, dur = 1.4 } = {}) => {
  let fl = 0;
  return render(sec, dur, (i, n) => {
    const x = i / n;
    const e = Math.pow(x, 2.4);
    const cut = 0.04 + 0.42 * x;
    fl += (noise() * 2 - 1 - fl) * cut;
    // A faint low tone underneath keeps it musical rather than windy.
    const lo = Math.sin((2 * Math.PI * (70 + 60 * x) * i) / SR) * e * 0.35;
    const v = (fl * 0.9 + lo) * e * gain;
    return [v, v];
  });
};

/** The reveal: sub impact plus a bright, short transient. */
const impact = (sec, { gain = 0.55, freq = 54 } = {}) =>
  render(sec, 1.1, (i, n) => {
    const sub = Math.sin((2 * Math.PI * freq * i) / SR) * hit(i, n, 2.2);
    const mid = Math.sin((2 * Math.PI * 148 * i) / SR) * hit(i, n, 6) * 0.5;
    const air = (noise() * 2 - 1) * hit(i, n, 11) * 0.42;
    const v = (sub * 0.9 + mid + air) * gain;
    return [v, v];
  });

// --- the event list ------------------------------------------------------------
const S = SFX;

// 00:00 — the cursor arrives.
tick(at("cursor"), { gain: 0.14, freq: 1900 });

// 00:01 — four word groups type in.
key(S.key1 / FPS, { gain: 0.19 });
key(S.key2 / FPS, { gain: 0.19 });
key(S.key3 / FPS, { gain: 0.19 });
key(S.key4 / FPS, { gain: 0.22 });

// Enter: a heavier key, answered by a single confirming thump.
key(S.enter / FPS, { gain: 0.26, freq: 130 });
thump(S.enter / FPS + 0.05, { gain: 0.34 });

// 00:02 — the branch: three gestures, rising, that build the rail.
[S.branch1, S.branch2, S.branch3].forEach((f, i) => {
  whoosh(f / FPS, { gain: 0.15 + i * 0.03, dur: 0.34, pan: -0.3 + i * 0.3 });
});

// 00:03-00:06 — the three panels land, then the third confirms.
[S.snap1, S.snap2, S.snap3].forEach((f) => {
  const t = f / FPS;
  tick(t, { gain: 0.3, color: 0.5, freq: 3200, body: 0.5 });
  thump(t, { gain: 0.2, freq: 150, dur: 0.22 });
});
confirm(S.confirm / FPS, { gain: 0.13 });

// 00:07-00:09 — energy leaves the CORTEX node for each agent.
[S.wire1, S.wire2, S.wire3].forEach((f, i) => {
  ping(f / FPS, { gain: 0.15, freq: 980 + i * 190, dur: 0.34, pan: -0.4 + i * 0.4 });
  whoosh(f / FPS, { gain: 0.1, dur: 0.42, pan: -0.35 + i * 0.35 });
});

// 00:09-00:14 — the three benefits.
[S.benefit1, S.benefit2, S.benefit3].forEach((f, i) => {
  const t = f / FPS;
  tick(t, { gain: 0.16, freq: 2600, body: 0.35 });
  ping(t + 0.03, { gain: 0.09, freq: 880 + i * 120, dur: 0.26, pan: i === 1 ? 0 : i === 0 ? -0.35 : 0.35 });
});

// 00:14 — the riser under the transformation. It rises monotonically and is cut
// dead at frame 466 so the held breath that follows lands as true silence.
riser(S.swell / FPS, { gain: 0.2, dur: 1.55 });

// 00:16 — the reveal. The loudest single event in the film. Nothing is allowed
// to start before it: the held breath that precedes it has to be real silence,
// so the impact is preceded by the riser's hard cut, not by a lead-in.
impact(S.impact / FPS, { gain: 0.6 });

// 00:17-00:19 — the dashboard populates.
ping(S.kpiTick / FPS, { gain: 0.13, freq: 1040, dur: 0.24 });
ping(S.chartTick / FPS, { gain: 0.12, freq: 1320, dur: 0.26, pan: 0.2 });

// 00:20 — the pointer arrives, selects, and the picture redraws.
tick(S.cursorArrive / FPS, { gain: 0.2, freq: 2900, body: 0.4 });
tick(S.click / FPS, { gain: 0.3, color: 0.6, freq: 3400, body: 0.55 });
ping(S.click / FPS + 0.03, { gain: 0.13, freq: 1480, dur: 0.3 });
whoosh(S.redraw / FPS, { gain: 0.13, dur: 0.44, rise: true });

// 00:23-00:24 — the signature lands twice.
[S.sig1, S.sig2].forEach((f, i) => {
  const t = f / FPS;
  thump(t, { gain: i === 0 ? 0.36 : 0.3, freq: i === 0 ? 84 : 76, dur: 0.7 });
  tick(t, { gain: 0.18, freq: 3000, body: 0.4 });
});

// 00:25 — the mark.
impact(S.mark / FPS, { gain: 0.34, freq: 74 });
ping(S.mark / FPS + 0.02, { gain: 0.12, freq: 1560, dur: 0.4 });

// 00:28 — the address.
tick(S.domain / FPS, { gain: 0.16, freq: 2200, body: 0.45 });
ping(S.domain / FPS + 0.05, { gain: 0.08, freq: 990, dur: 0.5 });

// --- safety: nothing may peak past -1 dBFS before the composition gain -------
let peak = 0;
for (let i = 0; i < FRAMES; i++) peak = Math.max(peak, Math.abs(L[i]), Math.abs(R[i]));
const ceiling = 0.72;
const scale = peak > ceiling ? ceiling / peak : 1;
if (scale < 1) console.log(`  normalised by ${(20 * Math.log10(scale)).toFixed(2)} dB`);

// --- write 16-bit stereo WAV ---------------------------------------------------
const bytes = FRAMES * 4;
const buf = Buffer.alloc(44 + bytes);
buf.write("RIFF", 0, "ascii");
buf.writeUInt32LE(36 + bytes, 4);
buf.write("WAVE", 8, "ascii");
buf.write("fmt ", 12, "ascii");
buf.writeUInt32LE(16, 16);
buf.writeUInt16LE(1, 20); // PCM
buf.writeUInt16LE(2, 22); // stereo
buf.writeUInt32LE(SR, 24);
buf.writeUInt32LE(SR * 4, 28);
buf.writeUInt16LE(4, 32);
buf.writeUInt16LE(16, 34);
buf.write("data", 36, "ascii");
buf.writeUInt32LE(bytes, 40);

for (let i = 0; i < FRAMES; i++) {
  const l = Math.max(-1, Math.min(1, L[i] * scale));
  const r = Math.max(-1, Math.min(1, R[i] * scale));
  buf.writeInt16LE(Math.round(l * 32767), 44 + i * 4);
  buf.writeInt16LE(Math.round(r * 32767), 44 + i * 4 + 2);
}

mkdirSync(path.dirname(OUT), { recursive: true });
writeFileSync(OUT, buf);

console.log(`sfx    public/audio/sfx-v6.wav  ${(FRAMES / SR).toFixed(3)} s  ${buf.length} bytes`);
console.log(`events ${Object.keys(SFX).length} read from src/v6/timeline.ts`);
console.log(`peak   ${(20 * Math.log10(Math.max(peak * scale, 1e-6))).toFixed(2)} dBFS`);
