import React from "react";
import { Img, staticFile } from "remotion";
import { fonts, palette } from "./theme";
import { SAFE_LEFT, SAFE_W } from "./layout";

/** Barely-visible dot substrate. Depth without competing with the type. */
export const TechnicalGrid: React.FC<{ opacity?: number }> = ({ opacity = 0.5 }) => (
  <div
    style={{
      position: "absolute",
      inset: 0,
      opacity,
      backgroundImage: `radial-gradient(${palette.border} 1px, transparent 1px)`,
      backgroundSize: "60px 60px",
    }}
  />
);

/** Vignette, so the centre of frame always carries the most contrast. */
export const Vignette: React.FC = () => (
  <div
    style={{
      position: "absolute",
      inset: 0,
      background:
        "radial-gradient(120% 62% at 50% 44%, rgba(13,15,14,0) 40%, rgba(13,15,14,0.72) 100%)",
    }}
  />
);

/**
 * Editorial display type. `center` spans the safe width so a line centres
 * regardless of how wide its glyphs measure.
 */
export const Headline: React.FC<{
  children: React.ReactNode;
  size: number;
  top?: number;
  left?: number;
  color?: string;
  opacity?: number;
  weight?: number;
  tracking?: string;
  lineHeight?: number;
  center?: boolean;
  dx?: number;
  dy?: number;
}> = ({
  children,
  size,
  top,
  left,
  color = palette.text,
  opacity = 1,
  weight = 700,
  tracking = "-0.015em",
  lineHeight = 1.04,
  center = false,
  dx = 0,
  dy = 0,
}) => (
  <div
    style={{
      position: "absolute",
      ...(center
        ? { left: SAFE_LEFT, width: SAFE_W, textAlign: "center" as const }
        : { left: left ?? 180 }),
      top,
      opacity,
      transform: `translate(${dx}px, ${dy}px)`,
      fontFamily: fonts.display,
      fontWeight: weight,
      fontSize: size,
      lineHeight,
      color,
      letterSpacing: tracking,
      whiteSpace: "pre",
    }}
  >
    {children}
  </div>
);

/** Monospace label: commands, identifiers, data, state. */
export const Mono: React.FC<{
  children: React.ReactNode;
  size?: number;
  color?: string;
  opacity?: number;
  tracking?: string;
  left?: number;
  top?: number;
  center?: boolean;
  right?: number;
  weight?: number;
}> = ({ children, size = 22, color = palette.textSecondary, opacity = 1, tracking = "0.12em", left, top, center, right, weight = 400 }) => (
  <div
    style={{
      position: "absolute",
      ...(center
        ? { left: SAFE_LEFT, width: SAFE_W, textAlign: "center" as const }
        : right !== undefined
          ? { right }
          : { left }),
      top,
      opacity,
      fontFamily: fonts.mono,
      fontWeight: weight,
      fontSize: size,
      letterSpacing: tracking,
      color,
      whiteSpace: "pre",
    }}
  >
    {children}
  </div>
);

/** Dark surface with a technical border — panels, cards, plates. */
export const Plate: React.FC<{
  rect: { x: number; y: number; w: number; h: number };
  opacity?: number;
  borderColor?: string;
  bg?: string;
  children?: React.ReactNode;
  z?: number;
}> = ({ rect, opacity = 1, borderColor = palette.border, bg = palette.surface, children, z = 10 }) => (
  <div
    style={{
      position: "absolute",
      left: rect.x,
      top: rect.y,
      width: rect.w,
      height: rect.h,
      opacity,
      border: `1px solid ${borderColor}`,
      backgroundColor: bg,
      boxSizing: "border-box",
      overflow: "hidden",
      zIndex: z,
    }}
  >
    {children}
  </div>
);

/** A thin rule. */
export const Rule: React.FC<{
  left: number;
  top: number;
  width: number;
  height?: number;
  color?: string;
  opacity?: number;
  z?: number;
}> = ({ left, top, width, height = 1, color = palette.border, opacity = 1, z = 5 }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      width,
      height,
      backgroundColor: color,
      opacity,
      zIndex: z,
    }}
  />
);

/**
 * Left-to-right mask reveal. Used for the signature and CTA so type arrives as
 * a decisive wipe rather than a generic fade.
 */
export const Wipe: React.FC<{ progress: number; children: React.ReactNode }> = ({ progress, children }) => (
  <div style={{ clipPath: `inset(0 ${(1 - Math.max(0, Math.min(1, progress))) * 100}% 0 0)` }}>
    {children}
  </div>
);

/** Small status chip used on the agent panels. */
export const StatusChip: React.FC<{
  left: number;
  top: number;
  text: string;
  opacity?: number;
  active?: boolean;
}> = ({ left, top, text, opacity = 1, active = false }) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      height: 30,
      padding: "0 12px",
      display: "flex",
      alignItems: "center",
      border: `1px solid ${active ? palette.highlight : palette.border}`,
      backgroundColor: palette.elevated,
      opacity,
      boxSizing: "border-box",
    }}
  >
    <div
      style={{
        width: 6,
        height: 6,
        backgroundColor: active ? palette.lightGreen : palette.highlight,
        marginRight: 9,
      }}
    />
    <span
      style={{
        fontFamily: fonts.mono,
        fontSize: 17,
        letterSpacing: "0.1em",
        color: active ? palette.lightGreen : palette.textSecondary,
        whiteSpace: "nowrap",
      }}
    >
      {text}
    </span>
  </div>
);

/** Square node used at line junctions. */
export const Node: React.FC<{ x: number; y: number; size?: number; color?: string; opacity?: number; filled?: boolean }> = ({
  x,
  y,
  size = 12,
  color = palette.highlight,
  opacity = 1,
  filled = true,
}) => (
  <div
    style={{
      position: "absolute",
      left: x - size / 2,
      top: y - size / 2,
      width: size,
      height: size,
      border: `1.5px solid ${color}`,
      backgroundColor: filled ? color : palette.bg,
      opacity,
      boxSizing: "border-box",
    }}
  />
);

/** The official Cortex mark, used only where the brand is signed off. */
export const CortexMark: React.FC<{ size: number; left: number; top: number; opacity?: number }> = ({
  size,
  left,
  top,
  opacity = 1,
}) => (
  <Img
    src={staticFile("img/logo.png")}
    style={{ position: "absolute", left, top, width: size, height: size, opacity, zIndex: 12 }}
  />
);

/** The stylised filter pointer: geometry, never an operating-system cursor. */
export const Pointer: React.FC<{ x: number; y: number; opacity: number; pressed?: number }> = ({
  x,
  y,
  opacity,
  pressed = 0,
}) => (
  <div style={{ position: "absolute", left: x, top: y, opacity, zIndex: 40 }}>
    <div
      style={{
        position: "absolute",
        left: -14,
        top: -14,
        width: 28,
        height: 28,
        border: `1.5px solid ${palette.lightGreen}`,
        borderRadius: "50%",
        boxSizing: "border-box",
        transform: `scale(${1 - 0.18 * pressed})`,
        backgroundColor: `rgba(163,214,177,${0.12 * pressed})`,
      }}
    />
    <div
      style={{
        position: "absolute",
        left: -5,
        top: -5,
        width: 10,
        height: 10,
        backgroundColor: palette.lightGreen,
        transform: "rotate(45deg)",
      }}
    />
  </div>
);
