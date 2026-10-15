import { AbsoluteFill, interpolate, useCurrentFrame } from "remotion";
import { Mark } from "../components/Mark";
import { Reveal, headline } from "../components/Text";
import { ease, palette, ramp } from "../theme";

export const Scene6Statement: React.FC = () => {
  const frame = useCurrentFrame();

  const markScale = interpolate(frame, [0, 135], [1, 1.07], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const markOpacity =
    interpolate(frame, [0, 26], [0, 0.1], {
      extrapolateLeft: "clamp",
      extrapolateRight: "clamp",
    }) *
    interpolate(frame, [118, 136], [1, 0], {
      extrapolateLeft: "clamp",
      extrapolateRight: "clamp",
    });
  const textOpacity = 1 - ramp(frame, 110, 126, ease.drift);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg, overflow: "hidden" }}>
      <div
        style={{
          position: "absolute",
          left: 160,
          top: -260,
          width: 1600,
          height: 1600,
          scale: `${markScale}`,
          transformOrigin: "50% 50%",
        }}
      >
        <Mark
          size={1600}
          t={1}
          color={palette.text}
          spokeColor={palette.text}
          strokeWidth={5}
          opacity={markOpacity}
          style={{ left: 0, top: 0 }}
        />
      </div>

      <div
        style={{
          position: "absolute",
          left: 150,
          top: 398,
          width: 1620,
          textAlign: "center",
          opacity: textOpacity,
        }}
      >
        <Reveal start={2}>
          <div style={{ ...headline, fontSize: 130 }}>Cortex manages agents,</div>
        </Reveal>
        <Reveal start={18}>
          <div
            style={{ ...headline, fontSize: 130, color: palette.textSecondary }}
          >
            not terminals.
          </div>
        </Reveal>
      </div>
    </AbsoluteFill>
  );
};
