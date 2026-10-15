import {
  AbsoluteFill,
  Easing,
  Img,
  interpolate,
  staticFile,
  useCurrentFrame,
} from "remotion";
import { Mark } from "../components/Mark";
import { Fade, Reveal } from "../components/Text";
import { palette, ramp } from "../theme";

export const Scene3BrandTurn: React.FC = () => {
  const frame = useCurrentFrame();

  const t = ramp(frame, -6, 86, Easing.linear);
  const wireOpacity = interpolate(frame, [80, 94], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const logoOpacity = interpolate(frame, [80, 94], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const logoScale = interpolate(frame, [80, 112], [1.04, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.bezier(0.16, 1, 0.3, 1),
  });

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div
        style={{
          position: "absolute",
          left: 750,
          top: 218,
          width: 420,
          height: 420,
        }}
      >
        <Mark size={420} t={t} opacity={wireOpacity} style={{ left: 0, top: 0 }} />
        <Img
          src={staticFile("img/logo.png")}
          style={{
            position: "absolute",
            left: 0,
            top: 0,
            width: 420,
            height: 420,
            opacity: logoOpacity,
            scale: `${logoScale}`,
          }}
        />
      </div>

      <div
        style={{
          position: "absolute",
          left: 0,
          top: 694,
          width: 1920,
          textAlign: "center",
        }}
      >
        <Reveal start={90} duration={16}>
          <div
            style={{
              fontFamily: "Inter, sans-serif",
              fontWeight: 600,
              fontSize: 76,
              letterSpacing: "0.16em",
              paddingLeft: "12px",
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
          top: 826,
          width: 1920,
          textAlign: "center",
        }}
      >
        <Fade start={94} duration={16}>
          <div
            style={{
              fontFamily: "Inter, sans-serif",
              fontWeight: 500,
              fontSize: 56,
              color: palette.textSecondary,
            }}
          >
            A control plane between you and your agents.
          </div>
        </Fade>
      </div>
    </AbsoluteFill>
  );
};
