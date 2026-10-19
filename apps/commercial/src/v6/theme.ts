import { Easing, interpolate } from "remotion";

/**
 * CORTEX -- "MORE AGENTS. ONE DIRECTION." (V6) design system.
 *
 * Palette is the one fixed by the V6 briefing. It intentionally differs from
 * the shared src/theme.ts (which belongs to the earlier films), so this piece
 * owns its tokens instead of re-exporting them.
 */
export const palette = {
  /** Background. */
  bg: "#0D0F0E",
  /** Dark surface (panels, cards). */
  surface: "#151816",
  /** Elevated surface (chips, hover). */
  elevated: "#1C201D",
  /** Technical border. */
  border: "#2A2E2B",
  /** Forest green -- structure and connections. */
  forest: "#315C46",
  /** Highlight green -- focus and selection. */
  highlight: "#548565",
  /** Light green -- scarce accent text. */
  lightGreen: "#A3D6B1",
  /** Primary text. */
  text: "#F2F3F2",
  /** Secondary text. */
  textSecondary: "#8F9991",
} as const;

/**
 * Display: Space Grotesk 700 (self-hosted, OFL).
 * Mono:    JetBrains Mono (self-hosted, OFL) -- commands, labels, data.
 * UI:      Inter (self-hosted, OFL) -- dashboard body copy.
 * Every family carries a local fallback: nothing is fetched at render time.
 */
export const fonts = {
  display: "'Space Grotesk', 'Inter', 'Helvetica Neue', sans-serif",
  mono: "'JetBrains Mono', 'SFMono-Regular', 'Consolas', monospace",
  ui: "'Inter', 'Helvetica Neue', Arial, sans-serif",
} as const;

export const ease = {
  /** Fast attack, long settle -- entrances and type reveals. */
  arrive: Easing.bezier(0.16, 1, 0.3, 1),
  /** Deliberate acceleration/deceleration -- moves and morphs. */
  move: Easing.bezier(0.65, 0, 0.35, 1),
  /** Snappy out -- panel snaps. */
  snap: Easing.bezier(0.2, 0.9, 0.3, 1),
  /** Gentle settle -- ripples and exits that should not announce themselves. */
  out: Easing.bezier(0.33, 1, 0.68, 1),
  /** Barely eased -- steady sweeps. */
  linear: (t: number) => t,
} as const;

/** Safe area for 1080x1920: platform chrome can cover edges and the bottom. */
export const SAFE = {
  left: 80,
  right: 80,
  top: 150,
  bottom: 150,
} as const;

/** Canvas width minus the safe margins. */
export const CONTENT_W = 1080 - SAFE.left - SAFE.right;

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

export const fade = (frame: number, from: number, to: number): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

export const mix = (a: number, b: number, t: number): number => a + (b - a) * t;

export const clamp01 = (v: number): number => Math.max(0, Math.min(1, v));

/** Short triangular accent pulse: 1 at `at + up`, 0 before/after. */
export const pulse = (frame: number, at: number, up = 3, down = 5): number =>
  interpolate(frame, [at, at + up, at + up + down], [0, 1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

/** Eased 0..1 over a rectilinear move expressed as a single progress value. */
export const step = (
  frame: number,
  from: number,
  to: number,
  easing: (t: number) => number = ease.move,
): number => ramp(frame, from, to, easing);
