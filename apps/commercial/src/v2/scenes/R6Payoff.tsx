import { AbsoluteFill, interpolate, useCurrentFrame } from "remotion";
import { MARGIN, easeRef, hairline, kicker, palette, vfonts } from "../theme";

// R6 · THE PAYOFF (0-150f)
// Bottom-anchored stack over generous negative space. One smooth settle on
// entry, then static. Green reserved for the final word.
export const R6Payoff: React.FC = () => {
  const frame = useCurrentFrame();
  const settle = interpolate(frame, [0, 20], [48, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: easeRef,
  });
  const opacity = interpolate(frame, [0, 8], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>CORTEX / 003 — RESOLUTION</div>
      </div>
      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 210, width: 952 }} />

      <div
        style={{
          position: "absolute",
          left: MARGIN,
          right: MARGIN,
          top: 1080 + settle,
          opacity,
        }}
      >
        <div style={{ ...hairline, width: "100%", marginBottom: 44 }} />
        <div
          style={{
            fontFamily: vfonts.display,
            fontSize: 76,
            lineHeight: 1.14,
            color: palette.text,
          }}
        >
          MULTIPLE AGENTS.
          <br />
          ONE ORCHESTRATED
          <br />
          <span style={{ color: palette.healthy }}>WORKFLOW.</span>
        </div>
        <div style={{ ...hairline, width: "100%", marginTop: 44 }} />
        <div
          style={{
            marginTop: 30,
            fontFamily: vfonts.mono,
            fontSize: 26,
            letterSpacing: "0.2em",
            color: palette.textSecondary,
          }}
        >
          LESS COORDINATION OVERHEAD. MORE FOCUS.
        </div>
      </div>
    </AbsoluteFill>
  );
};
