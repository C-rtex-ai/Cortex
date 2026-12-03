import { useCallback, useEffect, useRef, useState } from "react";

import { MAX_RECORDING_MS, startRecording, toDictationWav, type Recording } from "../audio";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, VoiceClipDto } from "../api/types";
import { cleanDictation, type DictationVocabulary } from "../dictation";
import { useVoice } from "./VoiceProvider";

export type DictationPhase = "idle" | "starting" | "recording" | "transcribing";

function localError(code: string, message: string, remediation: string): ErrorDto {
  return { code, category: "user", message, remediation, causes: [], correlation_id: "" };
}

const MICROPHONE_DENIED = localError(
  "voice.microphone_denied",
  "Cortex may not use the microphone",
  "Allow desktop apps to use the microphone in Windows Settings > Privacy & security > Microphone, then try again.",
);
const NO_MICROPHONE = localError("voice.no_microphone", "No microphone was found", "Connect a microphone and try again.");
const NOTHING_HEARD = localError(
  "voice.nothing_heard",
  "Nothing was heard in the recording",
  "Speak closer to the microphone, or type the message.",
);

/** Whether an error means no engine works, so installing Whisper is the way out. */
function needsEngine(error: ErrorDto): boolean {
  return error.code === "speech.unavailable";
}

/**
 * Dictation into a message field (WIT-48): records the microphone, has local Whisper (or, without it, Windows speech
 * recognition) turn it into text, cleans the text, and keeps the clip. `onResult` gets the text to review and the
 * clip to send with it.
 */
export function useDictation(vocabulary: DictationVocabulary, onResult: (text: string, clip: VoiceClipDto) => void) {
  const { client, refreshStatus } = useVoice();
  const [phase, setPhase] = useState<DictationPhase>("idle");
  const [elapsedMs, setElapsedMs] = useState(0);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [offerInstall, setOfferInstall] = useState(false);
  const live = useRef<{ recording: Recording; engine: "whisper" | "windows"; started: number } | null>(null);
  const latest = useRef({ vocabulary, onResult });
  latest.current = { vocabulary, onResult };

  const fail = useCallback((reason: unknown) => {
    const failure = toErrorDto(reason);
    setError(failure);
    setOfferInstall(needsEngine(failure));
    setPhase("idle");
  }, []);

  const start = useCallback(async () => {
    if (live.current || phase !== "idle") return;
    setError(null);
    setOfferInstall(false);
    setPhase("starting");
    const status = await refreshStatus();
    const engine = status?.engine ?? "none";
    if (engine === "none") {
      fail(
        localError(
          "speech.unavailable",
          "No speech recognition is available",
          "Install local Whisper to dictate messages.",
        ),
      );
      return;
    }
    let recording: Recording;
    try {
      recording = await startRecording();
    } catch (reason) {
      const name = reason instanceof DOMException ? reason.name : "";
      fail(name === "NotFoundError" ? NO_MICROPHONE : name === "NotAllowedError" ? MICROPHONE_DENIED : reason);
      return;
    }
    if (engine === "windows") {
      try {
        await client.startDictation();
      } catch (reason) {
        recording.cancel();
        fail(reason);
        return;
      }
    }
    live.current = { recording, engine, started: Date.now() };
    setElapsedMs(0);
    setPhase("recording");
  }, [client, fail, phase, refreshStatus]);

  const stop = useCallback(async () => {
    const current = live.current;
    if (!current) return;
    live.current = null;
    setPhase("transcribing");
    try {
      const { clip, durationMs } = await current.recording.stop();
      const { vocabulary: names } = latest.current;
      const words = [...names.agents, ...names.terms];
      const [id, heard] = await Promise.all([
        clip.arrayBuffer().then((bytes) => client.saveVoiceClip(new Uint8Array(bytes))),
        current.engine === "whisper"
          ? toDictationWav(clip).then((wav) => client.transcribeVoice(wav, words))
          : client.stopDictation(),
      ]);
      const text = cleanDictation(heard, names);
      if (text === "") {
        fail(NOTHING_HEARD);
        return;
      }
      setPhase("idle");
      latest.current.onResult(text, { id, duration_ms: Math.min(durationMs, MAX_RECORDING_MS) });
    } catch (reason) {
      if (current.engine === "windows") void client.cancelDictation().catch(() => undefined);
      fail(reason);
    }
  }, [client, fail]);

  const cancel = useCallback(() => {
    const current = live.current;
    live.current = null;
    if (current) {
      current.recording.cancel();
      if (current.engine === "windows") void client.cancelDictation().catch(() => undefined);
    }
    setPhase("idle");
  }, [client]);

  // The elapsed time, and the stop at the longest recording.
  useEffect(() => {
    if (phase !== "recording") return;
    const timer = setInterval(() => {
      const current = live.current;
      if (!current) return;
      const elapsed = Date.now() - current.started;
      setElapsedMs(elapsed);
      if (elapsed >= MAX_RECORDING_MS) void stop();
    }, 250);
    return () => clearInterval(timer);
  }, [phase, stop]);

  // A field that goes away drops its recording.
  useEffect(
    () => () => {
      const current = live.current;
      live.current = null;
      if (current) {
        current.recording.cancel();
        if (current.engine === "windows") void client.cancelDictation().catch(() => undefined);
      }
    },
    [client],
  );

  const dismissError = useCallback(() => {
    setError(null);
    setOfferInstall(false);
  }, []);

  return { phase, elapsedMs, error, offerInstall, start, stop, cancel, dismissError };
}
