// QA audio: reads a 16-bit PCM WAV and reports the level envelope.
// Usage: node scripts/qa-audio.mjs public/audio/architecture-score.wav
import fs from "node:fs";

const file = process.argv[2];
const buf = fs.readFileSync(file);

const readStr = (offset, length) =>
  buf.toString("ascii", offset, offset + length);
if (readStr(0, 4) !== "RIFF" || readStr(8, 4) !== "WAVE") {
  throw new Error("not a RIFF/WAVE file");
}
const channels = buf.readUInt16LE(22);
const sampleRate = buf.readUInt32LE(24);
const bits = buf.readUInt16LE(34);

let offset = 12;
let dataOffset = -1;
let dataLength = 0;
while (offset + 8 <= buf.length) {
  const id = readStr(offset, 4);
  const size = buf.readUInt32LE(offset + 4);
  if (id === "data") {
    dataOffset = offset + 8;
    dataLength = size;
    break;
  }
  offset += 8 + size;
}
if (dataOffset < 0) {
  throw new Error("no data chunk");
}

const frames = dataLength / (channels * (bits / 8));
const seconds = frames / sampleRate;
const bucket = 0.5;
const bucketCount = Math.ceil(seconds / bucket);
const sums = new Array(bucketCount).fill(0);
const peaks = new Array(bucketCount).fill(0);
const counts = new Array(bucketCount).fill(0);
let lastAudible = 0;

for (let i = 0; i < frames; i++) {
  let sum = 0;
  for (let c = 0; c < channels; c++) {
    const p = dataOffset + (i * channels + c) * 2;
    sum += buf.readInt16LE(p);
  }
  const value = sum / channels;
  const index = Math.min(
    bucketCount - 1,
    Math.floor(i / (bucket * sampleRate)),
  );
  sums[index] += value * value;
  const abs = Math.abs(value);
  peaks[index] = Math.max(peaks[index], abs);
  counts[index] += 1;
  if (abs > 40) {
    lastAudible = i / sampleRate;
  }
}

console.log(`file          ${file}`);
console.log(`format        ${channels} ch · ${sampleRate} Hz · ${bits} bit`);
console.log(`duration      ${seconds.toFixed(3)} s`);
console.log(`last >-40     ${lastAudible.toFixed(3)} s`);
console.log("envelope (0.5 s buckets: rms · peak · dBFS rms)");
for (let i = 0; i < bucketCount; i++) {
  const rms = Math.sqrt(sums[i] / Math.max(1, counts[i]));
  const peak = peaks[i];
  const db = rms > 0 ? (20 * Math.log10(rms / 32768)).toFixed(1) : "-inf";
  const bar = "#".repeat(Math.round((rms / 32768) * 80));
  console.log(
    `${(i * bucket).toFixed(1).padStart(5)}s  ${rms.toFixed(0).padStart(6)} ${peak
      .toFixed(0)
      .padStart(6)} ${db.padStart(6)}  ${bar}`,
  );
}
