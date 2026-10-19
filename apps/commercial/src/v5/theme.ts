import { Easing, interpolate } from "remotion";
import { palette } from "../theme";

export { palette };

// CORTEX — "ONE DEVELOPER. A WHOLE TEAM." (V5) type system.
// Display: Space Grotesk 700 · Mono: JetBrains Mono. Both OFL, self-hosted.
export const v5fonts = {
  display: "'Space Grotesk', sans-serif",
  mono: "'JetBrains Mono', monospace",
} as const;

export const MARGIN = 72;
export const CONTENT_W = 936;

/**
 * Master timeline — 30 fps, 990 frames (33.0 s).
 * Voiceover starts: measured durations 2.352 / 2.112 / 3.720 / 4.368 / 3.744 s.
 * Scene map: hook 0-5 s · team 5-12 s · cost 12-21 s · structure 21-29 s · brand 29-33 s
 */
export const T = {
  duration: 990,

  // scene boundaries
  s2: 150,
  s3: 360,
  s4: 648,
  s5: 872,

  // voiceover starts
  vo1: 16,
  vo2: 160,
  vo3: 372,
  vo4: 668,
  vo5: 806,

  // scene 1 · hook
  heroIn: [8, 26] as const,
  heroRows: [24, 44] as const,
  portIn: 44,
  markerIn: 48,
  copy1AIn: [26, 44] as const,
  copy1BIn: [62, 80] as const,

  // scene 2 · the team
  heroMove: [150, 172] as const,
  copy1Out: [150, 162] as const,
  copy2AIn: [162, 180] as const,
  copy2BIn: [186, 204] as const,
  agentEntries: [184, 210, 236] as const,
  agentEntryDur: 18,

  // scene 3 · the cost
  copy2Out: [360, 372] as const,
  copy3AIn: [372, 390] as const,
  copy3BIn: [396, 414] as const,
  wrong: { draw: [386, 398], move: [388, 406], flash: 406, fade: [420, 438] } as const,
  correct: { draw: [432, 454], move: [436, 458], land: 458 } as const,
  trayHeaderIn: [436, 450] as const,
  chipFly: [[440, 472], [480, 512], [520, 552]] as const,
  pendingIn: [558, 570] as const,
  shortDraw: [500, 522] as const,
  freeze: 626,
  pauseLen: 22,
  flashW: [556, 578] as const,

  // scene 4 · the structure
  holdEnd: 648,
  reorg: [648, 716] as const,
  reorgStagger: 8,
  reorgDur: 48,
  copy3Out: [644, 656] as const,
  copy4AIn: [656, 674] as const,
  copy4BIn: [736, 756] as const,
  heroRow4In: [700, 716] as const,
  trunkDraw: [704, 718] as const,
  railDraw: [712, 730] as const,
  dropDraw: [728, 736, 744] as const,
  dropDur: 12,
  pendingLand: [726, 748] as const,
  dispatch: 752,
  dispatchSpeed: 20,
  landAt: [783, 800, 833] as const,
  flowFrom: 840,

  // scene 5 · brand
  endcardAt: 872,
  sceneOut: [872, 890] as const,
} as const;

/** Music duck windows while the voiceover speaks (frames). */
export const DUCKS: ReadonlyArray<readonly [number, number]> = [
  [16, 88],
  [158, 226],
  [366, 486],
  [664, 920],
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
export const pulse = (frame: number, at: number, up = 3, down = 5): number =>
  interpolate(frame, [at, at + up, at + up + down], [0, 1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
