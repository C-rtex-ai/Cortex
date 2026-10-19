/**
 * Container verification for the V6 render.
 *
 *   node scripts/qa-v6-probe.mjs out/cortex-more-agents-one-direction.mp4
 *
 * Uses Remotion's bundled ffprobe (this machine has no ffprobe on PATH) and
 * asserts the two things the brief makes non-negotiable: exactly 900 frames at
 * 1080x1920 / 30 fps, and an audio track present for the whole programme.
 */
import { execFileSync } from "node:child_process";
import path from "node:path";

const ffprobe = path.join(
  process.cwd(),
  "node_modules",
  "@remotion",
  "compositor-win32-x64-msvc",
  "ffprobe.exe",
);

const file = process.argv[2];
if (!file) {
  console.error("usage: node scripts/qa-v6-probe.mjs <file.mp4>");
  process.exit(1);
}

const run = (args) => JSON.parse(execFileSync(ffprobe, args, { encoding: "utf8" }));

const json = run([
  "-v", "error",
  "-print_format", "json",
  "-show_format",
  "-show_streams",
  file,
]);

const video = json.streams.find((s) => s.codec_type === "video");
const audio = json.streams.find((s) => s.codec_type === "audio");
const frames = run([
  "-v", "error",
  "-select_streams", "v:0",
  "-count_frames",
  "-print_format", "json",
  "-show_entries", "stream=nb_read_frames",
  file,
]).streams[0]?.nb_read_frames;

const n = Number(frames);
const dur = Number(json.format?.duration ?? 0);

const checks = [
  ["resolution is 1080x1920", video?.width === 1080 && video?.height === 1920,
    `${video?.width}x${video?.height}`],
  ["frame rate is 30 fps", String(video?.r_frame_rate) === "30/1", video?.r_frame_rate],
  ["exactly 900 frames", n === 900, `${frames}`],
  ["picture runs 30.000 s", Math.abs(n / 30 - 30) < 0.001, `${(n / 30).toFixed(3)} s`],
  ["no stray black frames past 900", n <= 900, `${n}`],
  ["audio track present", Boolean(audio), audio ? `${audio.codec_name} ${audio.sample_rate} Hz` : "missing"],
  ["audio covers the programme", Number(audio?.duration ?? 0) >= 29.99,
    `${Number(audio?.duration ?? 0).toFixed(3)} s`],
  ["container is 30 s", dur >= 29.99 && dur <= 30.05, `${dur.toFixed(3)} s`],
];

console.log(`file     ${file}`);
console.log(`video    ${video?.codec_name}  ${video?.width}x${video?.height}  ${video?.r_frame_rate} fps`);
console.log(`frames   ${frames}`);
console.log(`audio    ${audio?.codec_name}  ${audio?.channels} ch  ${audio?.sample_rate} Hz  ${Number(audio?.duration ?? 0).toFixed(3)} s`);
console.log(`format   ${json.format?.format_name}  ${dur.toFixed(3)} s  ${json.format?.size} bytes`);
console.log("");
console.log("checks");
let ok = true;
for (const [name, pass, detail] of checks) {
  if (!pass) ok = false;
  console.log(`  ${pass ? "PASS" : "FAIL"}  ${name}  — ${detail}`);
}
if (!ok) process.exitCode = 1;
