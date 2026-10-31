import React from "react";
import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { ease, fonts, palette, ramp } from "../theme";
import { CARDS, LAYOUT, REGIONS, RINGS, STATES, TERMINAL } from "./config";
import {
  Captions,
  RealShot,
  Ring,
  StateLabel,
  Tag,
  Terminal,
  WindowFrame,
  lin,
} from "./parts";

const TITLES = ["CLAUDE CODE", "CODEX", "OPENCODE"] as const;
// Three separate terminals (staggered) that slide into one aligned stack.
const STAGGER_X = [80, 120, 95] as const;
const STAGGER_Y = [640, 920, 1200] as const;
const ALIGNED_X = 100;
const ROW_Y0 = 630;
// Frames where each runtime name is spoken (c05, c06).
const NAMED = [
  [237, 290],
  [291, 313],
  [314, 335],
] as const;

// Real UI is on screen from 426 until it has faded out under the endcard.
const UI_LABEL_END = 730;

const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;
const win = (frame: number, a: number, b: number): number =>
  ramp(frame, a, a + 4, lin) * (1 - ramp(frame, b, b + 4, lin));

const Graphic: React.FC = () => {
  const frame = useCurrentFrame();
  if (frame >= 426) return null;
  const slide = ramp(frame, 237, 270);
  const merge = ramp(frame, 336, 380, ease.push);
  const gap = 30 * (1 - merge);
  return (
    <div style={{ position: "absolute", inset: 0 }}>
      {TITLES.map((title, i) => (
        <Terminal
          key={title}
          index={i as 0 | 1 | 2}
          title={title}
          x={lerp(STAGGER_X[i], ALIGNED_X, slide)}
          y={lerp(STAGGER_Y[i], ROW_Y0 + i * (TERMINAL.h + gap), slide)}
          radius={8 * (1 - merge)}
          highlight={win(frame, NAMED[i][0], NAMED[i][1])}
          chipsOpacity={ramp(frame, 105, 120, lin)}
          lit={[frame >= 174 + i * 3, frame >= 192 + i * 3, frame >= 207 + i * 3]}
        />
      ))}
    </div>
  );
};

const Real: React.FC = () => {
  const frame = useCurrentFrame();
  if (frame < 426 || frame > UI_LABEL_END) return null;
  // Hard cut in at 426 (same frame size as the merged stack), cross-fades between
  // crops, and a fade out into the logo that keeps its ACTUAL PRODUCT UI tag.
  const a = 1 - ramp(frame, 561, 569, lin);
  const b = ramp(frame, 561, 569, lin) * (1 - ramp(frame, 615, 623, lin));
  const c = ramp(frame, 615, 623, lin) * (1 - ramp(frame, 660, 668, lin));
  const d = ramp(frame, 660, 668, lin) * (1 - ramp(frame, 720, UI_LABEL_END, lin));
  return (
    <>
      <RealShot
        region={REGIONS.grid}
        opacity={a}
        scale={1 + 0.02 * ramp(frame, 426, 560, lin)}
      >
        {(map) => (
          <>
            {CARDS.map((card, k) => {
              const on = ramp(frame, 428 + 11 * k, 431 + 11 * k, lin);
              const dim = k < 3 ? 1 - 0.7 * ramp(frame, 439 + 11 * k, 442 + 11 * k, lin) : 1;
              const off = 1 - ramp(frame, 466, 472, lin);
              return <Ring key={k} box={map(card)} opacity={on * dim * off} />;
            })}
            {STATES.map((st, k) => {
              const o =
                ramp(frame, st.at, st.at + 4, lin) * (1 - ramp(frame, 552, 558, lin));
              const box = map(st.ring);
              return (
                <React.Fragment key={k}>
                  <Ring box={box} opacity={o} />
                  <StateLabel box={box} text={st.label} opacity={o} />
                </React.Fragment>
              );
            })}
          </>
        )}
      </RealShot>
      <RealShot region={REGIONS.controls} opacity={b}>
        {(map) => (
          <Ring box={map(RINGS.controls)} opacity={ramp(frame, 570, 576, lin)} />
        )}
      </RealShot>
      <RealShot region={REGIONS.output} opacity={c}>
        {(map) => (
          <Ring box={map(RINGS.output)} opacity={ramp(frame, 624, 630, lin)} />
        )}
      </RealShot>
      <RealShot region={REGIONS.composer} opacity={d}>
        {(map) => (
          <Ring box={map(RINGS.composer)} opacity={ramp(frame, 669, 675, lin)} />
        )}
      </RealShot>
    </>
  );
};

const LOGO = 360;
const END_FRAME_H = 640;

const Endcard: React.FC = () => {
  const frame = useCurrentFrame();
  if (frame < 720) return null;
  const f = LAYOUT.frame;
  const cta = ramp(frame, 750, 762, lin);
  return (
    <>
      <Img
        src={staticFile("img/logo.png")}
        style={{
          position: "absolute",
          left: f.x + (f.w - LOGO) / 2,
          top: f.y + (END_FRAME_H - LOGO) / 2,
          width: LOGO,
          height: LOGO,
          opacity: ramp(frame, 722, 734, lin),
        }}
      />
      <div
        style={{
          position: "absolute",
          left: LAYOUT.marginX,
          top: 1300,
          opacity: cta,
          fontFamily: fonts.mono,
          fontWeight: 500,
          fontSize: 44,
          color: palette.text,
        }}
      >
        cortex-ai.pntr.dev
      </div>
      <div
        style={{
          position: "absolute",
          left: LAYOUT.marginX,
          top: 1372,
          opacity: cta,
          fontFamily: fonts.mono,
          fontWeight: 500,
          fontSize: 28,
          letterSpacing: "0.12em",
          textTransform: "uppercase",
          color: palette.textSecondary,
        }}
      >
        Windows desktop app
      </div>
    </>
  );
};

export const OneWindow: React.FC = () => {
  const frame = useCurrentFrame();
  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      {frame <= UI_LABEL_END ? (
        <Tag kind={frame < 426 ? "graphic" : "ui"} />
      ) : null}
      <Captions />
      <Graphic />
      <WindowFrame />
      <Real />
      <Endcard />
    </AbsoluteFill>
  );
};
