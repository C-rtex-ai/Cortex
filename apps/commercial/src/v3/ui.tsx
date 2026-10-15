import React from "react";
import { Img, staticFile } from "remotion";
import { MARGIN, palette, v3fonts } from "./theme";

export const Kicker: React.FC<{
  children: React.ReactNode;
  tone?: "muted" | "green";
  left?: number;
  top: number;
}> = ({ children, tone = "muted", left = MARGIN, top }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      fontFamily: v3fonts.mono,
      fontWeight: 500,
      fontSize: 24,
      letterSpacing: "0.2em",
      color: tone === "green" ? palette.healthy : palette.textSecondary,
      whiteSpace: "nowrap",
    }}
  >
    {tone === "green" ? "● " : ""}
    {children}
  </div>
);

export const Headline: React.FC<{
  lines: string[];
  size?: number;
  left?: number;
  top: number;
  dy?: number;
  opacity?: number;
}> = ({ lines, size = 88, left = MARGIN, top, dy = 0, opacity = 1 }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      opacity,
      transform: `translateY(${dy}px)`,
      fontFamily: v3fonts.display,
      fontWeight: 700,
      fontSize: size,
      lineHeight: 1.03,
      color: palette.text,
      letterSpacing: "-0.01em",
      whiteSpace: "pre-line",
    }}
  >
    {lines.join("\n")}
  </div>
);

export const Rule: React.FC<{
  top: number;
  left?: number;
  width: number;
  height?: number;
  color?: string;
  opacity?: number;
}> = ({ top, left = MARGIN, width, height = 1, color = palette.border, opacity = 1 }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      width,
      height,
      backgroundColor: color,
      opacity,
    }}
  />
);

export const StatusChip: React.FC<{
  label: string;
  tone: "run" | "fail" | "retry" | "done";
  left?: number;
  top: number;
  opacity?: number;
}> = ({ label, tone, left, top, opacity = 1 }) => {
  const map = {
    run: { dot: palette.healthy, text: palette.healthy, border: palette.border },
    fail: { dot: palette.failure, text: palette.failure, border: palette.failure },
    retry: { dot: palette.textSecondary, text: palette.textSecondary, border: palette.textSecondary },
    done: { dot: palette.healthy, text: palette.text, border: palette.healthy },
  } as const;
  const c = map[tone];
  return (
    <div
      style={{
        position: "absolute",
        left,
        top,
        opacity,
        display: "flex",
        alignItems: "center",
        gap: 10,
        height: 44,
        padding: "0 16px",
        border: `1px solid ${c.border}`,
        backgroundColor: palette.surface,
        boxSizing: "border-box",
      }}
    >
      <div style={{ width: 10, height: 10, borderRadius: 10, backgroundColor: c.dot }} />
      <div
        style={{
          fontFamily: v3fonts.mono,
          fontWeight: 500,
          fontSize: 22,
          letterSpacing: "0.12em",
          color: c.text,
        }}
      >
        {label}
      </div>
    </div>
  );
};

/**
 * Authentic product capture shown through a hard crop window.
 * The screenshot is scaled uniformly (never stretched) so the chosen
 * full-resolution region exactly fills the window.
 */
export const ProductWindow: React.FC<{
  src: string;
  region: { x: number; y: number; w: number; h: number };
  win: { x: number; y: number; w: number };
  push?: number;
  dx?: number;
  dy?: number;
  opacity?: number;
}> = ({ src, region, win, push = 1, dx = 0, dy = 0, opacity = 1 }) => {
  const s = win.w / region.w;
  const winH = Math.round(region.h * s);
  return (
    <div
      style={{
        position: "absolute",
        left: win.x,
        top: win.y,
        width: win.w,
        height: winH,
        overflow: "hidden",
        border: `1px solid ${palette.border}`,
        backgroundColor: palette.surface,
        opacity,
        transform: `translate(${dx}px, ${dy}px)`,
        boxSizing: "border-box",
      }}
    >
      <div
        style={{
          position: "absolute",
          left: 0,
          top: 0,
          width: 2880 * s,
          height: 1800 * s,
          transform: `scale(${push})`,
          transformOrigin: "50% 50%",
        }}
      >
        <Img
          src={staticFile(src)}
          style={{
            position: "absolute",
            left: -region.x * s,
            top: -region.y * s,
            width: 2880 * s,
            height: 1800 * s,
            display: "block",
          }}
        />
      </div>
    </div>
  );
};
