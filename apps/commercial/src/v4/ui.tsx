import React from "react";
import { interpolateColors } from "remotion";
import { MARGIN, palette, v4fonts } from "./theme";
import { polyLength, type Pt, type WindowSpec } from "./layout";

/** Barely-visible engineering grid — geometric substrate for the whole film. */
export const DotGrid: React.FC<{ opacity?: number }> = ({ opacity = 0.05 }) => (
  <div
    style={{
      position: "absolute",
      inset: 0,
      opacity,
      backgroundImage: `radial-gradient(${palette.border} 1.1px, transparent 1.1px)`,
      backgroundSize: "54px 54px",
    }}
  />
);

export const Headline: React.FC<{
  lines: string[];
  size: number;
  lineHeight?: number;
  top: number;
  left?: number;
  color?: string;
  opacity?: number;
  dy?: number;
  align?: "left" | "center";
}> = ({
  lines,
  size,
  lineHeight = 1.04,
  top,
  left = MARGIN,
  color = palette.text,
  opacity = 1,
  dy = 0,
  align = "left",
}) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      opacity,
      transform: `translateY(${dy}px)`,
      fontFamily: v4fonts.display,
      fontWeight: 700,
      fontSize: size,
      lineHeight,
      color,
      letterSpacing: "-0.01em",
      textAlign: align,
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
  <div style={{ position: "absolute", left, top, width, height, backgroundColor: color, opacity }} />
);

/** SVG polyline that draws itself deterministically from start to end. */
export const Connector: React.FC<{
  points: Pt[];
  progress: number;
  color?: string;
  width?: number;
  opacity?: number;
  z?: number;
}> = ({ points, progress, color = palette.healthy, width = 2, opacity = 1, z = 4 }) => {
  const len = polyLength(points);
  return (
    <svg
      width={1080}
      height={1920}
      viewBox="0 0 1080 1920"
      style={{ position: "absolute", left: 0, top: 0, opacity, zIndex: z }}
    >
      <polyline
        points={points.map((p) => `${p.x},${p.y}`).join(" ")}
        fill="none"
        stroke={color}
        strokeWidth={width}
        strokeDasharray={`${len} ${len}`}
        strokeDashoffset={len * (1 - Math.max(0, Math.min(1, progress)))}
        strokeLinejoin="miter"
        strokeLinecap="butt"
      />
    </svg>
  );
};

export const TaskToken: React.FC<{ at: Pt; opacity: number; label?: string }> = ({
  at,
  opacity,
  label = "task",
}) => (
  <>
    <div
      style={{
        position: "absolute",
        left: at.x - 12,
        top: at.y - 12,
        width: 24,
        height: 24,
        border: `2px solid ${palette.healthy}`,
        opacity,
        boxSizing: "border-box",
        zIndex: 22,
      }}
    >
      <div
        style={{
          position: "absolute",
          left: 5,
          top: 5,
          width: 10,
          height: 10,
          backgroundColor: palette.healthy,
        }}
      />
    </div>
    <div
      style={{
        position: "absolute",
        left: at.x + 20,
        top: at.y - 10,
        fontFamily: v4fonts.mono,
        fontSize: 16,
        letterSpacing: "0.08em",
        color: palette.textSecondary,
        opacity: opacity * 0.9,
        whiteSpace: "nowrap",
        zIndex: 22,
      }}
    >
      {label}
    </div>
  </>
);

export const Chip: React.FC<{ cx: number; cy: number; label: string; opacity: number }> = ({
  cx,
  cy,
  label,
  opacity,
}) => (
  <div
    style={{
      position: "absolute",
      left: cx - 46,
      top: cy - 20,
      width: 92,
      height: 40,
      border: `1px solid ${palette.border}`,
      backgroundColor: palette.surface,
      display: "flex",
      alignItems: "center",
      justifyContent: "center",
      fontFamily: v4fonts.mono,
      fontSize: 15,
      letterSpacing: "0.08em",
      color: palette.textSecondary,
      opacity,
      boxSizing: "border-box",
      zIndex: 20,
    }}
  >
    {label}
  </div>
);

/** One execution stream — a precise, understated terminal card. */
export const WindowPiece: React.FC<{
  spec: WindowSpec;
  x: number;
  y: number;
  w: number;
  h: number;
  appear: number;
  rowsT: number;
  contentOpacity: number;
  flashWhite: number;
  flashGreen: number;
  blinkOn: boolean;
  opacity: number;
  z: number;
}> = ({
  spec,
  x,
  y,
  w,
  h,
  appear,
  rowsT,
  contentOpacity,
  flashWhite,
  flashGreen,
  blinkOn,
  opacity,
  z,
}) => {
  const greenBase = interpolateColors(flashGreen, [0, 1], [palette.border, palette.healthy]);
  const borderColor = interpolateColors(flashWhite, [0, 1], [greenBase, palette.text]);
  return (
    <div
      style={{
        position: "absolute",
        left: 0,
        top: 0,
        width: w,
        height: h,
        transform: `translate(${x}px, ${y}px) translateY(${(1 - appear) * 26}px)`,
        opacity: opacity * appear,
        border: `1px solid ${borderColor}`,
        backgroundColor: palette.surface,
        boxShadow: "0 16px 36px rgba(0, 0, 0, 0.36)",
        boxSizing: "border-box",
        overflow: "hidden",
        zIndex: z,
      }}
    >
      <div
        style={{
          height: 40,
          display: "flex",
          alignItems: "center",
          gap: 10,
          padding: "0 16px",
          borderBottom: `1px solid ${palette.border}`,
        }}
      >
        <div
          style={{
            width: 7,
            height: 7,
            backgroundColor: spec.origin ? palette.healthy : "transparent",
            border: spec.origin ? "none" : `1px solid ${palette.textSecondary}`,
          }}
        />
        <div
          style={{
            fontFamily: v4fonts.mono,
            fontSize: 17,
            letterSpacing: "0.08em",
            color: palette.textSecondary,
          }}
        >
          {spec.title}
        </div>
      </div>
      <div style={{ padding: "14px 16px", opacity: contentOpacity }}>
        {spec.rows.map((row, i) => {
          const rowIn = Math.max(0, Math.min(1, rowsT * 3.2 - i));
          const isLast = i === spec.rows.length - 1;
          return (
            <div
              key={row}
              style={{
                fontFamily: v4fonts.mono,
                fontSize: 16,
                lineHeight: "26px",
                color: palette.textSecondary,
                opacity: rowIn * 0.85,
                whiteSpace: "nowrap",
                display: "flex",
                alignItems: "center",
              }}
            >
              {row}
              {isLast && (
                <span
                  style={{
                    display: "inline-block",
                    width: 9,
                    height: 17,
                    marginLeft: 8,
                    backgroundColor: palette.textSecondary,
                    opacity: blinkOn ? 0.9 : 0,
                  }}
                />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
};

/** The single task node at the top of the coordination graph. */
export const TaskNode: React.FC<{
  x: number;
  y: number;
  w: number;
  h: number;
  opacity: number;
  dy?: number;
}> = ({ x, y, w, h, opacity, dy = 0 }) => (
  <div
    style={{
      position: "absolute",
      left: x,
      top: y,
      width: w,
      height: h,
      transform: `translateY(${dy}px)`,
      opacity,
      border: `1px solid ${palette.border}`,
      backgroundColor: palette.surface,
      display: "flex",
      alignItems: "center",
      gap: 14,
      padding: "0 24px",
      boxSizing: "border-box",
      zIndex: 12,
    }}
  >
    <div style={{ width: 12, height: 12, backgroundColor: palette.healthy }} />
    <div
      style={{
        fontFamily: v4fonts.mono,
        fontSize: 26,
        letterSpacing: "0.1em",
        color: palette.text,
      }}
    >
      task
    </div>
  </div>
);
