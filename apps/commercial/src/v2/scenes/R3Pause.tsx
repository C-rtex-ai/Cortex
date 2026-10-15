import { AbsoluteFill } from "remotion";
import { MARGIN, hairline, kicker, palette, vfonts } from "../theme";

// R3 · THE PAUSE (0-90f)
// Total stillness. One statement, one rule, nothing moves.
// (Audio drops to near-silence in parallel.)
export const R3Pause: React.FC = () => {
  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: MARGIN, top: 148 }}>
        <div style={kicker}>— PAUSE —</div>
      </div>
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: 780,
          fontFamily: vfonts.display,
          fontSize: 88,
          lineHeight: 1.12,
          color: palette.text,
        }}
      >
        THE PROBLEM
        <br />
        ISN&rsquo;T MORE
        <br />
        INTELLIGENCE.
      </div>
      <div style={{ ...hairline, position: "absolute", left: MARGIN, top: 1240, width: 300 }} />
    </AbsoluteFill>
  );
};
