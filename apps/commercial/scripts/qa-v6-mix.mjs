/**
 * Mix verification for the V6 commercial.
 *
 *   node scripts/qa-v6-mix.mjs <mix.wav|mix.mp4> [score.wav] [voice-line.wav]
 *
 * Remotion's bundled ffmpeg is deliberately minimal on this machine: no
 * `volumedetect`, no `astats`, no `silenceremove`, no `tile`. So the numbers the
 * delivery report needs are measured here instead, straight from the PCM.
 *
 * Reports, in dBFS:
 *   - peak, and how many samples are at or near full scale (clipping)
 *   - RMS across the whole programme
 *   - RMS inside the named windows that carry the film's decisions: the held
 *     breath before the reveal, the reveal itself, narration running against a
 *     stretch of score only, and the resolving tail
 *   - the last moment that is not digital silence, so a clipped or truncated
 *     ending cannot pass unnoticed
 *
 * Pass the score and one narration line as extra arguments and it also derives
 * the voice-to-bed balance the mix should be producing. The composition's gain
 * constants are read out of src/v6/timeline.ts rather than repeated here, so
 * this script cannot drift from the mix it is checking.
 *
 * The score window (19.0-21.0 s) and the narration window (16.5-17.5 s) sit
 * under the same flat value of the macro envelope, so comparing them isolates
 * exactly one thing: the duck stepping the score back for the voice.
 */
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";

const ffmpeg = path.join(
  process.cwd(),
  "node_modules",
  "@remotion",
  "compositor-win32-x64-msvc",
  "ffmpeg.exe",
);

const [input, scoreArg, voiceArg] = process.argv.slice(2);
if (!input) {
  console.error("usage: node scripts/qa-v6-mix.mjs <file.wav|file.mp4> [score.wav] [voice.wav]");
  process.exit(1);
}

const db = (v) => (v <= 1e-7 ? -Infinity : 20 * Math.log10(v));

/** Decode anything ffmpeg reads into interleaved float samples. */
const decode = (file) => {
  const tmp = mkdtempSync(path.join(os.tmpdir(), "v6qa-"));
  const pcm = path.join(tmp, "x.wav");
  try {
    execFileSync(ffmpeg, [
      "-y", "-v", "error", "-i", file, "-c:a", "pcm_s16le", "-ar", "48000", "-ac", "2", pcm,
    ]);
    const buf = readFileSync(pcm);
    const ascii = (o, l) => buf.toString("ascii", o, o + l);
    if (ascii(0, 4) !== "RIFF" || ascii(8, 4) !== "WAVE") throw new Error(`${file}: not a WAV`);

    let off = 12;
    let dataOffset = -1;
    let dataLength = 0;
    let channels = 2;
    let sampleRate = 48000;
    let bits = 16;
    while (off + 8 <= buf.length) {
      const id = ascii(off, 4);
      const size = buf.readUInt32LE(off + 4);
      const body = off + 8;
      if (id === "fmt ") {
        // Read the format block in place: ffmpeg writes an 18-byte fmt (and
        // sometimes a fact chunk) for PCM, so fixed offsets are wrong.
        channels = buf.readUInt16LE(body + 2);
        sampleRate = buf.readUInt32LE(body + 4);
        bits = buf.readUInt16LE(body + 14);
      } else if (id === "data") {
        dataOffset = body;
        dataLength = size;
      }
      off = body + size + (size % 2);
    }
    if (dataOffset < 0) throw new Error(`${file}: no data chunk`);

    const bps = bits / 8;
    const total = Math.floor(dataLength / (bps * channels));
    const read = (i, c) => {
      const p = dataOffset + (i * channels + c) * bps;
      if (bits === 16) return buf.readInt16LE(p) / 32768;
      if (bits === 32) return buf.readInt32LE(p) / 2147483648;
      return (buf.readUInt8(p) - 128) / 128;
    };
    return { total, sampleRate, channels, read, label: file };
  } finally {
    rmSync(tmp, { recursive: true, force: true });
  }
};

const src = decode(input);
const { total, sampleRate, read, channels } = src;

// --- full-programme stats ------------------------------------------------------
let peak = 0;
let clipped = 0;
let sumSq = 0;
let lastAudible = 0;
const FLOOR = 40 / 32768; // ~-58 dBFS
for (let i = 0; i < total; i++) {
  let mono = 0;
  for (let c = 0; c < channels; c++) {
    const v = read(i, c);
    const a = Math.abs(v);
    if (a > peak) peak = a;
    if (a >= 32700 / 32768) clipped++;
    mono += v;
  }
  mono /= channels;
  sumSq += mono * mono;
  if (Math.abs(mono) > FLOOR) lastAudible = i / sampleRate;
}
const overallRms = Math.sqrt(sumSq / total);

// --- windowed envelope ---------------------------------------------------------
const win = Math.round(sampleRate * 0.05); // 50 ms
const buckets = [];
for (let start = 0; start < total; start += win) {
  let s = 0;
  let n = 0;
  for (let i = start; i < Math.min(start + win, total); i++) {
    let mono = 0;
    for (let c = 0; c < channels; c++) mono += read(i, c);
    mono /= channels;
    s += mono * mono;
    n++;
  }
  buckets.push({ t: start / sampleRate, rms: Math.sqrt(s / Math.max(1, n)) });
}

const windowRms = (from, to) => {
  const sel = buckets.filter((b) => b.t >= from && b.t < to);
  if (!sel.length) return 0;
  return Math.sqrt(sel.reduce((a, b) => a + b.rms * b.rms, 0) / sel.length);
};

const fileRms = (file) => {
  const d = decode(file);
  let s = 0;
  for (let i = 0; i < d.total; i++) {
    let mono = 0;
    for (let c = 0; c < d.channels; c++) mono += d.read(i, c);
    mono /= d.channels;
    s += mono * mono;
  }
  return Math.sqrt(s / d.total);
};

// The score's own level inside the narration window, so the comparison is
// against the same music the voice is competing with.
const scoreWindowRms = (file, from, to) => {
  const d = decode(file);
  const a = Math.round(from * d.sampleRate);
  const b = Math.min(d.total, Math.round(to * d.sampleRate));
  let s = 0;
  for (let i = a; i < b; i++) {
    let mono = 0;
    for (let c = 0; c < d.channels; c++) mono += d.read(i, c);
    mono /= d.channels;
    s += mono * mono;
  }
  return Math.sqrt(s / Math.max(1, b - a));
};

// --- gains, read from the timeline so this cannot drift -------------------------
const timeline = readFileSync(path.join(process.cwd(), "src", "v6", "timeline.ts"), "utf8");
const constant = (name) => {
  const m = timeline.match(new RegExp(`export const ${name} = ([0-9.]+)`));
  if (!m) throw new Error(`${name} not found in src/v6/timeline.ts`);
  return Number(m[1]);
};
const SCORE_BASE = constant("SCORE_BASE");
const VOICE_GAIN = constant("VOICE_GAIN");
const VOICE_DUCK = constant("VOICE_DUCK");

// --- the moments that matter ----------------------------------------------------
const moments = [
  ["narration lead-in    0.00-0.20s", 0.0, 0.2],
  // Measured 15.60-15.90: frames 468-477, strictly inside the held breath. The
  // window stops short of 478 because the score begins its ramp back up there,
  // and the codec's pre-ringing across that onset is not part of the silence.
  ["held breath         15.60-15.90s", 15.6, 15.9],
  ["reveal impact       16.00-16.50s", 16.0, 16.5],
  ["narration running   16.50-17.50s", 16.5, 17.5],
  ["score only          19.00-21.00s", 19.0, 21.0],
  ["proof hold          21.93-22.86s", 21.933, 22.866],
  ["resolved tail       28.00-29.90s", 28.0, 29.9],
];

const duration = total / sampleRate;
const pause = windowRms(15.6, 15.9);
const reveal = windowRms(16.0, 16.5);
const narration = windowRms(16.5, 17.5);
const scoreOnly = windowRms(19.0, 21.0);

console.log(`file     ${input}`);
console.log(
  `format   ${channels} ch  ${sampleRate} Hz  ${duration.toFixed(3)} s  (${total} samples)`,
);
console.log("");
console.log(`peak     ${db(peak).toFixed(2)} dBFS`);
console.log(`clip     ${clipped} sample${clipped === 1 ? "" : "s"} at or above -0.02 dBFS`);
console.log(`rms      ${db(overallRms).toFixed(2)} dBFS`);
console.log(`last     ${lastAudible.toFixed(3)} s  (last moment above -58 dBFS)`);
console.log("");
console.log("windows (RMS)");
for (const [label, a, b] of moments) {
  console.log(`  ${label}  ${db(windowRms(a, b)).toFixed(2)} dBFS`);
}
console.log("");

const breathContrast = db(pause) - db(reveal);
const duckApplied = db(narration) - db(scoreOnly);

const checks = [
  // AAC carries ~16 ms of encoder priming, so the container reports a hair over
  // 30 s. The picture is asserted separately against the frame count.
  [
    "audio covers the full 30.000 s programme",
    duration >= 29.99 && duration <= 30.05,
    `${duration.toFixed(3)} s`,
  ],
  ["nothing clipped", clipped === 0, `${clipped} samples`],
  ["held breath is silent (< -50 dBFS)", db(pause) < -50, `${db(pause).toFixed(1)} dBFS`],
  ["breath is >= 20 dB under the reveal", breathContrast <= -20, `${breathContrast.toFixed(1)} dB`],
  [
    "score steps back for the narration (>= 3 dB)",
    duckApplied <= -3,
    `${duckApplied.toFixed(1)} dB`,
  ],
  ["programme runs to the end", lastAudible > 28.5, `${lastAudible.toFixed(2)} s`],
];

// --- voice-to-bed balance, derived from the stems -------------------------------
if (scoreArg && voiceArg) {
  const scoreInWindow = scoreWindowRms(scoreArg, 16.5, 17.5);
  const voice = fileRms(voiceArg);
  const voiceInMix = voice * VOICE_GAIN;
  const bedInMix = scoreInWindow * SCORE_BASE * VOICE_DUCK;
  const lift = db(voiceInMix) - db(bedInMix);
  console.log("balance (derived from stems and the composition's gains)");
  console.log(`  score stem, narration window   ${db(scoreInWindow).toFixed(2)} dBFS`);
  console.log(`  score in mix, ducked           ${db(bedInMix).toFixed(2)} dBFS`);
  console.log(`  voice stem                     ${db(voice).toFixed(2)} dBFS`);
  console.log(`  voice in mix                   ${db(voiceInMix).toFixed(2)} dBFS`);
  console.log(`  voice over bed                 +${lift.toFixed(1)} dB`);
  console.log("");
  checks.push([
    "narration leads the score bed by >= 6 dB",
    lift >= 6,
    `+${lift.toFixed(1)} dB`,
  ]);
}

console.log("checks");
let ok = true;
for (const [name, pass, detail] of checks) {
  if (!pass) ok = false;
  console.log(`  ${pass ? "PASS" : "FAIL"}  ${name}  — ${detail}`);
}

// --- optional: fine profile across the held breath, to show what fills it ------
if (process.argv.includes("--profile")) {
  const step = Math.round(sampleRate * 0.01); // 10 ms
  console.log("");
  console.log("profile 15.40-16.15 s (10 ms RMS)");
  for (let t = 15.4; t < 16.15; t += 0.01) {
    const a = Math.round(t * sampleRate);
    let s = 0;
    let n = 0;
    for (let i = a; i < Math.min(a + step, total); i++) {
      let mono = 0;
      for (let c = 0; c < channels; c++) mono += read(i, c);
      mono /= channels;
      s += mono * mono;
      n++;
    }
    const v = Math.sqrt(s / Math.max(1, n));
    const bar = v <= 1e-6 ? "" : "#".repeat(Math.max(0, Math.min(60, Math.round((db(v) + 90) * 0.9))));
    console.log(`  ${t.toFixed(2)}  ${db(v).toFixed(1).padStart(7)} dBFS  ${bar}`);
  }
}

if (!ok) process.exitCode = 1;
