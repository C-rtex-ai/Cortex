import React from "react";
import { Img, interpolate, staticFile, useCurrentFrame } from "remotion";
import { ease, fonts, palette, ramp } from "../theme";
import {
  CUES,
  FRAME_HEIGHT,
  LAYOUT,
  SCREEN,
  TERMINAL,
  type Rect,
} from "./config";

export const lin = (t: number): number => t;

const mono = fonts.mono;

const labelStyle: React.CSSProperties = {
  fontFamily: mono,
  fontWeight: 500,
  fontSize: 28,
  letterSpacing: "0.12em",
  textTransform: "uppercase",
};

// Burned-in captions double as the headlines: they equal the VO word for word.
export const Captions: React.FC = () => {
  const frame = useCurrentFrame();
  const cue = CUES.find((c) => frame >= c.from && frame <= c.to);
  if (!cue) return null;
  const local = frame - cue.from;
  // Text is already fully on frame 0; later cues start readable (never blank) and settle.
  const first = cue.from === 0;
  const opacity = first ? 1 : 0.4 + 0.6 * ramp(local, 0, 4, lin);
  const dy = first ? 0 : (1 - ramp(local, 0, 8)) * 12;
  return (
    <div
      style={{
        position: "absolute",
        left: LAYOUT.marginX,
        top: LAYOUT.captionY,
        fontFamily: mono,
        fontWeight: 500,
        fontSize: LAYOUT.captionSize,
        lineHeight: LAYOUT.captionLine,
        color: palette.text,
        whiteSpace: "pre",
        opacity,
        transform: `translateY(${dy}px)`,
      }}
    >
      {cue.lines.join("\n")}
    </div>
  );
};

// Says what the viewer is looking at: a graphic device or the real product.
export const Tag: React.FC<{ kind: "graphic" | "ui" }> = ({ kind }) => (
  <div
    style={{
      ...labelStyle,
      position: "absolute",
      left: LAYOUT.marginX,
      top: LAYOUT.tagY,
      display: "flex",
      alignItems: "center",
      gap: 12,
      padding: "8px 16px",
      border: `2px solid ${kind === "ui" ? palette.text : palette.textSecondary}`,
      color: kind === "ui" ? palette.text : palette.textSecondary,
    }}
  >
    {kind === "ui" ? (
      <span
        style={{
          width: 14,
          height: 14,
          borderRadius: 7,
          background: palette.healthy,
        }}
      />
    ) : null}
    {kind === "ui" ? "Actual product UI" : "Graphic"}
  </div>
);

// The signature device: one outlined window that closes around everything.
export const WindowFrame: React.FC = () => {
  const frame = useCurrentFrame();
  const draw = ramp(frame, 245, 285);
  if (draw <= 0) return null;
  const height = interpolate(frame, [...FRAME_HEIGHT.at], [...FRAME_HEIGHT.px], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: ease.push,
  });
  const f = LAYOUT.frame;
  return (
    <svg
      width={1080}
      height={1920}
      style={{ position: "absolute", left: 0, top: 0 }}
    >
      <rect
        x={f.x}
        y={f.y}
        width={f.w}
        height={height}
        rx={10}
        fill="none"
        stroke={palette.text}
        strokeOpacity={0.9}
        strokeWidth={3}
        pathLength={1}
        strokeDasharray={1}
        strokeDashoffset={1 - draw}
      />
    </svg>
  );
};

const CHIPS = ["PROCESS", "STATE", "LIFECYCLE"] as const;

// Abstract activity bars, never text: nothing here is invented agent output.
const BARS = [
  [0.74, 0.5, 0.86, 0.42, 0.66],
  [0.55, 0.82, 0.46, 0.7, 0.38],
  [0.86, 0.4, 0.64, 0.78, 0.5],
] as const;
const SPEED = [1, 0.72, 1.3] as const;
const OFFSET = [70, 30, 100] as const;
const CYCLE = 190;

type TerminalProps = {
  index: 0 | 1 | 2;
  title: string;
  x: number;
  y: number;
  radius: number;
  highlight: number;
  chipsOpacity: number;
  lit: readonly [boolean, boolean, boolean];
};

export const Terminal: React.FC<TerminalProps> = ({
  index,
  title,
  x,
  y,
  radius,
  highlight,
  chipsOpacity,
  lit,
}) => {
  const frame = useCurrentFrame();
  const own = ((frame + OFFSET[index]) * SPEED[index]) % CYCLE;
  const clear = 1 - interpolate(own, [165, 185], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const bodyW = TERMINAL.w - 40;
  const bodyTop = TERMINAL.titleBar + 22;
  const bars = BARS[index].map((target, i) => {
    const p = Math.min(1, Math.max(0, (own - i * 24) / 36));
    return { y: i * 28, w: target * bodyW * p, p };
  });
  const last = bars.reduce((acc, b, i) => (b.p > 0 ? i : acc), 0);
  const cursorOn = Math.floor((frame + index * 10) / 15) % 2 === 0;
  return (
    <div
      style={{
        position: "absolute",
        left: x,
        top: y,
        width: TERMINAL.w,
        height: TERMINAL.h,
        boxSizing: "border-box",
        background: palette.surface,
        border: `2px solid ${palette.border}`,
        borderRadius: radius,
        overflow: "hidden",
      }}
    >
      <div
        style={{
          height: TERMINAL.titleBar,
          boxSizing: "border-box",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "0 20px",
          borderBottom: `2px solid ${palette.border}`,
        }}
      >
        <span
          style={{
            ...labelStyle,
            letterSpacing: "0.08em",
            color: highlight > 0.5 ? palette.text : palette.textSecondary,
          }}
        >
          {title}
        </span>
        <div style={{ display: "flex", gap: 10, opacity: chipsOpacity }}>
          {CHIPS.map((label, i) => (
            <span
              key={label}
              style={{
                ...labelStyle,
                letterSpacing: "0.06em",
                padding: "2px 12px",
                border: `2px solid ${lit[i] ? palette.text : palette.border}`,
                color: lit[i] ? palette.text : palette.textSecondary,
                opacity: lit[i] ? 1 : 0.55,
              }}
            >
              {label}
            </span>
          ))}
        </div>
      </div>
      {bars.map((b, i) => (
        <div
          key={i}
          style={{
            position: "absolute",
            left: 20,
            top: bodyTop + b.y,
            width: b.w,
            height: 14,
            borderRadius: 7,
            background: palette.textSecondary,
            opacity: 0.32 * clear,
          }}
        />
      ))}
      <div
        style={{
          position: "absolute",
          left: 20 + bars[last].w + 12,
          top: bodyTop + bars[last].y - 6,
          width: 14,
          height: 26,
          background: palette.textSecondary,
          opacity: cursorOn ? 0.9 * clear : 0,
        }}
      />
      <div
        style={{
          position: "absolute",
          inset: 0,
          border: `2px solid ${palette.textSecondary}`,
          borderRadius: radius,
          opacity: highlight,
        }}
      />
    </div>
  );
};

type MapRect = (r: Rect) => React.CSSProperties;

// A crop of the real capture, drawn at its true pixels: uniform scale, no stretch.
export const RealShot: React.FC<{
  region: Rect;
  opacity: number;
  scale?: number;
  children?: (map: MapRect) => React.ReactNode;
}> = ({ region, opacity, scale = 1, children }) => {
  if (opacity <= 0) return null;
  const inner = LAYOUT.frame.w - 2 * LAYOUT.pad;
  const s = inner / region.w;
  const map: MapRect = (r) => ({
    position: "absolute",
    left: (r.x - region.x) * s,
    top: (r.y - region.y) * s,
    width: r.w * s,
    height: r.h * s,
  });
  return (
    <div
      style={{
        position: "absolute",
        left: LAYOUT.frame.x + LAYOUT.pad,
        top: LAYOUT.frame.y + LAYOUT.pad,
        width: inner,
        height: region.h * s,
        overflow: "hidden",
        borderRadius: 4,
        opacity,
      }}
    >
      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `scale(${scale})`,
          transformOrigin: "50% 50%",
        }}
      >
        <Img
          src={staticFile(SCREEN.src)}
          style={{
            position: "absolute",
            maxWidth: "none",
            width: SCREEN.w * s,
            height: SCREEN.h * s,
            left: -region.x * s,
            top: -region.y * s,
          }}
        />
        {children ? children(map) : null}
      </div>
    </div>
  );
};

export const Ring: React.FC<{ box: React.CSSProperties; opacity: number }> = ({
  box,
  opacity,
}) =>
  opacity > 0 ? (
    <div
      style={{
        ...box,
        boxSizing: "border-box",
        border: `3px solid ${palette.text}`,
        borderRadius: 6,
        opacity,
      }}
    />
  ) : null;

// Quotes the UI word next to its ring, set large enough to read on a phone.
export const StateLabel: React.FC<{
  box: React.CSSProperties;
  text: string;
  opacity: number;
}> = ({ box, text, opacity }) =>
  opacity > 0 ? (
    <div
      style={{
        ...labelStyle,
        position: "absolute",
        left: box.left,
        top: (box.top as number) + (box.height as number) + 10,
        padding: "6px 14px",
        background: palette.bg,
        border: `2px solid ${palette.text}`,
        color: palette.text,
        opacity,
      }}
    >
      {text}
    </div>
  ) : null;
