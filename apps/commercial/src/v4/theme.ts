import { Easing, interpolate } from "remotion";
import { palette } from "../theme";

export { palette };

// CORTEX — "MORE AI. MORE WORK?" (V4) type system.
// Display: Space Grotesk 700 · Mono: JetBrains Mono. Both OFL, self-hosted.
export const v4fonts = {
  display: "'Space Grotesk', sans-serif",
  mono: "'JetBrains Mono', monospace",
} as const;

export const MARGIN = 72;
export const CONTENT_W = 936;

// Reorganised window size (3 cols x 2 rows on the coordination graph).
export const GRID_W = 280;
export const GRID_H = 170;

/**
 * Master timeline — 30 fps, 990 frames (33.0 s).
 * Voiceover starts: measured durations 3.864 / 5.736 / 4.128 / 5.712 s.
 */
export const T = {
  duration: 990,

  // scenes (nominal): hook 0-4 s · build 4-10 s · cost 10-17 s · turn 17-23 s
  // insight 23-29 s · endcard 29-33 s
  s1: 0,
  s2: 126,
  s3: 300,
  s4: 510,
  s5: 690,
  s6: 872,

  vo1: 126,
  vo2: 306,
  vo3: 520,
  vo4: 700,

  // scene 1
  hookLead: 22,
  hookPunct: 66,
  jolt: 62,
  hookOut: [126, 142] as const,

  // scene 4 freeze + reorganisation
  freeze: 530,
  holdEnd: 548,
  reorgStart: 548,
  reorgDur: 56,

  // insight copy beats
  insightAIn: [706, 722] as const,
  insightAOut: [794, 810] as const,
  insightBIn: [800, 818] as const,
  ruleIn: [826, 852] as const,

  // endcard
  endcardAt: 872,
  sceneOut: [872, 890] as const,
} as const;

/** Music duck windows while the voiceover speaks (frames). */
export const DUCKS: ReadonlyArray<readonly [number, number]> = [
  [116, 252],
  [296, 488],
  [510, 656],
  [690, 880],
];

export const easeOut = Easing.bezier(0.16, 1, 0.3, 1);
export const easeInOut = Easing.bezier(0.65, 0, 0.35, 1);

export const ramp = (
  frame: number,
  from: number,
  to: number,
  easing: (t: number) => number = easeOut,
): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing,
  });

export const mix = (a: number, b: number, t: number): number => a + (b - a) * t;

export const clamp01 = (v: number): number => Math.max(0, Math.min(1, v));

/** Triangular pulse: rises over `up` frames, falls over `down`, returns 1 at peak. */
export const pulse = (frame: number, at: number, up = 3, down = 5): number => {
  const t = interpolate(frame, [at, at + up, at + up + down], [0, 1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  return t;
};
