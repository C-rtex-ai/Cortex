import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { MARGIN, hairline, kicker, palette, vfonts, wipe } from "../theme";

// R7 · THE BRAND (0-120f)
// Bold editorial endcard: left-aligned stack, hard cut in, static hold.
// No scaling logo, no void, no particles.
export const R7Brand: React.FC = () => {
  const frame = useCurrentFrame();
  const w = wipe(frame, 0, 8);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <Img
        src={staticFile("img/logo.png")}
        style={{
          position: "absolute",
          left: MARGIN,
          top: 220,
          width: 120,
          height: 120,
        }}
      />
      <div
        style={{
          position: "absolute",
          left: MARGIN - 8,
          top: 400,
          clipPath: `inset(0 ${(1 - w) * 100}% 0 0)`,
        }}
      >
        <div
          style={{
            fontFamily: vfonts.display,
            fontSize: 132,
            lineHeight: 1,
            color: palette.text,
            whiteSpace: "nowrap",
          }}
        >
          CORTEX AI
        </div>
      </div>

      <div style={{ position: "absolute", left: MARGIN, right: MARGIN, top: 1290 }}>
        <div style={{ ...hairline, width: "100%" }} />
        <div
          style={{
            marginTop: 44,
            fontFamily: vfonts.grotesk,
            fontWeight: 700,
            fontSize: 74,
            color: palette.text,
          }}
        >
          NOT ANOTHER AI<span style={{ color: palette.healthy }}>.</span>
        </div>
        <div
          style={{
            marginTop: 26,
            fontFamily: vfonts.mono,
            fontSize: 30,
            letterSpacing: "0.22em",
            color: palette.textSecondary,
          }}
        >
          INTELLIGENCE, ORCHESTRATED.
        </div>
        <div style={{ marginTop: 60 }}>
          <div style={{ ...kicker, fontSize: 24 }}>FOLLOW THE BUILD — NO HYPE, JUST SHIPPING</div>
        </div>
      </div>
    </AbsoluteFill>
  );
};
