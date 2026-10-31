import type { CSSProperties, ReactNode } from "react";
import { interpolate, useCurrentFrame, Easing } from "remotion";
import { COLORS } from "../theme";

export const Text: React.FC<{ style?: CSSProperties; children?: ReactNode }> = ({ style, children }) => <div style={style}>{children}</div>;

export const Reveal: React.FC<{ start: number; duration?: number; children: ReactNode; style?: CSSProperties }> = ({ start, duration = 18, children, style }) => {
  const frame = useCurrentFrame();
  const offset = interpolate(frame, [start, start + duration], [105, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  return (
    <div style={{ overflow: "hidden", paddingBottom: "0.16em", marginBottom: "-0.16em", ...style }}>
      <div style={{ translate: "0 " + offset + "%" }}>{children}</div>
    </div>
  );
};

export const Fade: React.FC<{ start: number; duration?: number; out?: number; outDuration?: number; children: ReactNode; style?: CSSProperties }> = ({ start, duration = 14, out, outDuration = 14, children, style }) => {
  const frame = useCurrentFrame();
  const enter = interpolate(frame, [start, start + duration], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });
  const exit = out === undefined ? 1 : interpolate(frame, [out, out + outDuration], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.inCubic,
  });

  return <div style={{ opacity: enter * exit, ...style }}>{children}</div>;
};

export const SlideUp: React.FC<{ start: number; duration?: number; children: ReactNode; style?: CSSProperties }> = ({ start, duration = 18, children, style }) => {
  const frame = useCurrentFrame();
  const translateY = interpolate(frame, [start, start + duration], [40, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  return <div style={{ transform: `translateY(${translateY}%)`, ...style }}>{children}</div>;
};

export const ScaleIn: React.FC<{ start: number; duration?: number; children: ReactNode; style?: CSSProperties }> = ({ start, duration = 18, children, style }) => {
  const frame = useCurrentFrame();
  const scale = interpolate(frame, [start, start + duration], [0.92, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outBack,
  });

  return <div style={{ transform: `scale(${scale})`, ...style }}>{children}</div>;
};

export const typeStyles = {
  headline: { fontFamily: "Archivo Black", fontWeight: 400, letterSpacing: "-0.04em", lineHeight: 1.08, color: COLORS.text, textTransform: "uppercase" as const },
  eyebrow: { fontFamily: "'Space Grotesk', monospace", fontWeight: 500, letterSpacing: "0.16em", color: COLORS.textSecondary, textTransform: "uppercase" as const },
  body: { fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: "1.12rem", lineHeight: 1.4, color: COLORS.text },
};