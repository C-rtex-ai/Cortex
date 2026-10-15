import { AbsoluteFill, useCurrentFrame } from "remotion";
import { MARGIN, hairline, kicker, palette, vfonts } from "../theme";

// R2 · THE FRICTION (0-150f)
// Flat square-corner blocks in mismatched lanes, jittering at competing
// rhythms around a trapped statement. Mid-scene hard column swap, then freeze.
// No rounded panels, no glow, no converging lines, no green.
type Block = {
  lane: 0 | 1 | 2;
  y: number;
  h: number;
  title: string;
  lines: string[];
};

const LANES = [64, 376, 752];
const WIDTHS = [288, 352, 264];

const BLOCKS: Block[] = [
  { lane: 0, y: 520, h: 170, title: "ctx: auth-service", lines: ["12 files pinned"] },
  { lane: 0, y: 730, h: 250, title: "$ tail -f", lines: ["polling… 412ms", "polling… 418ms"] },
  { lane: 0, y: 1020, h: 150, title: "tab #7", lines: ["where was i?"] },
  { lane: 1, y: 580, h: 190, title: "⟳ polling…", lines: ["agent idle?", "no — silent"] },
  { lane: 1, y: 810, h: 290, title: "stale diff", lines: ["+14 / −3", "against old main"] },
  { lane: 1, y: 1140, h: 160, title: "queue: 3 waiting", lines: ["you are the router"] },
  { lane: 2, y: 550, h: 240, title: "msgs (3)", lines: ["ping?", "status?", "bump"] },
  { lane: 2, y: 830, h: 190, title: "draft: reply…", lines: ["unsent 40 min"] },
  { lane: 2, y: 1060, h: 210, title: "build ✕ 1", lines: ["wrong terminal"] },
];

const BOTTOM: Block[] = [
  { lane: 0, y: 1690, h: 130, title: "notes.txt", lines: ["todo: sync all"] },
  { lane: 1, y: 1690, h: 130, title: "tab #12", lines: ["also polling"] },
  { lane: 2, y: 1690, h: 130, title: "me", lines: ["alt-tab alt-tab"] },
];

const hash01 = (k: number): number => ((Math.imul(k, 2654435761) >>> 0) % 1000) / 1000;

export const R2Friction: React.FC = () => {
  const frame = useCurrentFrame();
  const frozen = frame >= 130;
  const ff = frozen ? 130 : frame;
  const swapped = frame >= 75;

  const jitter = (period: number, amp: number, seed: number): number => {
    const k = Math.floor(ff / period) + seed;
    return (hash01(k) * 2 - 1) * amp;
  };

  const laneX = (lane: 0 | 1 | 2): number => {
    if (!swapped) return LANES[lane];
    if (lane === 1) return LANES[2];
    if (lane === 2) return LANES[1];
    return LANES[0];
  };

  const renderBlock = (b: Block, seed: number) => (
    <div
      key={`${b.title}-${b.y}`}
      style={{
        position: "absolute",
        left: laneX(b.lane) + jitter(6 + b.lane * 2, 14, seed),
        top: b.y + jitter(9 - b.lane, 10, seed + 50),
        width: WIDTHS[b.lane],
        height: b.h,
        backgroundColor: palette.surface,
        border: `1px solid ${palette.border}`,
        borderRadius: 0,
        padding: "18px 20px",
        boxSizing: "border-box",
      }}
    >
      <div
        style={{
          fontFamily: vfonts.mono,
          fontSize: 25,
          fontWeight: 500,
          letterSpacing: "0.06em",
          color: palette.text,
          marginBottom: 12,
        }}
      >
        {b.title}
      </div>
      {b.lines.map((l) => (
        <div
          key={l}
          style={{
            fontFamily: vfonts.mono,
            fontSize: 23,
            color: palette.textSecondary,
            lineHeight: 1.5,
          }}
        >
          {l}
        </div>
      ))}
    </div>
  );

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>9 WINDOWS OPEN. 0 SHARED STATE.</div>
      </div>
      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 210, width: 952 }} />

      {BLOCKS.map((b, i) => renderBlock(b, i * 7 + 1))}

      {/* trapped statement */}
      <div
        style={{
          position: "absolute",
          left: MARGIN - 16,
          top: 1370,
          width: 984,
          border: `1px solid ${palette.border}`,
          padding: "30px 32px 34px 32px",
          backgroundColor: palette.bg,
        }}
      >
        <div
          style={{
            fontFamily: vfonts.grotesk,
            fontWeight: 700,
            fontSize: 78,
            lineHeight: 1.05,
            color: palette.text,
          }}
        >
          MORE TOOLS.
        </div>
        <div
          style={{
            fontFamily: vfonts.grotesk,
            fontWeight: 700,
            fontSize: 54,
            lineHeight: 1.1,
            color: palette.textSecondary,
          }}
        >
          MORE CONTEXT SWITCHING.
        </div>
      </div>

      {BOTTOM.map((b, i) => renderBlock(b, 200 + i * 7))}
    </AbsoluteFill>
  );
};
