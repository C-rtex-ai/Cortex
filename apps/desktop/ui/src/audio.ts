/**
 * The window's side of voice messages (WIT-48): the microphone, the recorded clip, and the 16 kHz WAV local Whisper
 * reads. The browser APIs are reached only from here, so the tests replace this module.
 */

/** The longest recording: three minutes, then it stops by itself. */
export const MAX_RECORDING_MS = 3 * 60 * 1000;
/** The sample rate Whisper reads. */
const DICTATION_RATE = 16_000;
/** Opus at a voice bitrate: three minutes stay under 1 MB. */
const CLIP_BITRATE = 32_000;
const CLIP_TYPES = ["audio/webm;codecs=opus", "audio/ogg;codecs=opus", "audio/webm"];

/** A recording in progress. */
export interface Recording {
  /** Ends the recording; resolves to the clip and its length. */
  stop(): Promise<{ clip: Blob; durationMs: number }>;
  /** Ends it and drops what was recorded. */
  cancel(): void;
}

/**
 * Starts recording the default microphone. Rejects when the window may not use it, with the browser's
 * `NotAllowedError` / `NotFoundError`.
 */
export async function startRecording(): Promise<Recording> {
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true },
  });
  const mimeType = CLIP_TYPES.find((type) => MediaRecorder.isTypeSupported(type));
  const recorder = new MediaRecorder(stream, { mimeType, audioBitsPerSecond: CLIP_BITRATE });
  const chunks: Blob[] = [];
  recorder.addEventListener("dataavailable", (event) => {
    if (event.data.size > 0) chunks.push(event.data);
  });
  const started = performance.now();
  recorder.start(250);
  const release = () => stream.getTracks().forEach((track) => track.stop());
  return {
    stop: () =>
      new Promise((resolve, reject) => {
        recorder.addEventListener(
          "stop",
          () => {
            release();
            resolve({
              clip: new Blob(chunks, { type: recorder.mimeType || "audio/webm" }),
              durationMs: Math.max(1, Math.round(performance.now() - started)),
            });
          },
          { once: true },
        );
        recorder.addEventListener("error", () => {
          release();
          reject(new Error("The recording failed"));
        });
        recorder.stop();
      }),
    cancel: () => {
      if (recorder.state !== "inactive") recorder.stop();
      release();
    },
  };
}

/** The clip as a 16 kHz mono 16-bit WAV, for local Whisper. */
export async function toDictationWav(clip: Blob): Promise<Uint8Array> {
  // Decoding in a 16 kHz context resamples to it.
  const decoded = await new OfflineAudioContext(1, 1, DICTATION_RATE).decodeAudioData(await clip.arrayBuffer());
  const mono = new Float32Array(decoded.length);
  for (let channel = 0; channel < decoded.numberOfChannels; channel += 1) {
    const samples = decoded.getChannelData(channel);
    for (let index = 0; index < samples.length; index += 1) mono[index] += samples[index] / decoded.numberOfChannels;
  }
  return encodeWav(mono, decoded.sampleRate);
}

/** `samples` (−1…1) as a mono 16-bit PCM WAV file. */
export function encodeWav(samples: Float32Array, rate: number): Uint8Array {
  const bytes = new Uint8Array(44 + samples.length * 2);
  const view = new DataView(bytes.buffer);
  const text = (at: number, value: string) => [...value].forEach((char, index) => view.setUint8(at + index, char.charCodeAt(0)));
  text(0, "RIFF");
  view.setUint32(4, 36 + samples.length * 2, true);
  text(8, "WAVE");
  text(12, "fmt ");
  view.setUint32(16, 16, true);
  view.setUint16(20, 1, true); // PCM
  view.setUint16(22, 1, true); // mono
  view.setUint32(24, rate, true);
  view.setUint32(28, rate * 2, true);
  view.setUint16(32, 2, true);
  view.setUint16(34, 16, true);
  text(36, "data");
  view.setUint32(40, samples.length * 2, true);
  samples.forEach((sample, index) => {
    const clamped = Math.max(-1, Math.min(1, sample));
    view.setInt16(44 + index * 2, clamped < 0 ? clamped * 0x8000 : clamped * 0x7fff, true);
  });
  return bytes;
}

/** "1:05" for 65 000 ms. */
export function clock(ms: number): string {
  const seconds = Math.max(0, Math.floor(ms / 1000));
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}
