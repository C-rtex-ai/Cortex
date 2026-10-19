import React from "react";
import { interpolateColors } from "remotion";
import { palette, v5fonts } from "./theme";
import { polyLength, type Pt } from "./layout";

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
}> = ({
  lines,
  size,
  lineHeight = 1.06,
  top,
  left = 72,
  color = palette.text,
  opacity = 1,
  dy = 0,
}) => (
  <div
    style={{
      position: "absolute",
      left,
      top,
      opacity,
      transform: `translateY(${dy}px)`,
      fontFamily: v5fonts.display,
      fontWeight: 700,
      fontSize: size,
      lineHeight,
      color,
      letterSpacing: "-0.015em",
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
}> = ({ top, left = 72, width, height = 1, color = palette.border, opacity = 1 }) => (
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
  dashed?: boolean;
}> = ({ points, progress, color = palette.healthy, width = 2, opacity = 1, z = 4, dashed }) => {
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
        strokeDasharray={dashed ? `10 8` : `${len} ${len}`}
        strokeDashoffset={dashed ? 0 : len * (1 - Math.max(0, Math.min(1, progress)))}
        strokeLinejoin="miter"
        strokeLinecap="butt"
      />
    </svg>
  );
};

/** Outlined task marker with a green core, plus its mono label. */
export const TaskToken: React.FC<{
  at: Pt;
  opacity: number;
  label?: string;
  scale?: number;
}> = ({ at, opacity, label, scale = 1 }) => (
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
        transform: `scale(${scale})`,
        transformOrigin: "center",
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
    {label ? (
      <div
        style={{
          position: "absolute",
          left: at.x + 20,
          top: at.y - 10,
          fontFamily: v5fonts.mono,
          fontSize: 16,
          letterSpacing: "0.06em",
          color: palette.textSecondary,
          opacity: opacity * 0.9,
          whiteSpace: "nowrap",
          zIndex: 22,
        }}
      >
        {label}
      </div>
    ) : null}
  </>
);

/** A bare inbound token square (no label) travelling a route. */
export const Token: React.FC<{ at: Pt; opacity: number }> = ({ at, opacity }) => (
  <div
    style={{
      position: "absolute",
      left: at.x - 9,
      top: at.y - 9,
      width: 18,
      height: 18,
      border: `2px solid ${palette.healthy}`,
      backgroundColor: palette.bg,
      boxSizing: "border-box",
      opacity,
      transform: "rotate(45deg)",
      transformOrigin: "center",
      zIndex: 26,
    }}
  >
    <div
      style={{
        position: "absolute",
        left: 4,
        top: 4,
        width: 6,
        height: 6,
        backgroundColor: palette.healthy,
      }}
    />
  </div>
);

/** Output chip that flies into the review tray. */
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
      fontFamily: v5fonts.mono,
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

/** Dispatch port: the green notch on the hero's bottom edge. */
export const Port: React.FC<{ x: number; y: number; opacity: number; flash?: number }> = ({
  x,
  y,
  opacity,
  flash = 0,
}) => (
  <div
    style={{
      position: "absolute",
      left: x - 8,
      top: y - 8,
      width: 16,
      height: 16,
      backgroundColor: palette.healthy,
      opacity: opacity * (0.75 + 0.25 * flash),
      transform: `scale(${1 + 0.35 * flash})`,
      transformOrigin: "center",
      zIndex: 24,
    }}
  />
);

/** Hollow marker sitting at the dead end of a handoff that stopped short. */
export const DeadEnd: React.FC<{ at: Pt; opacity: number }> = ({ at, opacity }) => (
  <div
    style={{
      position: "absolute",
      left: at.x - 7,
      top: at.y - 7,
      width: 14,
      height: 14,
      border: `1.5px solid ${palette.textSecondary}`,
      boxSizing: "border-box",
      opacity: opacity * 0.8,
      zIndex: 21,
    }}
  />
);

/** One terminal card — the single UI language of the film. */
export const WindowPiece: React.FC<{
  title: string;
  rows: string[];
  extra?: { text: string; opacity: number };
  x: number;
  y: number;
  w: number;
  h: number;
  appear: number;
  rowsT: number;
  contentOpacity: number;
  flashWhite?: number;
  flashGreen?: number;
  flashFail?: number;
  blinkOn: boolean;
  opacity: number;
  origin?: boolean;
  fontSize?: number;
  lineHeight?: number;
  z: number;
}> = ({
  title,
  rows,
  extra,
  x,
  y,
  w,
  h,
  appear,
  rowsT,
  contentOpacity,
  flashWhite = 0,
  flashGreen = 0,
  flashFail = 0,
  blinkOn,
  opacity,
  origin = false,
  fontSize: fontSizeProp,
  lineHeight: lineHeightProp,
  z,
}) => {
  const greenBase = interpolateColors(flashGreen, [0, 1], [palette.border, palette.healthy]);
  const failBase = interpolateColors(flashFail, [0, 1], [greenBase, palette.failure]);
  const borderColor = interpolateColors(flashWhite, [0, 1], [failBase, palette.text]);
  const fontSize = fontSizeProp ?? (w >= 400 ? 17 : 15);
  const lineHeight = lineHeightProp ?? (w >= 400 ? 30 : 26);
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
            backgroundColor: origin ? palette.healthy : "transparent",
            border: origin ? "none" : `1px solid ${palette.textSecondary}`,
          }}
        />
        <div
          style={{
            fontFamily: v5fonts.mono,
            fontSize: fontSize + 2,
            letterSpacing: "0.14em",
            color: palette.textSecondary,
          }}
        >
          {title}
        </div>
      </div>
      <div style={{ padding: "14px 16px", opacity: contentOpacity }}>
        {rows.map((row, i) => {
          const rowIn = Math.max(0, Math.min(1, rowsT * 3.2 - i));
          const isLast = i === rows.length - 1;
          return (
            <div
              key={row}
              style={{
                fontFamily: v5fonts.mono,
                fontSize,
                lineHeight: `${lineHeight}px`,
                color: palette.textSecondary,
                opacity: rowIn * 0.85,
                whiteSpace: "nowrap",
                display: "flex",
                alignItems: "center",
              }}
            >
              {row}
              {isLast && (!extra || extra.opacity < 0.05) ? (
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
              ) : null}
            </div>
          );
        })}
        {extra && extra.opacity > 0.001 ? (
          <div
            style={{
              fontFamily: v5fonts.mono,
              fontSize,
              lineHeight: `${lineHeight}px`,
              color: palette.textSecondary,
              opacity: extra.opacity * 0.85,
              whiteSpace: "nowrap",
            }}
          >
            {extra.text}
          </div>
        ) : null}
      </div>
    </div>
  );
};
