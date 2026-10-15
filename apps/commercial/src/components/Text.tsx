import type { CSSProperties, ReactNode } from "react";
import { interpolate, useCurrentFrame } from "remotion";
import { ease, palette } from "../theme";

type RevealProps = {
  start: number;
  duration?: number;
  children: ReactNode;
  style?: CSSProperties;
};

export const Reveal: React.FC<RevealProps> = ({
  start,
  duration = 18,
  children,
  style,
}) => {
  const frame = useCurrentFrame();
  const offset = interpolate(frame, [start, start + duration], [105, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.arrive,
  });

  return (
    <div
      style={{
        overflow: "hidden",
        paddingBottom: "0.16em",
        marginBottom: "-0.16em",
        ...style,
      }}
    >
      <div style={{ translate: `0 ${offset}%` }}>{children}</div>
    </div>
  );
};

type FadeProps = {
  start: number;
  duration?: number;
  out?: number;
  outDuration?: number;
  children: ReactNode;
  style?: CSSProperties;
};

export const Fade: React.FC<FadeProps> = ({
  start,
  duration = 14,
  out,
  outDuration = 14,
  children,
  style,
}) => {
  const frame = useCurrentFrame();
  const enter = interpolate(frame, [start, start + duration], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.arrive,
  });
  const exit =
    out === undefined
      ? 1
      : interpolate(frame, [out, out + outDuration], [1, 0], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        });

  return <div style={{ opacity: enter * exit, ...style }}>{children}</div>;
};

export const headline: CSSProperties = {
  fontFamily: "Inter, sans-serif",
  fontWeight: 600,
  letterSpacing: "-0.02em",
  lineHeight: 1.06,
  color: palette.text,
};

export const support: CSSProperties = {
  fontFamily: "Inter, sans-serif",
  fontWeight: 500,
  lineHeight: 1.3,
  color: palette.textSecondary,
};

export const eyebrow: CSSProperties = {
  fontFamily: "'JetBrains Mono', monospace",
  fontWeight: 500,
  letterSpacing: "0.16em",
  color: palette.textSecondary,
};
