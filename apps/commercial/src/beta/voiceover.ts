// VOICEOVER INTEGRATION POINT — the single place that defines every narration
// beat of the beta cut. Timing is locked to the 30s timeline:
//
//   0-2    hook        "You're still using one agent?"
//   2-7    possibility "What if your agents worked together?"
//   7-12   thesis      "More agents. One direction."
//   12-23  demo        near-silence by design; one short anchor line
//   23-27  release     "The beta is open."
//   27-30  cta         "Join the beta. Cortex AI."
//
// CURRENT FILES are the interim edge-tts reads (scripts/generate-voiceover-beta.py),
// preprocessed by scripts/prepare-voiceover-beta.mjs (trim + loudnorm + 48kHz).
//
// ELEVENLABS SWAP (no timeline changes needed): the ElevenLabs MCP run for the
// final VO (voice "Eric - Smooth, Trustworthy", cjVigY5qzO86Huf0OWal, eleven_v4)
// was blocked by the workspace account (Free Tier disabled: "unusual activity").
// Once unblocked, generate the six beats with the same delivery directions, save
// the takes over public/audio/voiceover/beta/beta-0*.mp3 (or .wav — update the
// paths below), re-run scripts/prepare-voiceover-beta.mjs, and adjust only the
// `from` offsets if the new reads have different speech onsets. Everything else
// in the composition stays untouched.
//
// A reference ElevenLabs take of the hook is preserved at
// public/audio/voiceover/beta/elevenlabs-eric-hook-take1.mp3.
//
// `from` values are absolute frames (30 fps). `startFrom`/`endAt` trim the
// source in seconds; offsets were derived from silencedetect measurements of
// the prepped files (speech onsets/phrase boundaries).

export type VoiceoverTrack = {
  /** Path under public/, passed to staticFile(). */
  file: string;
  /** Absolute frame at which the (trimmed) audio starts playing. */
  from: number;
  /** Seconds into the source file to begin (skips head silence). */
  startFrom?: number;
  /** Seconds into the source file to stop. */
  endAt?: number;
  /** Track gain, 1 = as-mastered. */
  volume?: number;
};

export const VOICEOVER_TRACKS: VoiceoverTrack[] = [
  {
    file: "audio/voiceover/beta/prep/beta-01-hook.wav",
    from: 4, // 0.133s — speech 0.13-1.63s, inside the 0-2s window
    volume: 1,
  },
  {
    file: "audio/voiceover/beta/prep/beta-02-possibility.wav",
    from: 70, // 2.333s — speech 2.33-3.83s, inside the 2-7s window
    volume: 1,
  },
  {
    file: "audio/voiceover/beta/prep/beta-03-thesis.wav",
    from: 219, // 7.30s — "More agents." 7.30-8.22s; "One direction." 9.20-10.01s
    volume: 1,
  },
  {
    file: "audio/voiceover/beta/prep/beta-04-demo.wav",
    from: 528, // 17.60s — "Every agent." 17.60-18.47s; "One screen." 19.43-20.28s
    volume: 1,
  },
  {
    file: "audio/voiceover/beta/prep/beta-05-release.wav",
    from: 706, // 23.533s — speech 23.53-24.63s, after the score hush (22.5-23.4s)
    volume: 1,
  },
  {
    file: "audio/voiceover/beta/prep/beta-06-cta.wav",
    from: 814, // 27.133s — "Join the beta." 27.13-27.93s; "Cortex AI." 28.89-29.81s
    volume: 1,
  },
];
