import type { CSSProperties } from "react";
import { interpolate } from "remotion";
import { ease, palette } from "../theme";

const HUB = { x: 512, y: 545.2 };

const NODES = [
  { x: 511.7, y: 174.1, r: 105 },
  { x: 863.3, y: 488.3, r: 100 },
  { x: 722.3, y: 840.7, r: 99 },
  { x: 301.0, y: 840.5, r: 99 },
  { x: 160.5, y: 488.2, r: 100 },
];

const SPREAD = 2.5;

type MarkProps = {
  size: number;
  t: number;
  color?: string;
  spokeColor?: string;
  strokeWidth?: number;
  opacity?: number;
  style?: CSSProperties;
};

export const Mark: React.FC<MarkProps> = ({
  size,
  t,
  color = palette.healthy,
  spokeColor = palette.border,
  strokeWidth = 7,
  opacity = 1,
  style,
}) => {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 1024 1024"
      style={{ position: "absolute", overflow: "visible", opacity, ...style }}
    >
      {NODES.map((node, index) => {
        const start = index * 0.1;
        const nodeProgress = interpolate(t, [start, start + 0.5], [0, 1], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
          easing: ease.arrive,
        });
        const spokeProgress = interpolate(
          t,
          [start + 0.22, start + 0.62],
          [0, 1],
          {
            extrapolateLeft: "clamp",
            extrapolateRight: "clamp",
          },
        );

        const scatteredX = HUB.x + (node.x - HUB.x) * SPREAD;
        const scatteredY = HUB.y + (node.y - HUB.y) * SPREAD;
        const x = interpolate(nodeProgress, [0, 1], [scatteredX, node.x]);
        const y = interpolate(nodeProgress, [0, 1], [scatteredY, node.y]);
        const r = interpolate(nodeProgress, [0, 1], [node.r * 0.35, node.r]);

        const dx = x - HUB.x;
        const dy = y - HUB.y;
        const distance = Math.hypot(dx, dy) || 1;
        const startX = HUB.x + (dx / distance) * 130;
        const startY = HUB.y + (dy / distance) * 130;
        const length = Math.max(distance - 130, 1);

        return (
          <g key={index}>
            <line
              x1={startX}
              y1={startY}
              x2={x}
              y2={y}
              stroke={spokeColor}
              strokeWidth={14}
              strokeLinecap="round"
              strokeDasharray={length}
              strokeDashoffset={length * (1 - spokeProgress)}
              opacity={spokeProgress}
            />
            <circle
              cx={x}
              cy={y}
              r={r}
              fill="none"
              stroke={color}
              strokeWidth={strokeWidth}
              opacity={nodeProgress}
            />
          </g>
        );
      })}
      <circle
        cx={HUB.x}
        cy={HUB.y}
        r={118.5}
        fill="none"
        stroke={color}
        strokeWidth={23}
        opacity={interpolate(t, [0, 0.22], [0, 1], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        })}
      />
    </svg>
  );
};
