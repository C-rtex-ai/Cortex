import { AbsoluteFill, useCurrentFrame } from "remotion";
import { Panel } from "../components/Panel";
import { Fade, Reveal, headline } from "../components/Text";
import { palette, ramp } from "../theme";

const CHIPS = [
  { label: "CLAUDE CODE", start: 70 },
  { label: "CODEX", start: 78 },
  { label: "OPENCODE", start: 86 },
];

export const Scene1Opening: React.FC = () => {
  const frame = useCurrentFrame();

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <div style={{ position: "absolute", left: 150, top: 330 }}>
        <Fade start={4} duration={12} out={44} outDuration={12}>
          <div style={{ ...headline, fontSize: 150 }}>NOT ANOTHER AI.</div>
        </Fade>
      </div>

      <div style={{ position: "absolute", left: 150, top: 292 }}>
        <Reveal start={58}>
          <div style={{ ...headline, fontSize: 150 }}>You already run</div>
        </Reveal>
        <Reveal start={66}>
          <div style={{ ...headline, fontSize: 150 }}>powerful agents.</div>
        </Reveal>
      </div>

      <div style={{ position: "absolute", left: 150, top: 742 }}>
        {CHIPS.map((chip, index) => {
          const p = ramp(frame, chip.start, chip.start + 16);
          return (
            <Panel
              key={chip.label}
              label={chip.label}
              status="READY"
              bars={[72, 46]}
              width={400}
              height={120}
              style={{
                left: index * 432,
                top: 0,
                opacity: p,
                translate: `0 ${(1 - p) * 26}px`,
              }}
            />
          );
        })}
      </div>
    </AbsoluteFill>
  );
};
