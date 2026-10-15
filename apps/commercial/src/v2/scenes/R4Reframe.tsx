import { AbsoluteFill, useCurrentFrame } from "remotion";
import { MARGIN, at, hairline, kicker, palette, vfonts, wipe } from "../theme";

// R4 · THE REFRAME (0-120f)
// Editorial grid draws itself; blocks snap (hard appear, staggered) into
// intentional cells. Green appears for the first time, on one word.
const COLS = [64, 224, 384, 544, 704, 864, 1016];

const CELLS = [
  { c0: 0, c1: 2, top: 1080, h: 200, label: "agent-01", sub: "build", start: 34 },
  { c0: 2, c1: 4, top: 1080, h: 200, label: "agent-02", sub: "review", start: 46 },
  { c0: 4, c1: 6, top: 1080, h: 200, label: "agent-03", sub: "migrate", start: 58 },
  { c0: 1, c1: 5, top: 1320, h: 190, label: "you", sub: "decide", start: 70, accent: true },
];

export const R4Reframe: React.FC = () => {
  const frame = useCurrentFrame();

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      {/* grid hairlines draw top→bottom, staggered */}
      {COLS.map((x, i) => {
        const p = wipe(frame, 2 + i * 4, 12);
        return (
          <div
            key={x}
            style={{
              position: "absolute",
              left: x,
              top: 0,
              width: 1,
              height: 1920 * p,
              backgroundColor: palette.border,
              opacity: 0.8,
            }}
          />
        );
      })}

      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>REFRAME — 002</div>
      </div>

      {at(frame, 10) && (
        <div
          style={{
            position: "absolute",
            left: MARGIN,
            top: 300,
            clipPath: `inset(0 0 ${(1 - wipe(frame, 10, 7)) * 100}% 0)`,
          }}
        >
          <div
            style={{
              fontFamily: vfonts.grotesk,
              fontWeight: 700,
              fontSize: 84,
              color: palette.text,
            }}
          >
            IT&rsquo;S HOW YOU
          </div>
          <div
            style={{
              fontFamily: vfonts.display,
              fontSize: 118,
              lineHeight: 1.02,
              color: palette.healthy,
            }}
          >
            COORDINATE
          </div>
          <div
            style={{
              fontFamily: vfonts.display,
              fontSize: 118,
              lineHeight: 1.02,
              color: palette.text,
            }}
          >
            IT.
          </div>
        </div>
      )}

      {CELLS.map((cell) =>
        at(frame, cell.start) ? (
          <div
            key={cell.label}
            style={{
              position: "absolute",
              left: COLS[cell.c0] + 12,
              width: COLS[cell.c1] - COLS[cell.c0] - 24,
              top: cell.top,
              height: cell.h,
              backgroundColor: palette.surface,
              border: `1px solid ${palette.border}`,
              borderLeft: cell.accent
                ? `6px solid ${palette.healthy}`
                : `1px solid ${palette.border}`,
              borderRadius: 0,
              padding: "24px 24px",
              boxSizing: "border-box",
            }}
          >
            <div
              style={{
                fontFamily: vfonts.mono,
                fontSize: 30,
                fontWeight: 500,
                color: palette.text,
              }}
            >
              {cell.label}
            </div>
            <div
              style={{
                fontFamily: vfonts.mono,
                fontSize: 26,
                color: palette.textSecondary,
                marginTop: 10,
              }}
            >
              → {cell.sub}
            </div>
          </div>
        ) : null,
      )}

      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 1590, width: 952 }} />
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 1624,
          fontFamily: vfonts.mono,
          fontSize: 26,
          letterSpacing: "0.2em",
          color: palette.textSecondary,
        }}
      >
        FRAGMENTS → POSITIONS
      </div>
    </AbsoluteFill>
  );
};
