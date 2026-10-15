import { AbsoluteFill, interpolate, useCurrentFrame } from "remotion";
import { Panel } from "../components/Panel";
import { Reveal, headline, support } from "../components/Text";
import { ease, palette, ramp } from "../theme";

const WINDOWS = [
  { x: 205, y: 500, w: 430, h: 250, label: "CLAUDE CODE", dx: -6, dy: 16, start: 0 },
  { x: 640, y: 546, w: 460, h: 268, label: "CODEX", dx: 28, dy: -18, start: 0 },
  { x: 1170, y: 494, w: 440, h: 258, label: "OPENCODE", dx: -22, dy: 30, start: 0 },
  { x: 380, y: 826, w: 440, h: 220, label: "CODEX", dx: 36, dy: -22, start: 22 },
  { x: 890, y: 826, w: 450, h: 220, label: "CLAUDE CODE", dx: -28, dy: -26, start: 36 },
  { x: 1414, y: 780, w: 456, h: 236, label: "OPENCODE", dx: 12, dy: 10, start: 50 },
];

export const Scene2Fragmentation: React.FC = () => {
  const frame = useCurrentFrame();

  const headlineOpacity = interpolate(frame, [55, 68], [1, 0], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  });
  const supportOpacity =
    interpolate(frame, [68, 82], [0, 1], {
      extrapolateLeft: "clamp",
      extrapolateRight: "clamp",
    }) *
    interpolate(frame, [90, 102], [1, 0], {
      extrapolateLeft: "clamp",
      extrapolateRight: "clamp",
    });

  const drift = ramp(frame, 0, 105, ease.drift);
  const collapse = ramp(frame, 84, 105, ease.tension);
  const scale = interpolate(frame, [0, 105], [1, 1.04], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
  }) * (1 + 0.12 * collapse);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: 150, top: 110, width: 1620 }}>
        <div style={{ opacity: headlineOpacity }}>
          <Reveal start={5}>
            <div style={{ ...headline, fontSize: 100 }}>
              Several agents means managing
            </div>
          </Reveal>
          <Reveal start={19}>
            <div style={{ ...headline, fontSize: 100 }}>
              several of everything.
            </div>
          </Reveal>
        </div>
        <div
          style={{
            position: "absolute",
            left: 0,
            top: 0,
            width: 1620,
            opacity: supportOpacity,
          }}
        >
          <Reveal start={68}>
            <div style={{ ...support, fontSize: 62 }}>One window per agent.</div>
          </Reveal>
          <Reveal start={78}>
            <div style={{ ...support, fontSize: 62 }}>
              You are the switchboard.
            </div>
          </Reveal>
        </div>
      </div>

      <div
        style={{
          position: "absolute",
          inset: 0,
          scale: `${scale}`,
          transformOrigin: "70% 75%",
        }}
      >
        {WINDOWS.map((window) => {
          const enter = ramp(frame, window.start, window.start + 16);
          const targetX = 1300 - (window.x + window.w / 2);
          const targetY = 740 - (window.y + window.h / 2);
          const translateX =
            window.dx * drift + targetX * collapse * 0.55;
          const translateY =
            window.dy * drift + targetY * collapse * 0.55;

          return (
            <Panel
              key={`${window.label}-${window.x}`}
              label={window.label}
              bars={[86, 64, 44]}
              width={window.w}
              height={window.h}
              style={{
                left: window.x,
                top: window.y,
                opacity: enter * (1 - collapse),
                translate: `${translateX}px ${translateY}px`,
              }}
            />
          );
        })}
      </div>
    </AbsoluteFill>
  );
};
