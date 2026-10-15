import { AbsoluteFill, useCurrentFrame } from "remotion";
import { MARGIN, hairline, kicker, palette, vfonts, wipe } from "../theme";

// R1 · THE CONTRADICTION (0-90f)
// Oversized cropped display type + sharp horizontal reveal, then a hard cut
// to a boxed-in, compressed second statement. No cursor, no fade, no logo.
export const R1Contradiction: React.FC = () => {
  const frame = useCurrentFrame();
  const partB = frame >= 45;

  if (partB) {
    const w = wipe(frame, 45, 7);
    return (
      <AbsoluteFill style={{ backgroundColor: palette.bg }}>
        <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
          <div style={kicker}>CORTEX — FIELD NOTE 001</div>
        </div>
        <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 210, width: 952 }} />
        <div
          style={{
            position: "absolute",
            left: MARGIN,
            top: 640,
            width: 640,
            border: `1px solid ${palette.border}`,
            backgroundColor: palette.surface,
            padding: "40px 36px 44px 36px",
            clipPath: `inset(0 0 ${(1 - w) * 100}% 0)`,
          }}
        >
          <div
            style={{
              fontFamily: vfonts.mono,
              fontSize: 26,
              letterSpacing: "0.2em",
              color: palette.textSecondary,
              marginBottom: 28,
            }}
          >
            ↳ CONSTRAINED VIEW
          </div>
          <div
            style={{
              fontFamily: vfonts.grotesk,
              fontWeight: 700,
              fontSize: 82,
              lineHeight: 1.08,
              color: palette.text,
              transform: "scaleX(0.9)",
              transformOrigin: "left top",
              width: "111%",
            }}
          >
            YOUR
            <br />
            WORKFLOW
            <br />
            DIDN&rsquo;T.
          </div>
        </div>
        <div
          style={{
            position: "absolute",
            left: MARGIN,
            top: 1420,
            fontFamily: vfonts.mono,
            fontSize: 26,
            letterSpacing: "0.2em",
            color: palette.textSecondary,
          }}
        >
          CAPABILITY ↑&nbsp;&nbsp;&nbsp;COORDINATION →
        </div>
      </AbsoluteFill>
    );
  }

  const w = wipe(frame, 4, 13);
  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>CORTEX — FIELD NOTE 001</div>
      </div>
      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 210, width: 952 }} />
      <div
        style={{
          position: "absolute",
          left: 56,
          top: 560,
          width: 1500,
          clipPath: `inset(0 ${(1 - w) * 100}% 0 0)`,
        }}
      >
        <div
          style={{
            fontFamily: vfonts.display,
            fontSize: 212,
            lineHeight: 0.98,
            color: palette.text,
            whiteSpace: "nowrap",
          }}
        >
          AI GOT
          <br />
          SMARTER.
        </div>
      </div>
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 1420,
          fontFamily: vfonts.mono,
          fontSize: 26,
          letterSpacing: "0.2em",
          color: palette.textSecondary,
        }}
      >
        MODELS: BETTER EVERY MONTH
      </div>
    </AbsoluteFill>
  );
};
