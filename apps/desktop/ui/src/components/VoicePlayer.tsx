import { useEffect, useRef, useState } from "react";

import { clock } from "../audio";
import { toErrorDto } from "../api/errors";
import type { VoiceClipDto } from "../api/types";
import { useVoice } from "../state/VoiceProvider";
import styles from "./VoicePlayer.module.css";

/** The player that plays now: starting another pauses it. */
let playingNow: HTMLAudioElement | null = null;

/**
 * A voice message's player (WIT-48): play and pause, how much has played and the clip's length. The clip is read
 * from the Core on the first play only. Its length comes from the message, since a recorded WebM states none.
 */
export function VoicePlayer({ clip }: { clip: VoiceClipDto }) {
  const { clipUrl } = useVoice();
  const audio = useRef<HTMLAudioElement>(null);
  const [loaded, setLoaded] = useState(false);
  const [playing, setPlaying] = useState(false);
  const [position, setPosition] = useState(0);
  const [failure, setFailure] = useState<string | null>(null);

  useEffect(
    () => () => {
      if (playingNow === audio.current) playingNow = null;
    },
    [],
  );

  const toggle = async () => {
    const element = audio.current;
    if (!element) return;
    if (playing) {
      element.pause();
      return;
    }
    try {
      if (!loaded) {
        element.src = await clipUrl(clip.id);
        setLoaded(true);
      }
      if (playingNow && playingNow !== element) playingNow.pause();
      playingNow = element;
      await element.play();
    } catch (reason) {
      setFailure(toErrorDto(reason).message);
    }
  };

  const played = Math.min(position, clip.duration_ms);
  const percent = clip.duration_ms > 0 ? (played / clip.duration_ms) * 100 : 0;
  return (
    <div className={styles.player} role="group" aria-label={`Voice message, ${clock(clip.duration_ms)}`}>
      <button
        type="button"
        className={styles.toggle}
        aria-label={playing ? "Pause voice message" : "Play voice message"}
        title={failure ?? undefined}
        disabled={failure !== null}
        onClick={() => void toggle()}
      >
        <svg width="12" height="12" viewBox="0 0 16 16" aria-hidden="true" focusable="false">
          {playing ? (
            <path d="M4.5 3h2.5v10H4.5zM9 3h2.5v10H9z" fill="currentColor" />
          ) : (
            <path d="M4.5 2.8v10.4L13 8z" fill="currentColor" />
          )}
        </svg>
      </button>
      <div
        className={styles.track}
        role="progressbar"
        aria-label="Played"
        aria-valuemin={0}
        aria-valuemax={clip.duration_ms}
        aria-valuenow={played}
        aria-valuetext={`${clock(played)} of ${clock(clip.duration_ms)}`}
      >
        <div className={styles.fill} style={{ width: `${percent}%` }} />
      </div>
      <span className={styles.time}>
        {playing || played > 0 ? `${clock(played)} / ` : ""}
        {clock(clip.duration_ms)}
      </span>
      {failure ? <span className={styles.failure}>{failure}</span> : null}
      <audio
        ref={audio}
        preload="none"
        onPlay={() => setPlaying(true)}
        onPause={() => setPlaying(false)}
        onEnded={() => {
          setPlaying(false);
          setPosition(0);
        }}
        onTimeUpdate={(event) => setPosition(event.currentTarget.currentTime * 1000)}
      />
    </div>
  );
}
