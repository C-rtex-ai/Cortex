// V6 audio preparation.
//
// 1. Trims the raw edge-tts takes down to their spoken content (sample-exact,
//    WAV) so every line can be dropped on an exact frame in src/v6/timeline.ts
//    without compensating for the ~180 ms of head silence TTS engines add.
// 2. Converts the generated score to 48 kHz stereo WAV for the mix.
//
// Uses the FFmpeg binary that ships inside Remotion, so nothing has to be
// installed separately:
//   node_modules/@remotion/compositor-<platform>/ffmpeg(.exe)
//
// Usage: node scripts/prepare-v6-audio.mjs
import { spawnSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, "..");

const findBinary = (name) => {
  const exe = process.platform === "win32" ? `${name}.exe` : name;
  const candidates = [
    `compositor-${process.platform === "win32" ? "win32-x64-msvc" : process.platform === "darwin" ? "darwin-arm64" : "linux-x64-gnu"}`,
  ];
  for (const dir of candidates) {
    const p = path.join(root, "node_modules", "@remotion", dir, exe);
    if (fs.existsSync(p)) return p;
  }
  throw new Error(`ffmpeg binary not found (looked in ${candidates.join(", ")})`);
};

const run = (bin, args) => {
  const res = spawnSync(bin, args, { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  if (res.status !== 0) {
    throw new Error(`${path.basename(bin)} failed (${res.status}):\n${res.stderr || res.stdout}`);
  }
  return res.stdout;
};

const ffmpeg = findBinary("ffmpeg");
const ffprobe = findBinary("ffprobe");

const durationOf = (file) =>
  Number(
    run(ffprobe, [
      "-v", "error",
      "-show_entries", "format=duration",
      "-of", "csv=p=0",
      file,
    ]).trim(),
  );

// --- 1. trim the narration ---------------------------------------------------
const SRC = path.join(root, "public", "audio", "voiceover_v6");
const OUT = path.join(SRC, "trim");
fs.mkdirSync(OUT, { recursive: true });

// Remotion's bundled FFmpeg ships a reduced filter set (no silenceremove), so
// the boundaries come from silencedetect and are cut with an accurate seek.
// Keep 30 ms of head and 60 ms of tail so consonants are never clipped.
const HEAD_KEEP = 0.03;
const TAIL_KEEP = 0.06;

const silenceSpans = (file) => {
  const res = spawnSync(ffmpeg, [
    "-v", "info",
    "-i", file,
    "-af", "silencedetect=noise=-45dB:d=0.005",
    "-f", "null",
    process.platform === "win32" ? "NUL" : "/dev/null",
  ], { encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
  const lines = `${res.stderr || ""}`.split(/\r?\n/);
  const spans = [];
  let open = null;
  for (const line of lines) {
    const s = line.match(/silence_start:\s*([\d.]+)/);
    const e = line.match(/silence_end:\s*([\d.]+)/);
    if (s) open = Number(s[1]);
    if (e && open !== null) {
      spans.push([open, Number(e[1])]);
      open = null;
    }
  }
  if (open !== null) spans.push([open, durationOf(file)]);
  return spans;
};

const takes = fs.readdirSync(SRC).filter((f) => /^v6_.*\.mp3$/.test(f)).sort();
const table = [];
for (const file of takes) {
  const src = path.join(SRC, file);
  const dest = path.join(OUT, file.replace(/\.mp3$/, ".wav"));
  const total = durationOf(src);
  const spans = silenceSpans(src);
  const headEnd = spans.length > 0 && spans[0][0] < 0.02 ? spans[0][1] : 0;
  const tailStart =
    spans.length > 0 && total - spans[spans.length - 1][1] < 0.02
      ? spans[spans.length - 1][0]
      : total;
  const start = Math.max(0, headEnd - HEAD_KEEP);
  const len = Math.min(total - start, tailStart - start + TAIL_KEEP);
  run(ffmpeg, [
    "-y", "-v", "error",
    "-i", src,
    "-ss", start.toFixed(4),
    "-t", len.toFixed(4),
    "-c:a", "pcm_s16le",
    dest,
  ]);
  const secs = durationOf(dest);
  table.push({ file: file.replace(/\.mp3$/, ".wav"), secs, frames: Math.round(secs * 30) });
}

console.log("trimmed narration (public/audio/voiceover_v6/trim)");
for (const t of table) {
  console.log(`  ${t.file.padEnd(26)} ${t.secs.toFixed(3)} s  ${String(t.frames).padStart(3)} frames`);
}

// --- 2. score ----------------------------------------------------------------
const scoreSrc = path.join(SRC, "..", "score-v6-source.mp3");
const scoreWav = path.join(SRC, "..", "score-v6.wav");
run(ffmpeg, [
  "-y", "-v", "error",
  "-i", scoreSrc,
  "-t", "30",
  "-ar", "48000",
  "-ac", "2",
  "-c:a", "pcm_s16le",
  scoreWav,
]);
console.log(`score  public/audio/score-v6.wav  ${durationOf(scoreWav).toFixed(3)} s`);
