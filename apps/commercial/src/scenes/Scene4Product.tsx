import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { Reveal, eyebrow, headline } from "../components/Text";
import { ease, palette, ramp } from "../theme";

export const Scene4Product: React.FC = () => {
  const frame = useCurrentFrame();

  const enter = ramp(frame, -6, 14, ease.arrive);
  const push = ramp(frame, 112, 166, ease.push);
  const textOpacity = 1 - ramp(frame, 108, 130, ease.drift);
  const scale = 1 + 0.35 * push;
  const tx = -330 * push;
  const ty = -95 * push + (1 - enter) * 24;

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div
        style={{
          position: "absolute",
          left: 150,
          top: 110,
          opacity: textOpacity,
        }}
      >
        <Reveal start={4}>
          <div style={{ ...headline, fontSize: 128 }}>One interface.</div>
        </Reveal>
        <Reveal start={18}>
          <div style={{ ...headline, fontSize: 128 }}>
            Multiple AI agents.
          </div>
        </Reveal>
      </div>

      <div
        style={{
          position: "absolute",
          left: 150,
          top: 878,
          opacity: textOpacity,
        }}
      >
        <Reveal start={40} duration={20}>
          <div style={{ ...eyebrow, fontSize: 28 }}>
            START · STOP · RESTART · INSTRUCT
          </div>
        </Reveal>
      </div>

      <div
        style={{
          position: "absolute",
          left: 950,
          top: 430,
          width: 864,
          height: 540,
          overflow: "hidden",
          boxSizing: "border-box",
          border: `1px solid ${palette.border}`,
          borderRadius: 8,
          backgroundColor: palette.surface,
          boxShadow: "0 30px 90px rgba(0, 0, 0, 0.45)",
          opacity: enter,
          transform: `translate(${tx}px, ${ty}px) scale(${scale})`,
          transformOrigin: "50% 50%",
        }}
      >
        <Img
          src={staticFile("img/screen-agents.png")}
          style={{
            width: "100%",
            height: "100%",
            objectFit: "cover",
            display: "block",
            scale: 1.011,
            backgroundColor: "rgba(234, 13, 13, 0)"
          }}
        />
      </div>
    </AbsoluteFill>
  );
};
