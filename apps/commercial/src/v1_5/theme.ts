import { Easing, interpolate } from "remotion";

export const palette = {
  bg: "#0D0F0E",
  surface: "#151816",
  surfaceElevated: "#1C201D",
  surfaceSubtle: "#111412",
  border: "#2A2E2B",
  borderHighlight: "#3A403C",
  text: "#F2F3F2",
  textMuted: "#8A938D",
  textSubtle: "#565D58",
  brandGreen: "#315C46",
  brandGreenLight: "#427A5E",
  brandAccent: "#3DD68C",
  terminalRed: "#E05666",
  terminalYellow: "#E6C07B",
  terminalGreen: "#98C379",
  terminalCyan: "#56B6C2",
  terminalBlue: "#61AFEF",
} as const;

export const fonts = {
  sans: "Inter, -apple-system, BlinkMacSystemFont, sans-serif",
  mono: "'JetBrains Mono', 'Fira Code', monospace",
  display: "'Space Grotesk', Inter, sans-serif",
} as const;

export const SAFE = {
  top: 140,
  bottom: 160,
  left: 72,
  right: 72,
} as const;

export const ease = {
  arrive: Easing.bezier(0.16, 1, 0.3, 1),
  snap: Easing.bezier(0.25, 1, 0.5, 1),
  anticipate: Easing.bezier(0.36, 0, 0.66, -0.56),
  overshoot: Easing.bezier(0.34, 1.56, 0.64, 1),
  smooth: Easing.bezier(0.4, 0, 0.2, 1),
  expoOut: Easing.bezier(0.19, 1, 0.22, 1),
} as const;

export const animate = (
  frame: number,
  from: number,
  to: number,
  outputRange: [number, number] = [0, 1],
  easing = ease.arrive,
) =>
  interpolate(frame, [from, to], outputRange, {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing,
  });

export const THEME = {
  colors: {
    ...palette,
    textPrimary: palette.text,
  },
  fonts: {
    ...fonts,
    body: fonts.sans,
  },
  SAFE,
  ease,
  animate,
};

