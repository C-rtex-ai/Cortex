import { AbsoluteFill, interpolateColors, useCurrentFrame } from "remotion";
import { Reveal, headline } from "../components/Text";
import { ease, palette, ramp } from "../theme";

const LINES = [
  {
    d: "M150,660 H1060 C1300,660 1240,780 1420,780",
    label: "CLAUDE CODE",
    y: 660,
    start: 6,
  },
  {
    d: "M150,780 H1420",
    label: "CODEX",
    y: 780,
    start: 14,
  },
  {
    d: "M150,900 H1060 C1300,900 1240,780 1420,780",
    label: "OPENCODE",
    y: 900,
    start: 22,
  },
];

export const Scene5Converge: React.FC = () => {
  const frame = useCurrentFrame();

  const merged = ramp(frame, 74, 102, ease.drift);
  const hub = ramp(frame, 64, 82);
  const endDot = ramp(frame, 100, 114);
  const mergedColor = interpolateColors(
    ramp(frame, 78, 104),
    [0, 1],
    [palette.textSecondary, palette.healthy],
  );

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: 150, top: 168 }}>
        <Reveal start={2}>
          <div style={{ ...headline, fontSize: 130 }}>Output and state,</div>
        </Reveal>
        <Reveal start={16}>
          <div style={{ ...headline, fontSize: 130 }}>in one place.</div>
        </Reveal>
      </div>

      <svg
        width={1920}
        height={1080}
        viewBox="0 0 1920 1080"
        style={{ position: "absolute", left: 0, top: 0 }}
      >
        {LINES.map((line) => {
          const draw = ramp(frame, line.start, line.start + 42, ease.drift);
          return (
            <path
              key={line.label}
              d={line.d}
              fill="none"
              stroke={palette.textSecondary}
              strokeOpacity={0.5}
              strokeWidth={3}
              pathLength={1}
              strokeDasharray={1}
              strokeDashoffset={1 - draw}
            />
          );
        })}
        <path
          d="M1420,780 H1770"
          fill="none"
          stroke={mergedColor}
          strokeWidth={4}
          pathLength={1}
          strokeDasharray={1}
          strokeDashoffset={1 - merged}
        />
        <circle
          cx={1420}
          cy={780}
          r={46}
          fill={palette.bg}
          stroke={palette.healthy}
          strokeWidth={8}
          opacity={hub}
        />
        <circle cx={1420} cy={780} r={16} fill={palette.healthy} opacity={hub} />
        <circle cx={1770} cy={780} r={12} fill={palette.healthy} opacity={endDot} />
      </svg>

      {LINES.map((line) => (
        <div
          key={line.label}
          style={{
            position: "absolute",
            left: 150,
            top: line.y - 74,
            fontFamily: "'JetBrains Mono', monospace",
            fontWeight: 500,
            fontSize: 30,
            letterSpacing: "0.14em",
            color: palette.textSecondary,
            opacity: ramp(frame, line.start, line.start + 16),
          }}
        >
          {line.label}
        </div>
      ))}
    </AbsoluteFill>
  );
};
