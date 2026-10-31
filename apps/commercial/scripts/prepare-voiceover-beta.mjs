// Beta voiceover prep — trims head silence, loudness-normalizes, upsamples.
//
// Input : public/audio/voiceover/beta/beta-0*.mp3  (edge-tts interim VO, 24 kHz mono)
// Output: public/audio/voiceover/beta/prep/beta-0*.wav (48 kHz stereo, -16 LUFS, -1.5 dBTP)
//
// The head-silence offsets match the generation in generate-voiceover-beta.py;
// re-measure with silencedetect if the lines are regenerated (npx remotion ffmpeg
// -i <file> -af silencedetect=noise=-38dB:d=0.12 -f null -).
//
// Final VO is ElevenLabs ("Eric", cjVigY5qzO86Huf0OWal) — blocked at the account
// level when this cut was produced. To swap in ElevenLabs takes: save them as
// beta-0*.mp3 (or .wav) under public/audio/voiceover/beta/ and re-run this script;
// src/beta/voiceover.ts picks the files up unchanged.
import { execSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const CLIPS = [
  { id: "beta-01-hook", trim: 0.19 },
  { id: "beta-02-possibility", trim: 0.18 },
  { id: "beta-03-thesis", trim: 0.18 },
  { id: "beta-04-demo", trim: 0.17 },
  { id: "beta-05-release", trim: 0.21 },
  { id: "beta-06-cta", trim: 0.17 },
];

const here = path.dirname(fileURLToPath(import.meta.url));
const dir = path.join(here, "..", "public", "audio", "voiceover", "beta");
const outDir = path.join(dir, "prep");
fs.mkdirSync(outDir, { recursive: true });

for (const clip of CLIPS) {
  const src = path.join(dir, `${clip.id}.mp3`);
  const dst = path.join(outDir, `${clip.id}.wav`);
  if (!fs.existsSync(src)) {
    console.error(`missing ${src}`);
    process.exitCode = 1;
    continue;
  }
  const filter = `atrim=start=${clip.trim},asetpts=PTS-STARTPTS,loudnorm=I=-16:TP=-1.5:LRA=11`;
  execSync(
    `npx remotion ffmpeg -y -hide_banner -loglevel error -i "${src}" -af "${filter}" -ar 48000 -ac 2 -c:a pcm_s16le "${dst}"`,
    { stdio: "inherit" },
  );
  console.log(`wrote ${dst}`);
}
