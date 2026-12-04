import { useEffect, type ReactNode } from "react";

import { clock, MAX_RECORDING_MS } from "../audio";
import type { VoiceClipDto } from "../api/types";
import type { DictationVocabulary } from "../dictation";
import { useDictation, type DictationPhase } from "../state/useDictation";
import { useVoice } from "../state/VoiceProvider";
import { Button } from "./Button";
import styles from "./Dictation.module.css";

/** What a message field needs for dictation (WIT-48). */
export interface VoiceInput {
  /** More agent names to keep as Cortex spells them, besides the ones the field offers on `@`. */
  agents?: string[];
  /** The clip the message will carry: one per message. */
  clip: VoiceClipDto | null;
  onClipChange: (clip: VoiceClipDto | null) => void;
}

/** About what the Whisper component downloads. */
const WHISPER_SIZE = "about 200 MB";

function MicIcon() {
  return (
    <svg width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <rect x="5.5" y="2" width="5" height="8" rx="2.5" />
      <path d="M3.5 7.5a4.5 4.5 0 0 0 9 0M8 12v2" strokeLinecap="round" />
    </svg>
  );
}

/**
 * The dictation of a message field: the microphone button, what it is doing, and the way out when no speech engine
 * works (installing local Whisper). The text it hears goes into the field for review, after what is typed.
 */
export function Dictation({
  voice,
  vocabulary,
  value,
  onChange,
  disabled,
  onPhaseChange,
  hint,
}: {
  voice: VoiceInput;
  /** The names to keep as Cortex spells them. */
  vocabulary: DictationVocabulary;
  value: string;
  onChange: (value: string) => void;
  disabled: boolean;
  onPhaseChange: (phase: DictationPhase) => void;
  /** What the row says while nothing happens. */
  hint: ReactNode;
}) {
  const { status, installWhisper } = useVoice();
  const dictation = useDictation(vocabulary, (text, clip) => {
    const typed = value.replace(/\s+$/u, "");
    onChange(typed === "" ? text : `${typed} ${text}`);
    voice.onClipChange(clip);
  });
  const { phase, cancel } = dictation;
  useEffect(() => onPhaseChange(phase), [phase, onPhaseChange]);
  // Escape drops a recording, wherever the focus is.
  useEffect(() => {
    if (phase !== "recording") return;
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      cancel();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [phase, cancel]);

  const installing = status?.installing ?? false;
  const percent =
    status && status.install_total > 0 ? Math.floor((status.install_done / status.install_total) * 100) : 0;
  const micTitle = disabled
    ? "Dictation needs the field to be open"
    : voice.clip
      ? "Remove the voice clip to record again"
      : installing
        ? "Local Whisper is installing"
        : "Dictate the message";

  return (
    <div className={styles.dictation}>
      {phase === "recording" ? (
        <>
          {/* The microphone again stops it, where it was clicked. */}
          <button
            type="button"
            className={`${styles.mic} ${styles.live}`}
            aria-label="Stop recording"
            title="Stop recording"
            onClick={() => void dictation.stop()}
          >
            <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true">
              <rect x="4" y="4" width="8" height="8" rx="1" fill="currentColor" />
            </svg>
          </button>
          <Button size="sm" aria-label="Cancel recording" title="Escape also cancels" onClick={dictation.cancel}>
            Cancel
          </Button>
          <span className={styles.status} role="status">
            <span className={styles.recording} aria-hidden="true" />
            Recording {clock(dictation.elapsedMs)} / {clock(MAX_RECORDING_MS)}
          </span>
        </>
      ) : (
        <>
          <button
            type="button"
            className={styles.mic}
            aria-label="Dictate"
            title={micTitle}
            disabled={disabled || voice.clip !== null || installing || phase !== "idle"}
            onClick={() => void dictation.start()}
          >
            <MicIcon />
          </button>
          {phase === "starting" ? (
            <span className={styles.status} role="status">
              Opening the microphone…
            </span>
          ) : phase === "transcribing" ? (
            <span className={styles.status} role="status">
              Transcribing…
            </span>
          ) : installing ? (
            <span className={styles.status} role="status">
              Installing local Whisper… {percent}%
            </span>
          ) : dictation.error ? (
            <span className={styles.problem} role="alert">
              <span title={dictation.error.remediation ?? undefined}>{dictation.error.message}.</span>
              {dictation.offerInstall ? (
                <Button
                  size="sm"
                  title={`Downloads local Whisper (${WHISPER_SIZE}); speech then stays on this computer`}
                  onClick={() => {
                    dictation.dismissError();
                    void installWhisper();
                  }}
                >
                  Install local Whisper
                </Button>
              ) : (
                <span className={styles.remedy}>{dictation.error.remediation}</span>
              )}
              <button type="button" className={styles.dismiss} aria-label="Dismiss" onClick={dictation.dismissError}>
                ×
              </button>
            </span>
          ) : status?.install_error ? (
            <span className={styles.problem} role="alert">
              {status.install_error.message}
            </span>
          ) : (
            hint
          )}
        </>
      )}
    </div>
  );
}
