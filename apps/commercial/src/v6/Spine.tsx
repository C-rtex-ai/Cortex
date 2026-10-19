import React from "react";
import { ease, mix, palette, ramp } from "./theme";
import { T } from "./timeline";
import { CHIP, RULE, SPINE, type Pt } from "./layout";

/**
 * The trunk leaves the bottom edge of the mission plate.
 *
 * That edge moves: the plate rises from the rule at y=900 to its resting place
 * at y=300. Anchoring the trunk to its final y instead would leave the line
 * hanging in the air above the plate for the whole ascent, so the plate's own
 * geometry is recomputed here from the same ramp MissionPlate uses.
 */
const plateBottom = (frame: number) => {
  const rise = ramp(frame, T.chipRise[0], T.chipRise[1], ease.move);
  return mix(RULE.y - 46, CHIP.y, rise) + mix(CHIP.commandH, CHIP.h, rise);
};

/** How far below the plate's bottom edge the branch turns onto the rail. */
const trunkDrop = SPINE.trunkBottom - SPINE.trunkTop;

/**
 * The turn rides with the plate rather than sitting at a fixed y.
 *
 * It has to: while the plate is still ascending the turn is *below* the plate,
 * so a fixed `trunkBottom` would make the trunk run back upwards through the
 * command text. Anchored 64 px under the plate the segment always leaves the
 * block travelling down, and once the plate settles the numbers are exactly the
 * ones they were before — 356 + 64 = 420.
 */
const trunkRail = (top: number): Pt[] => [
  { x: SPINE.railX + 420, y: top },
  { x: SPINE.railX + 420, y: top + trunkDrop },
  { x: SPINE.railX, y: top + trunkDrop },
  { x: SPINE.railX, y: SPINE.railBottom },
];

const stub = (i: number): Pt[] => [
  { x: SPINE.railX, y: SPINE.stubY[i] },
  { x: SPINE.stubX, y: SPINE.stubY[i] },
];

const length = (pts: Pt[]): number => {
  let len = 0;
  for (let i = 1; i < pts.length; i++) len += Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
  return len;
};

const pointAt = (pts: Pt[], t: number): Pt => {
  const total = length(pts);
  let d = Math.max(0, Math.min(1, t)) * total;
  for (let i = 1; i < pts.length; i++) {
    const seg = Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
    if (d <= seg || i === pts.length - 1) {
      const k = seg === 0 ? 0 : d / seg;
      return { x: pts[i - 1].x + (pts[i].x - pts[i - 1].x) * k, y: pts[i - 1].y + (pts[i].y - pts[i - 1].y) * k };
    }
    d -= seg;
  }
  return pts[pts.length - 1];
};

/**
 * The coordination spine.
 *
 * One trunk leaves the CORTEX plate, one rail runs down the left gutter, and
 * three stubs feed the panels. A single rail rather than a mesh: it reads as
 * distribution and coordination, not as a decorative network diagram. During
 * the coordination beat, energy leaves the CORTEX node and travels out each
 * stub in turn, which is what makes the connection legible.
 */
export const Spine: React.FC<{ frame: number }> = ({ frame }) => {
  const rail = trunkRail(plateBottom(frame));
  const draw = ramp(frame, T.trunkDraw[0], T.railDraw[1], ease.move);
  const total = length(rail);
  const retract = ramp(frame, 450, 466);

  const dots = T.flow.map((f, i) => {
    const t = ramp(frame, f[0], f[1], ease.move);
    const path = [...rail.slice(0, 3), { x: SPINE.railX, y: SPINE.stubY[i] }, { x: SPINE.stubX, y: SPINE.stubY[i] }];
    return { t, at: pointAt(path, t), i };
  });

  return (
    <svg
      width={1080}
      height={1920}
      viewBox="0 0 1080 1920"
      style={{ position: "absolute", left: 0, top: 0, zIndex: 6, opacity: 1 - retract }}
    >
      <polyline
        points={rail.map((p) => `${p.x},${p.y}`).join(" ")}
        fill="none"
        stroke={palette.forest}
        strokeWidth={2}
        strokeDasharray={`${total} ${total}`}
        strokeDashoffset={total * (1 - draw)}
      />
      {SPINE.stubY.map((y, i) => {
        const t = ramp(frame, T.stubDraw[i][0], T.stubDraw[i][1], ease.arrive);
        const pts = stub(i);
        const len = length(pts);
        const pulse =
          frame >= T.panelIn[i] && frame < T.panelIn[i] + 10
            ? 1 - ramp(frame, T.panelIn[i], T.panelIn[i] + 10)
            : 0;
        return (
          <g key={y}>
            <line
              x1={pts[0].x}
              y1={pts[0].y}
              x2={pts[0].x + (pts[1].x - pts[0].x) * t}
              y2={pts[1].y}
              stroke={palette.forest}
              strokeWidth={2}
              strokeDasharray={`${len} ${len}`}
              strokeDashoffset={len * (1 - t)}
            />
            {/* the junction node lights up as its panel lands */}
            <rect
              x={pts[0].x - 5}
              y={pts[0].y - 5}
              width={10}
              height={10}
              fill={pulse > 0.05 ? palette.lightGreen : palette.forest}
              opacity={t > 0.02 ? 1 : 0}
            />
          </g>
        );
      })}
      {dots.map((d) =>
        d.t > 0 && d.t < 1 ? (
          <rect
            key={d.i}
            x={d.at.x - 6}
            y={d.at.y - 6}
            width={12}
            height={12}
            fill={palette.lightGreen}
            opacity={Math.sin(Math.PI * d.t)}
          />
        ) : null,
      )}
    </svg>
  );
};
