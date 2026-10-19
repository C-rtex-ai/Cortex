import React from "react";
import {
  AbsoluteFill,
  Audio,
  Img,
  Sequence,
  interpolate,
  staticFile,
  useCurrentFrame,
} from "remotion";
import {
  DUCKS,
  GRID_H,
  GRID_W,
  MARGIN,
  T,
  easeInOut,
  easeOut,
  mix,
  palette,
  pulse,
  ramp,
  v4fonts,
} from "./theme";
import {
  CHIP_FLIGHTS,
  ENDCARD,
  GRAPH,
  INSIGHT,
  PULSE_TIMES,
  REDIRECT,
  TASK_LEGS,
  TRAY,
  WINDOWS,
  pointOnPoly,
  type Pt,
} from "./layout";
import {
  Chip,
  Connector,
  DotGrid,
  Headline,
  Rule,
  TaskNode,
  TaskToken,
  WindowPiece,
} from "./ui";

const HOOK_JITTER: ReadonlyMap<number, number> = new Map([
  [66, 6],
  [67, -4],
  [68, 2],
  [69, 0],
]);

/** Green landing pulses: task arrival on a stream / a corrected handoff. */
const LAND_PULSE: Record<number, number[]> = {
  0: [TASK_LEGS[0].land],
  2: [TASK_LEGS[2].land],
  4: [TASK_LEGS[1].land, REDIRECT.correct.land],
};

const arcLerp = (a: Pt, b: Pt, t: number): Pt => ({
  x: mix(a.x, b.x, t),
  y: mix(a.y, b.y, t) - 34 * Math.sin(Math.PI * t),
});

// CORTEX AI — "MORE AI. MORE WORK?" (V4, thought-leadership film).
// A field of execution streams multiplies, the coordination cost becomes
// visible, the motion stops — and a single task node with green relationships
// replaces the scatter. Conceptual motion graphics only: no product claims.
export const MoreAiMoreWork: React.FC = () => {
  const frame = useCurrentFrame();

  // Motion time freezes at the turning point: every drift/travel animation
  // clamps to T.freeze so the busy composition literally stops.
  const motionT = Math.min(frame, T.freeze);

  const sceneOut = ramp(frame, T.sceneOut[0], T.sceneOut[1], easeInOut);
  const decoFade = ramp(frame, 546, 566, easeInOut);
  const blinkOn = Math.floor(motionT / 16) % 2 === 0;
  const breathe =
    frame >= GRAPH.breatheFrom
      ? 0.88 + 0.12 * Math.sin(((frame - GRAPH.breatheFrom) / 72) * Math.PI * 2)
      : 1;

  // Duck the score gently while the voiceover speaks.
  const musicVolume = (f: number): number => {
    let d = 0;
    for (const [s, e] of DUCKS) {
      d = Math.max(
        d,
        interpolate(f, [s - 12, s, e, e + 12], [0, 1, 1, 0], {
          extrapolateLeft: "clamp",
          extrapolateRight: "clamp",
        }),
      );
    }
    return mix(1, 0.52, d);
  };

  // ---- scene 1 · hook ----
  const leadIn = ramp(frame, 22, 34);
  const punctIn = ramp(frame, 66, 74, easeOut);
  const hookOut = ramp(frame, T.hookOut[0], T.hookOut[1], easeInOut);
  const hookJx = HOOK_JITTER.get(frame) ?? 0;

  // ---- scene 5 · insight ----
  const aIn = ramp(frame, T.insightAIn[0], T.insightAIn[1]);
  const aOut = ramp(frame, T.insightAOut[0], T.insightAOut[1]);
  const bIn = ramp(frame, T.insightBIn[0], T.insightBIn[1]);

  // ---- scene 6 · endcard ----
  const ecBg = ramp(frame, 878, 892, easeInOut);
  const logoIn = ramp(frame, ENDCARD.logo.in[0], ENDCARD.logo.in[1]);
  const wordIn = ramp(frame, ENDCARD.word.in[0], ENDCARD.word.in[1]);
  const ruleIn = ramp(frame, ENDCARD.rule.in[0], ENDCARD.rule.in[1], easeInOut);
  const tagIn = ramp(frame, ENDCARD.tagline.in[0], ENDCARD.tagline.in[1]);
  const urlIn = ramp(frame, ENDCARD.url.in[0], ENDCARD.url.in[1]);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      {/* ============================== SCENE LAYER ============================== */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          opacity: 1 - sceneOut,
          transform: `translateY(${-14 * sceneOut}px)`,
        }}
      >
        <DotGrid />

        {/* --- scene 3 · coordination overhead connectors (under the windows) --- */}
        {TASK_LEGS.map((leg, i) => {
          const path = [leg.from, ...(leg.via ?? []), leg.to];
          const draw = ramp(frame, leg.draw[0], leg.draw[1], easeInOut);
          const active = frame >= leg.move[0] && frame <= leg.move[1] + 8;
          return (
            <Connector
              key={`leg-${i}`}
              points={path}
              progress={draw}
              opacity={(active ? 0.85 : 0.55) * (1 - decoFade)}
            />
          );
        })}
        <Connector
          points={REDIRECT.wrong.points}
          progress={ramp(
            frame,
            REDIRECT.wrong.draw[0],
            REDIRECT.wrong.draw[1],
            easeInOut,
          )}
          color={palette.failure}
          opacity={
            0.85 *
            (1 - ramp(frame, REDIRECT.wrong.fade[0], REDIRECT.wrong.fade[1], easeInOut)) *
            (1 - decoFade)
          }
        />
        <Connector
          points={REDIRECT.correct.points}
          progress={ramp(
            frame,
            REDIRECT.correct.draw[0],
            REDIRECT.correct.draw[1],
            easeInOut,
          )}
          opacity={0.9 * (1 - decoFade)}
        />

        {/* --- scenes 4-5 · coordination graph --- */}
        <Connector
          points={GRAPH.trunk.points}
          progress={ramp(frame, GRAPH.trunk.draw[0], GRAPH.trunk.draw[1], easeInOut)}
          opacity={0.9 * breathe}
        />
        <Connector
          points={GRAPH.rail.points}
          progress={ramp(frame, GRAPH.rail.draw[0], GRAPH.rail.draw[1], easeInOut)}
          opacity={0.9 * breathe}
        />
        {GRAPH.cols.map((cx, k) => {
          const flash = pulse(frame, GRAPH.flashes[k], 5, 7);
          const op = (0.85 + 0.15 * flash) * breathe;
          return (
            <React.Fragment key={`col-${k}`}>
              <Connector
                points={[
                  { x: cx, y: 892 },
                  { x: cx, y: GRAPH.rowTop },
                ]}
                progress={ramp(
                  frame,
                  GRAPH.drops[k],
                  GRAPH.drops[k] + GRAPH.dropDur,
                  easeInOut,
                )}
                opacity={op}
              />
              <Connector
                points={[
                  { x: cx, y: GRAPH.rowTop + GRID_H },
                  { x: cx, y: GRAPH.rowBottom },
                ]}
                progress={ramp(
                  frame,
                  GRAPH.links[k],
                  GRAPH.links[k] + GRAPH.linkDur,
                  easeInOut,
                )}
                opacity={op}
              />
            </React.Fragment>
          );
        })}
        <TaskNode
          x={GRAPH.node.x}
          y={GRAPH.node.y}
          w={GRAPH.node.w}
          h={GRAPH.node.h}
          opacity={ramp(frame, GRAPH.nodeIn[0], GRAPH.nodeIn[1])}
          dy={(1 - ramp(frame, GRAPH.nodeIn[0], GRAPH.nodeIn[1])) * 16}
        />

        {/* --- scene 3 · review tray with pending outputs --- */}
        <div
          style={{
            position: "absolute",
            left: TRAY.headerLeft,
            top: TRAY.headerTop,
            fontFamily: v4fonts.mono,
            fontSize: 17,
            letterSpacing: "0.18em",
            color: palette.textSecondary,
            opacity: ramp(frame, TRAY.headerIn[0], TRAY.headerIn[1]) * (1 - decoFade),
            zIndex: 6,
          }}
        >
          review
        </div>
        {CHIP_FLIGHTS.map((flight, i) => {
          const t = ramp(frame, flight.fly[0], flight.fly[1], easeInOut);
          const pos = arcLerp(
            flight.from,
            { x: TRAY.slots[flight.slot], y: TRAY.chipCy },
            t,
          );
          return (
            <Chip
              key={`chip-${i}`}
              cx={pos.x}
              cy={pos.y}
              label="output"
              opacity={ramp(frame, flight.fly[0], flight.fly[0] + 6) * (1 - decoFade)}
            />
          );
        })}

        {/* --- the stream field --- */}
        {WINDOWS.map((spec, i) => {
          const appear = ramp(motionT, spec.appear, spec.appear + 16);
          const rowsT = ramp(motionT, spec.appear + 8, spec.appear + 56);
          const fanT =
            spec.fan[1] > spec.fan[0]
              ? ramp(motionT, spec.fan[0], spec.fan[1], easeInOut)
              : 1;
          const sx = mix(spec.start.x, spec.scatter.x, fanT);
          const sy = mix(spec.start.y, spec.scatter.y, fanT);
          const sw = mix(spec.start.w, spec.scatter.w, fanT);
          const sh = mix(spec.start.h, spec.scatter.h, fanT);

          const driftX =
            Math.sin(motionT * spec.drift.speed + spec.drift.phase) * spec.drift.amp;
          const driftY =
            Math.cos(motionT * spec.drift.speed * 0.9 + spec.drift.phase) *
            spec.drift.amp *
            0.8;
          const since = Math.max(0, frame - T.jolt);
          const jolt = i < 3 ? 6 * Math.sin(since * 1.9) * Math.exp(-since / 6) : 0;

          const re = ramp(
            frame,
            T.reorgStart + spec.col * 8,
            T.reorgStart + spec.col * 8 + T.reorgDur,
            easeInOut,
          );

          const [p1, p2] = PULSE_TIMES(i);
          const flashWhite =
            Math.max(pulse(frame, p1, 2, 5), pulse(frame, p2, 2, 5)) * 0.7;
          const lands = LAND_PULSE[i] ?? [];
          const flashGreen =
            Math.max(
              ...lands.map((lf) => pulse(frame, lf, 2, 6)),
              0,
            ) * 0.9;

          return (
            <WindowPiece
              key={spec.title}
              spec={spec}
              x={mix(sx + driftX + jolt, spec.reorg.x, re)}
              y={mix(sy + driftY, spec.reorg.y, re)}
              w={mix(sw, GRID_W, re)}
              h={mix(sh, GRID_H, re)}
              appear={appear}
              rowsT={rowsT}
              contentOpacity={1 - 0.42 * re}
              flashWhite={flashWhite}
              flashGreen={flashGreen}
              blinkOn={blinkOn}
              opacity={1}
              z={8 + i}
            />
          );
        })}

        {/* --- the task token, bouncing between contexts --- */}
        {frame >= TASK_LEGS[0].move[0] - 2 && (
          <TaskToken
            at={(() => {
              let pos: Pt = TASK_LEGS[0].from;
              for (const leg of TASK_LEGS) {
                if (frame >= leg.move[0]) {
                  pos = pointOnPoly(
                    [leg.from, ...(leg.via ?? []), leg.to],
                    ramp(frame, leg.move[0], leg.move[1], easeInOut),
                  );
                }
              }
              return pos;
            })()}
            opacity={
              ramp(frame, TASK_LEGS[0].move[0] - 2, TASK_LEGS[0].move[0] + 8) *
              (1 - decoFade)
            }
          />
        )}

        {/* --- scene 1 · hook typography --- */}
        {frame < T.hookOut[1] + 2 && (
          <div
            style={{
              position: "absolute",
              inset: 0,
              opacity: 1 - hookOut,
              transform: `translateY(${-40 * hookOut}px)`,
              zIndex: 30,
            }}
          >
            <Headline
              lines={["MORE AI."]}
              size={118}
              top={430}
              opacity={leadIn}
              dy={(1 - leadIn) * 26}
            />
            <div
              style={{
                position: "absolute",
                left: MARGIN,
                top: 576,
                transform: `translate(${hookJx}px, ${(1 - punctIn) * 30}px)`,
                opacity: punctIn,
                fontFamily: v4fonts.display,
                fontWeight: 700,
                fontSize: 118,
                lineHeight: 1.04,
                letterSpacing: "-0.01em",
                color: palette.text,
              }}
            >
              MORE WORK<span style={{ color: palette.healthy }}>?</span>
            </div>
          </div>
        )}

        {/* --- scene 5 · insight copy --- */}
        {frame >= T.insightAIn[0] && (
          <div style={{ position: "absolute", inset: 0, zIndex: 30 }}>
            <Headline
              lines={["NOT JUST", "MORE AGENTS."]}
              size={64}
              lineHeight={1.08}
              top={INSIGHT.aTop}
              color={palette.textSecondary}
              opacity={aIn * (1 - aOut)}
              dy={(1 - aIn) * 24 - aOut * 18}
            />
            <Headline
              lines={["BETTER", "COORDINATION."]}
              size={92}
              top={INSIGHT.bTop}
              opacity={bIn}
              dy={(1 - bIn) * 30}
            />
            <Rule
              top={INSIGHT.ruleTop}
              width={INSIGHT.ruleW * ramp(frame, T.ruleIn[0], T.ruleIn[1], easeInOut)}
              height={4}
              color={palette.healthy}
            />
          </div>
        )}
      </div>

      {/* ============================== ENDCARD ============================== */}
      {frame >= T.endcardAt && (
        <div
          style={{
            position: "absolute",
            inset: 0,
            backgroundColor: palette.bg,
            opacity: ecBg,
            zIndex: 40,
          }}
        >
          <div
            style={{
              position: "absolute",
              left: ENDCARD.logo.x,
              top: ENDCARD.logo.y,
              width: ENDCARD.logo.size,
              height: ENDCARD.logo.size,
              opacity: logoIn,
              transform: `scale(${0.94 + 0.06 * logoIn})`,
            }}
          >
            <Img
              src={staticFile("img/logo.png")}
              style={{ width: "100%", height: "100%", display: "block" }}
            />
          </div>
          <div
            style={{
              position: "absolute",
              left: 0,
              top: ENDCARD.word.top,
              width: 1080,
              textAlign: "center",
              fontFamily: v4fonts.display,
              fontWeight: 700,
              fontSize: 108,
              letterSpacing: "0.06em",
              color: palette.text,
              opacity: wordIn,
            }}
          >
            CORTEX
          </div>
          <div
            style={{
              position: "absolute",
              left: (1080 - ENDCARD.rule.w * ruleIn) / 2,
              top: ENDCARD.rule.top,
              width: ENDCARD.rule.w * ruleIn,
              height: 2,
              backgroundColor: palette.border,
            }}
          />
          <div
            style={{
              position: "absolute",
              left: 0,
              top: ENDCARD.tagline.top,
              width: 1080,
              textAlign: "center",
              fontFamily: v4fonts.mono,
              fontWeight: 500,
              fontSize: 30,
              letterSpacing: "0.18em",
              color: palette.textSecondary,
              opacity: tagIn,
            }}
          >
            INTELLIGENCE, ORCHESTRATED.
          </div>
          <div
            style={{
              position: "absolute",
              left: 0,
              top: ENDCARD.url.top,
              width: 1080,
              textAlign: "center",
              fontFamily: v4fonts.mono,
              fontSize: 26,
              letterSpacing: "0.16em",
              color: palette.textSecondary,
              opacity: urlIn * 0.78,
            }}
          >
            cortex-ai.pntr.dev
          </div>
        </div>
      )}

      {/* ============================== AUDIO ============================== */}
      <Audio src={staticFile("audio/score-v4.wav")} volume={musicVolume} />
      <Sequence from={T.vo1}>
        <Audio src={staticFile("audio/voiceover_v4/v4_line1.mp3")} />
      </Sequence>
      <Sequence from={T.vo2}>
        <Audio src={staticFile("audio/voiceover_v4/v4_line2.mp3")} />
      </Sequence>
      <Sequence from={T.vo3}>
        <Audio src={staticFile("audio/voiceover_v4/v4_line3.mp3")} />
      </Sequence>
      <Sequence from={T.vo4}>
        <Audio src={staticFile("audio/voiceover_v4/v4_line4.mp3")} />
      </Sequence>
    </AbsoluteFill>
  );
};
