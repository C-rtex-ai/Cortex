import { Easing, interpolate } from "remotion";

export const palette = {
  bg: "#0D0F0E",
  surface: "#151816",
  elevated: "#1C201D",
  border: "#2A2E2B",
  text: "#F2F3F2",
  textSecondary: "#A5AAA6",
  primary: "#315C46",
  healthy: "#5E9E7A",
  failure: "#CF7B73",
} as const;

export const fonts = {
  sans: "Inter, sans-serif",
  mono: "'JetBrains Mono', monospace",
} as const;

export const ease = {
  arrive: Easing.bezier(0.16, 1, 0.3, 1),
  tension: Easing.bezier(0.65, 0, 0.35, 1),
  drift: Easing.bezier(0.4, 0, 0.6, 1),
  push: Easing.bezier(0.4, 0, 0.2, 1),
  out: Easing.bezier(0.7, 0, 0.84, 0),
} as const;

export const SAFE = {
  left: 150,
  top: 110,
  bottom: 110,
} as const;

export const ramp = (
  frame: number,
  from: number,
  to: number,
  easing: (t: number) => number = ease.arrive,
): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing,
  });

export const opacityRamp = (frame: number, from: number, to: number): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
