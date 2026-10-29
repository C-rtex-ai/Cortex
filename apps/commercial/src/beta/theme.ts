import { interpolate, useCurrentFrame } from "remotion";
import { Easing } from "../easing";
import { COLORS } from "../theme";

export const COLORS = {
  bg: "#0D0F0E",
  surface: "#151816",
  surface2: "#1C201D",
  border: "#2A2E2B",
  text: "#F2F3F2",
  textSecondary: "#9AA39D",
  accent: "#315C46",
  accentSoft: "#3E7053",
};

export const ease = {
  arrive: Easing.outCubic,
  depart: Easing.inCubic,
  punch: Easing.outBack,
  smooth: Easing.bezier(0.22, 1, 0.36, 1),
};

export const clamp = (value: number, min: number, max: number) =>
  Math.min(max, Math.max(min, value));

export const t = (frame: number, start: number, duration: number) =>
  interpolate(frame, [start, start + duration], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.linear,
  });

export const fadeIn = (frame: number, start: number, duration = 16) =>
  interpolate(frame, [start, start + duration], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.arrive,
  });

export const fadeOut = (frame: number, out: number, duration = 16) =>
  interpolate(frame, [out, out + duration], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.depart,
  });

export const springOut = (frame: number, start: number, duration = 18) =>
  interpolate(frame, [start, start + duration], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.punch,
  });

export const hold = (frame: number, at: number, duration = 12) =>
  interpolate(frame, [at, at + duration], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.linear,
  });
