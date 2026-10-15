import {
  AbsoluteFill,
  Img,
  interpolate,
  staticFile,
  useCurrentFrame,
} from "remotion";
import { Fade, Reveal } from "../components/Text";
import { palette } from "../theme";

export const Scene7Endcard: React.FC = () => {
  const frame = useCurrentFrame();

  const logoOpacity = interpolate(frame, [-10, 10], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const logoScale = interpolate(frame, [-10, 20], [1.1, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: (t: number) => 1 - Math.pow(1 - t, 4),
  });

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <Img
        src={staticFile("img/logo.png")}
        style={{
          position: "absolute",
          left: 860,
          top: 248,
          width: 200,
          height: 200,
          opacity: logoOpacity,
          scale: `${logoScale}`,
        }}
      />

      <div
        style={{
          position: "absolute",
          left: 0,
          top: 502,
          width: 1920,
          textAlign: "center",
        }}
      >
        <Reveal start={12} duration={18}>
          <div
            style={{
              fontFamily: "Inter, sans-serif",
              fontWeight: 600,
              fontSize: 68,
              letterSpacing: "0.16em",
              paddingLeft: "11px",
              color: palette.text,
            }}
          >
            CORTEX
          </div>
        </Reveal>
      </div>

      <div
        style={{
          position: "absolute",
          left: 0,
          top: 630,
          width: 1920,
          textAlign: "center",
        }}
      >
        <Fade start={30} duration={18}>
          <div
            style={{
              fontFamily: "Inter, sans-serif",
              fontWeight: 500,
              fontSize: 54,
              color: palette.text,
            }}
          >
            Intelligence, orchestrated.
          </div>
        </Fade>
      </div>

      <div
        style={{
          position: "absolute",
          left: 0,
          top: 748,
          width: 1920,
          textAlign: "center",
        }}
      >
        <Fade start={46} duration={18}>
          <div
            style={{
              fontFamily: "'JetBrains Mono', monospace",
              fontWeight: 500,
              fontSize: 34,
              letterSpacing: "0.16em",
              paddingLeft: "5px",
              color: palette.healthy,
            }}
          >
            FOLLOW CORTEX AS IT DEVELOPS
          </div>
        </Fade>
      </div>
    </AbsoluteFill>
  );
};
