import { Easing, interpolate } from "remotion";
import { palette } from "../theme";

export { palette };

export const vfonts = {
  display: "'Archivo Black', sans-serif",
  grotesk: "'Space Grotesk', sans-serif",
  mono: "'JetBrains Mono', monospace",
} as const;

export const MARGIN = 64;

/** Stepped 0..1 progression: motion in discrete jumps (editorial stutter). */
export const quant = (
  frame: number,
  start: number,
  span: number,
  steps: number,
): number => {
  const t = interpolate(frame, [start, start + span], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  return Math.floor(t * steps) / steps;
};

/** Linear hard wipe 0..1 (no easing — editorial snap). */
export const wipe = (frame: number, start: number, dur: number): number =>
  interpolate(frame, [start, start + dur], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

export const at = (frame: number, start: number): boolean => frame >= start;

export const easeRef = Easing.bezier(0.16, 1, 0.3, 1);

export const kicker: React.CSSProperties = {
  fontFamily: vfonts.mono,
  fontWeight: 500,
  fontSize: 26,
  letterSpacing: "0.22em",
  color: "#A5AAA6",
};

export const hairline: React.CSSProperties = {
  height: 1,
  backgroundColor: "#2A2E2B",
};
