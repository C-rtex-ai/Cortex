import React from "react";
import { interpolate, useCurrentFrame } from "remotion";
import { parallax, useCamera } from "./Camera";
import { DESIGN } from "./design";
import {
  CameraPose,
  GREEN_CONNECTIONS,
  moveEasing,
  PARALLAX,
  VIEW_CENTER_X,
  VIEW_CENTER_Y,
} from "./timeline";

/**
 * The monolith.
 *
 * A single, self-contained SVG built from a small set of reusable modules.
 * Every module knows its parked (initial) and final (assembled) transform,
 * the frames in which it starts moving and lands, and its depth. The camera
 * applies a depth-weighted projection to each layer, so the structure reads
 * as a deep object and the whole film renders deterministically frame by
 * frame.
 *
 * The geometry is symmetric about the structural axis at x = 540, which keeps
 * the final reveal centred. Module coordinates are top-left based.
 */

type Rect = { x: number; y: number; w: number; h: number };

type ModuleKind = "slab" | "panel";

type ModuleDef = {
  kind: ModuleKind;
  /** Depth in [0, 1]; 1 is nearest to the camera. */
  depth: number;
  /** Assembled position. */
  final: Rect;
  /** Position while it is still out of place. */
  parked: Rect;
  /** First frame it moves, or 0 for static modules. */
  start: number;
  /** Frame it lands; equal to `start` for static modules. */
  land: number;
};

const COMPOSED_EXTERIOR: ModuleDef[] = [
  {
    kind: "slab",
    depth: 0.82,
    final: { x: 400, y: 400, w: 280, h: 60 },
    parked: { x: 400, y: 400, w: 280, h: 60 },
    start: 0,
    land: 0,
  },
  {
    kind: "slab",
    depth: 0.86,
    final: { x: 400, y: 460, w: 55, h: 820 },
    parked: { x: 400, y: 460, w: 55, h: 820 },
    start: 0,
    land: 0,
  },
  {
    kind: "slab",
    depth: 0.86,
    final: { x: 625, y: 460, w: 55, h: 820 },
    parked: { x: 625, y: 460, w: 55, h: 820 },
    start: 0,
    land: 0,
  },
  {
    kind: "panel",
    depth: 0.68,
    final: { x: 400, y: 1420, w: 280, h: 180 },
    parked: { x: 400, y: 1420, w: 280, h: 180 },
    start: 0,
    land: 0,
  },
];

const INTERNAL_MODULES: ModuleDef[] = [
  // The chain reaction: three layers, then the pair that forms the axis slot.
  {
    kind: "slab",
    depth: 0.46,
    final: { x: 477, y: 460, w: 126, h: 180 },
    parked: { x: 270, y: 460, w: 126, h: 180 },
    start: 20,
    land: 90,
  },
  {
    kind: "slab",
    depth: 0.46,
    final: { x: 477, y: 640, w: 126, h: 180 },
    parked: { x: 270, y: 640, w: 126, h: 180 },
    start: 120,
    land: 200,
  },
  {
    kind: "slab",
    depth: 0.46,
    final: { x: 477, y: 820, w: 126, h: 180 },
    parked: { x: 270, y: 820, w: 126, h: 180 },
    start: 240,
    land: 330,
  },
  {
    kind: "slab",
    depth: 0.5,
    final: { x: 467, y: 1000, w: 68, h: 280 },
    parked: { x: 300, y: 1000, w: 68, h: 280 },
    start: 350,
    land: 470,
  },
  {
    kind: "slab",
    depth: 0.5,
    final: { x: 545, y: 1000, w: 68, h: 280 },
    parked: { x: 712, y: 1000, w: 68, h: 280 },
    start: 520,
    land: 640,
  },
  // The last interior rail, still parked while the layers below settle.
  {
    kind: "slab",
    depth: 0.74,
    final: { x: 625, y: 460, w: 55, h: 820 },
    parked: { x: 700, y: 460, w: 55, h: 820 },
    start: 690,
    land: 800,
  },
  // The base plates close the lower section during the reveal.
  {
    kind: "slab",
    depth: 0.52,
    final: { x: 414, y: 1440, w: 110, h: 140 },
    parked: { x: 290, y: 1440, w: 110, h: 140 },
    start: 830,
    land: 900,
  },
  {
    kind: "slab",
    depth: 0.52,
    final: { x: 556, y: 1440, w: 110, h: 140 },
    parked: { x: 680, y: 1440, w: 110, h: 140 },
    start: 920,
    land: 975,
  },
  // The final module: the only part still out of place when the film resolves.
  {
    kind: "slab",
    depth: 0.38,
    final: { x: 515, y: 1280, w: 50, h: 140 },
    parked: { x: 320, y: 1280, w: 50, h: 140 },
    start: 1020,
    land: 1060,
  },
];

const SEAM_X = 540;
const SEAM_TOP = 460;
const SEAM_BOTTOM = 1420;
const SEAM_DEPTH = 0.3;

/** Cell separators recessed into the internal channel. */
const GROOVES = [640, 820, 1000];

const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

/** Position of a module at the current frame, before the camera is applied. */
const modulePosition = (
  moduleDef: ModuleDef,
  frame: number,
): { x: number; y: number } => {
  const { final, parked, start, land } = moduleDef;
  if (start === land) {
    return { x: parked.x, y: parked.y };
  }
  const progress = interpolate(frame, [start, land], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: moveEasing,
  });
  return {
    x: lerp(parked.x, final.x, progress),
    y: lerp(parked.y, final.y, progress),
  };
};

/** Screen transform of a scene point, weighted by its depth. */
const screenTransform = (
  x: number,
  y: number,
  depth: number,
  camera: CameraPose,
): { transform: string; scale: number; x: number; y: number } => {
  const k = parallax(depth, PARALLAX);
  const scale = camera.scale * k;
  const sx = VIEW_CENTER_X + (x - camera.focusX) * scale;
  const sy = VIEW_CENTER_Y + (y - camera.focusY) * scale;
  return {
    transform: `translate(${sx.toFixed(3)} ${sy.toFixed(3)}) scale(${scale.toFixed(5)})`,
    scale,
    x: sx,
    y: sy,
  };
};

const ModuleBody: React.FC<{
  moduleDef: ModuleDef;
  frame: number;
  camera: CameraPose;
}> = ({ moduleDef, frame, camera }) => {
  const position = modulePosition(moduleDef, frame);
  const { w, h } = moduleDef.final;
  // Module coordinates are top-left based; the camera is applied to the centre.
  const centre = {
    x: position.x + w / 2,
    y: position.y + h / 2,
  };
  const { transform } = screenTransform(
    centre.x,
    centre.y,
    moduleDef.depth,
    camera,
  );
  return (
    <g transform={transform}>
      <ellipse
        cx={0}
        cy={h / 2 + 14}
        rx={w * 0.44}
        ry={11}
        fill="#000000"
        opacity={0.32}
        filter="url(#shadow)"
      />
      <rect
        x={-w / 2}
        y={-h / 2}
        width={w}
        height={h}
        fill={moduleDef.kind === "slab" ? "url(#slab)" : "url(#panel)"}
        stroke={DESIGN.border}
        strokeWidth={1}
      />
      <rect
        x={-w / 2 + 1.5}
        y={-h / 2 + 1.5}
        width={w - 3}
        height={Math.max(4, h * 0.34)}
        fill={DESIGN.graphiteLight}
        opacity={0.18}
      />
    </g>
  );
};

const GreenConnection: React.FC<{
  x: number;
  yTop: number;
  yBottom: number;
  from: number;
  frame: number;
  camera: CameraPose;
}> = ({ x, yTop, yBottom, from, frame, camera }) => {
  const opacity = interpolate(frame, [from, from + 12], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const top = screenTransform(x, yTop, SEAM_DEPTH, camera);
  const bottom = screenTransform(x, yBottom, SEAM_DEPTH, camera);
  return (
    <line
      x1={top.x}
      y1={top.y}
      x2={bottom.x}
      y2={bottom.y}
      stroke={DESIGN.accent}
      strokeWidth={3 * top.scale}
      opacity={opacity * 0.32}
    />
  );
};

export const Monolith: React.FC = () => {
  const frame = useCurrentFrame();
  const camera = useCamera();
  const seamTop = screenTransform(SEAM_X, SEAM_TOP, SEAM_DEPTH, camera);
  const seamBottom = screenTransform(SEAM_X, SEAM_BOTTOM, SEAM_DEPTH, camera);
  const spot = screenTransform(540, 1000, 0.1, camera);

  return (
    <svg
      width="100%"
      height="100%"
      viewBox="0 0 1080 1920"
      preserveAspectRatio="xMidYMid meet"
      style={{ position: "absolute", inset: 0, display: "block" }}
    >
      <defs>
        <linearGradient id="slab" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={DESIGN.graphiteLight} />
          <stop offset="0.55" stopColor={DESIGN.graphiteMid} />
          <stop offset="1" stopColor={DESIGN.graphiteDeep} />
        </linearGradient>
        <linearGradient id="panel" x1="0" y1="0" x2="0" y2="1">
          <stop offset="0" stopColor={DESIGN.graphiteMid} />
          <stop offset="1" stopColor={DESIGN.recessed} />
        </linearGradient>
        <filter id="shadow" x="-60%" y="-40%" width="220%" height="220%">
          <feGaussianBlur stdDeviation="14" />
        </filter>
        <radialGradient id="spot" cx="0.5" cy="0.5" r="0.55">
          <stop offset="0" stopColor="#FFFFFF" stopOpacity="0.09" />
          <stop offset="1" stopColor="#FFFFFF" stopOpacity="0" />
        </radialGradient>
      </defs>

      {/* Controlled spotlight over the structure, kept far below the palette. */}
      <ellipse
        cx={spot.x}
        cy={spot.y}
        rx={560 * spot.scale}
        ry={980 * spot.scale}
        fill="url(#spot)"
        opacity={0.09}
      />

      {/* Structural accent of the interrupted axis. */}
      <line
        x1={seamTop.x}
        y1={seamTop.y}
        x2={seamBottom.x}
        y2={seamBottom.y}
        stroke={DESIGN.accent}
        strokeWidth={3 * seamTop.scale}
        opacity={0.17}
      />

      {/* Composed exterior. */}
      {COMPOSED_EXTERIOR.map((moduleDef, index) => (
        <ModuleBody
          key={`exterior-${index}`}
          moduleDef={moduleDef}
          frame={frame}
          camera={camera}
        />
      ))}

      {/* Internal layers and their movement. */}
      {INTERNAL_MODULES.map((moduleDef) => (
        <ModuleBody
          key={`internal-${moduleDef.start}`}
          moduleDef={moduleDef}
          frame={frame}
          camera={camera}
        />
      ))}

      {/* Recessed separators between the internal layers. */}
      {GROOVES.map((y) => {
        const from = screenTransform(477, y, 0.42, camera);
        const to = screenTransform(603, y, 0.42, camera);
        return (
          <line
            key={`groove-${y}`}
            x1={from.x}
            y1={from.y}
            x2={to.x}
            y2={to.y}
            stroke="#0B0D0C"
            strokeWidth={Math.max(1, 2 * from.scale)}
            opacity={0.85}
          />
        );
      })}

      {/* Forest-green connections revealed after each contact. */}
      {GREEN_CONNECTIONS.map((connection) => (
        <GreenConnection
          key={connection.from}
          x={connection.x ?? SEAM_X}
          yTop={connection.yTop}
          yBottom={connection.yBottom}
          from={connection.from}
          frame={frame}
          camera={camera}
        />
      ))}
    </svg>
  );
};
