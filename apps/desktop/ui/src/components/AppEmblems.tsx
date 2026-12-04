import type { CSSProperties } from "react";

import mycortexImage from "../assets/apps/mycortex.png";
import styles from "./AppEmblems.module.css";

/*
 * The cover art of each app. An emblem draws only with tokens. It idles slowly, and reacts to `--live` (0 at rest, 1
 * while the card is hovered or opening): the card sets it, the emblem decides what moves.
 */

/** MyCortex, a voice assistant: the cover is a voice level meter, bell-shaped, with the mascot standing in front. */
const LEVELS = Array.from({ length: 33 }, (_, index) => {
  const envelope = Math.cos(((index - 16) / 16) * (Math.PI / 2)) ** 1.6;
  const ripple = 0.65 + 0.35 * Math.abs(Math.sin(index * 1.9 + 0.6));
  return Math.round(10 + 82 * envelope * ripple);
});

export function MyCortexEmblem() {
  return (
    <div className={styles.voice} aria-hidden="true">
      <div className={styles.levels}>
        {LEVELS.map((height, index) => (
          <span key={index} className={styles.level} style={{ "--h": height, "--i": index } as CSSProperties} />
        ))}
      </div>
      <span className={styles.disc} />
      <img className={styles.mascot} src={mycortexImage} alt="" />
    </div>
  );
}

/** Cortex-Edit, an editor: the cover is a timeline, with a timecode ruler, four tracks, a selected clip and a playhead. */
const TRACK_Y = [52, 84, 116, 148];
const TRACK_HEIGHT = 24;
/** [track, x, width, selected] */
const CLIPS: [number, number, number, boolean?][] = [
  [0, 20, 96], [0, 124, 58], [0, 190, 110],
  [1, 52, 80], [1, 140, 118, true], [1, 266, 34],
  [2, 20, 54], [2, 82, 104], [2, 194, 72],
  [3, 20, 150], [3, 178, 122],
];
const AUDIO_TRACK = 3;
const TIMECODES = ["0:00", "0:05", "0:10", "0:15", "0:20", "0:25", "0:30"];
const RULER = (() => {
  let path = "M20 34H300";
  for (let x = 20, n = 0; x <= 300; x += 8, n += 1) path += `M${x} 34v${n % 5 === 0 ? 8 : 4}`;
  return path;
})();
/** The waveform of an audio clip: one stroke per 3 units, deterministic. */
function waveform(track: number, x: number, width: number): string {
  const middle = TRACK_Y[track] + TRACK_HEIGHT / 2;
  let path = "";
  for (let at = x + 4; at <= x + width - 4; at += 3) {
    const half = 2 + 7 * Math.abs(Math.sin(at * 0.37) * Math.cos(at * 0.11));
    path += `M${at} ${(middle - half).toFixed(1)}V${(middle + half).toFixed(1)}`;
  }
  return path;
}

export function EditEmblem() {
  return (
    <svg className={styles.timeline} viewBox="0 0 320 200" aria-hidden="true">
      <path className={styles.ruler} d={RULER} />
      {TIMECODES.map((code, index) => (
        <text key={code} className={styles.timecode} x={20 + index * 40 + 3} y={29}>
          {code}
        </text>
      ))}
      {CLIPS.map(([track, x, width, selected]) => (
        <g key={`${track}-${x}`}>
          <rect
            className={selected ? `${styles.clip} ${styles.selected}` : styles.clip}
            x={x}
            y={TRACK_Y[track]}
            width={width}
            height={TRACK_HEIGHT}
          />
          {track === AUDIO_TRACK ? <path className={styles.wave} d={waveform(track, x, width)} /> : null}
          {selected ? (
            <>
              <rect className={styles.handle} x={x} y={TRACK_Y[track]} width={3} height={TRACK_HEIGHT} />
              <rect className={styles.handle} x={x + width - 3} y={TRACK_Y[track]} width={3} height={TRACK_HEIGHT} />
            </>
          ) : null}
        </g>
      ))}
      <g className={styles.playhead}>
        <path d="M100 38V180" />
        <path className={styles.head} d="M95 32h10v7l-5 4-5-4z" />
      </g>
    </svg>
  );
}
