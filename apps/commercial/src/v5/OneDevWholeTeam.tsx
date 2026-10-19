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
  T,
  easeInOut,
  mix,
  palette,
  pulse,
  ramp,
  v5fonts,
} from "./theme";
import {
  AGENTS,
  CHIP_FLIGHTS,
  COMPETING,
  COPY,
  CORRECT_ROUTE,
  ENDCARD,
  HERO,
  PENDING_HOVER,
  PIPELINE,
  PORT_X,
  SHORT_LINE,
  TASK_LABEL,
  TRAY,
  WRONG_ROUTE,
  pointOnPoly,
  polyLength,
  type Pt,
} from "./layout";
import {
  Chip,
  Connector,
  DeadEnd,
  DotGrid,
  Headline,
  Port,
  TaskToken,
  Token,
  WindowPiece,
} from "./ui";

const arcLerp = (a: Pt, b: Pt, t: number): Pt => ({
  x: mix(a.x, b.x, t),
  y: mix(a.y, b.y, t) - 34 * Math.sin(Math.PI * t),
});

// CORTEX — "ONE DEVELOPER. A WHOLE TEAM." (V5, brand film).
// One developer's task becomes a team of independent agent terminals; without
// coordination the task misfires, outputs pile up and lines stop short; then
// the whole system re-wires into one disciplined pipeline under the Cortex
// brand. Conceptual motion graphics only — no product claims, no telemetry.
export const OneDevWholeTeam: React.FC = () => {
  const frame = useCurrentFrame();

  // Paused clock: every ambient motion freezes during the held breath at the
  // end of the cost scene, then resumes (minus the pause length).
  const motionT =
    frame < T.freeze
      ? frame
      : frame < T.freeze + T.pauseLen
        ? T.freeze
        : frame - T.pauseLen;
  const blinkOn = Math.floor(motionT / 16) % 2 === 0;

  const sceneOut = ramp(frame, T.sceneOut[0], T.sceneOut[1], easeInOut);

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

  // ---- scene 1 · the hook ----
  const heroIn = ramp(frame, T.heroIn[0], T.heroIn[1]);
  const heroRows = ramp(frame, T.heroRows[0], T.heroRows[1]);
  const heroMove = ramp(frame, T.heroMove[0], T.heroMove[1], easeInOut);
  const hero = {
    x: mix(HERO.s1.x, HERO.s2.x, heroMove),
    y: mix(HERO.s1.y, HERO.s2.y, heroMove),
    w: mix(HERO.s1.w, HERO.s2.w, heroMove),
    h: mix(HERO.s1.h, HERO.s2.h, heroMove),
  };
  const heroBottom = hero.y + hero.h;
  const heroMarker: Pt = { x: hero.x + 24, y: heroBottom + 28 };

  const portIn = ramp(frame, T.portIn, T.portIn + 12);
  const markerIn = ramp(frame, T.markerIn, T.markerIn + 12);

  // ---- per-agent choreography (scenes 2-4) ----
  const agents = AGENTS.map((a, i) => {
    const entry = T.agentEntries[i];
    const appear = ramp(motionT, entry, entry + T.agentEntryDur);
    const rowsT = ramp(motionT, entry + 8, entry + 56);
    const re = ramp(
      frame,
      T.reorg[0] + a.col * T.reorgStagger,
      T.reorg[0] + a.col * T.reorgStagger + T.reorgDur,
      easeInOut,
    );
    const driftX =
      Math.sin(motionT * a.drift.speed + a.drift.phase) * a.drift.amp * (1 - re);
    const driftY =
      Math.cos(motionT * a.drift.speed * 0.9 + a.drift.phase) *
      a.drift.amp *
      0.6 *
      (1 - re);
    const x = mix(a.stage.x, a.grid.x, re) + driftX;
    const y = mix(a.stage.y, a.grid.y, re) + driftY;
    const w = mix(a.stage.w, a.grid.w, re);
    const h = mix(a.stage.h, a.grid.h, re);

    const flashWhite =
      Math.max(
        pulse(frame, T.flashW[0], 3, 7),
        pulse(frame, T.flashW[1], 3, 7),
      ) * 0.7;
    const flashFail = i === 1 ? pulse(frame, T.wrong.flash, 2, 8) * 0.9 : 0;
    const landings =
      i === 2
        ? [T.correct.land, T.landAt[i]]
        : [T.landAt[i]];
    const flashGreen =
      Math.max(...landings.map((lf) => pulse(frame, lf, 2, 6)), 0) * 0.9;

    return {
      spec: a,
      i,
      x,
      y,
      w,
      h,
      appear,
      rowsT,
      flashWhite,
      flashFail,
      flashGreen,
      contentOpacity: 1 - 0.4 * re,
      marker: { x: x + 24, y: y + h + 28 } as Pt,
      markerIn: ramp(frame, entry + 14, entry + 26),
    };
  });

  // ---- the dispatch pipeline (scene 4) ----
  const dispatchPaths = AGENTS.map((a) => {
    const path: Pt[] = [
      { x: PORT_X, y: 890 },
      { x: PORT_X, y: PIPELINE.railY },
      { x: PIPELINE.cols[a.col], y: PIPELINE.railY },
      { x: PIPELINE.cols[a.col], y: PIPELINE.dropY },
    ];
    return { path, len: polyLength(path) };
  });
  const flights: { depart: number; dur: number; land: number }[] = [];
  {
    let dep: number = T.dispatch;
    for (const d of dispatchPaths) {
      const dur = Math.round(d.len / T.dispatchSpeed);
      flights.push({ depart: dep, dur, land: dep + dur });
      dep = dep + dur + 2;
    }
  }
  const portFlash = Math.max(
    pulse(frame, T.markerIn, 3, 8) * 0.8,
    pulse(frame, T.wrong.move[0], 2, 6),
    pulse(frame, T.correct.move[0], 2, 6),
    ...flights.map((fl) => pulse(frame, fl.depart, 2, 6)),
  );

  // ---- scene 3 · copy + mishaps ----
  const copy1A = ramp(frame, T.copy1AIn[0], T.copy1AIn[1]);
  const copy1B = ramp(frame, T.copy1BIn[0], T.copy1BIn[1]);
  const copy1Out = ramp(frame, T.copy1Out[0], T.copy1Out[1], easeInOut);
  const copy2A = ramp(frame, T.copy2AIn[0], T.copy2AIn[1]);
  const copy2B = ramp(frame, T.copy2BIn[0], T.copy2BIn[1]);
  const copy2Out = ramp(frame, T.copy2Out[0], T.copy2Out[1], easeInOut);
  const copy3A = ramp(frame, T.copy3AIn[0], T.copy3AIn[1]);
  const copy3B = ramp(frame, T.copy3BIn[0], T.copy3BIn[1]);
  const copy3Out = ramp(frame, T.copy3Out[0], T.copy3Out[1], easeInOut);
  const copy4A = ramp(frame, T.copy4AIn[0], T.copy4AIn[1]);
  const copy4B = ramp(frame, T.copy4BIn[0], T.copy4BIn[1]);

  const decoFade = ramp(frame, 656, 680, easeInOut);

  const wrongDraw = ramp(frame, T.wrong.draw[0], T.wrong.draw[1], easeInOut);
  const wrongFade = ramp(frame, T.wrong.fade[0], T.wrong.fade[1], easeInOut);
  const wrongTokenT = ramp(frame, T.wrong.move[0], T.wrong.move[1], easeInOut);
  const correctDraw = ramp(
    frame,
    T.correct.draw[0],
    T.correct.draw[1],
    easeInOut,
  );
  const correctTokenT = ramp(
    frame,
    T.correct.move[0],
    T.correct.move[1],
    easeInOut,
  );
  const shortDraw = ramp(frame, T.shortDraw[0], T.shortDraw[1], easeInOut);

  const trayHeaderIn = ramp(
    frame,
    T.trayHeaderIn[0],
    T.trayHeaderIn[1],
  );
  const pendingIn = ramp(frame, T.pendingIn[0], T.pendingIn[1]);
  const pendingLand = ramp(
    frame,
    T.pendingLand[0],
    T.pendingLand[1],
    easeInOut,
  );
  const pendingLabelFade = ramp(frame, 736, 748, easeInOut);

  const pendingBob = Math.sin((motionT - T.chipFly[2][1]) / 9) * 14;

  // ---- scene 4 · structure ----
  const heroRow4 = ramp(frame, T.heroRow4In[0], T.heroRow4In[1]);
  const trunkDraw = ramp(frame, T.trunkDraw[0], T.trunkDraw[1], easeInOut);
  const railDraw = ramp(frame, T.railDraw[0], T.railDraw[1], easeInOut);

  const flow =
    frame >= T.flowFrom
      ? AGENTS.map((_, i) => {
          const period = 90;
          const phase = i * 30;
          const p =
            ((((frame - T.flowFrom + phase) % period) + period) % period) /
            period;
          return {
            at: pointOnPoly(dispatchPaths[i].path, p),
            opacity: Math.sin(Math.PI * p) * 0.7,
          };
        })
      : [];

  // ---- scene 5 · endcard ----
  const ecBg = ramp(frame, 872, 892, easeInOut);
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

        {/* --- scene 3 · the mishaps (under the windows) --- */}
        <Connector
          points={WRONG_ROUTE}
          progress={wrongDraw}
          color={palette.textSecondary}
          opacity={0.7 * (1 - wrongFade) * (1 - decoFade)}
        />
        <Connector
          points={CORRECT_ROUTE}
          progress={correctDraw}
          opacity={0.9 * (1 - decoFade)}
        />
        <Connector
          points={SHORT_LINE}
          progress={shortDraw}
          color={palette.textSecondary}
          opacity={0.6 * (1 - decoFade)}
        />
        <DeadEnd
          at={SHORT_LINE[1]}
          opacity={ramp(frame, T.shortDraw[1], T.shortDraw[1] + 12) * (1 - decoFade)}
        />

        {/* --- scene 4 · the pipeline --- */}
        <Connector
          points={[
            { x: PORT_X, y: 890 },
            { x: PORT_X, y: PIPELINE.railY },
          ]}
          progress={trunkDraw}
        />
        <Connector
          points={[
            { x: PIPELINE.cols[0], y: PIPELINE.railY },
            { x: PIPELINE.cols[2], y: PIPELINE.railY },
          ]}
          progress={railDraw}
        />
        {PIPELINE.cols.map((cx, k) => (
          <Connector
            key={`drop-${k}`}
            points={[
              { x: cx, y: PIPELINE.railY },
              { x: cx, y: PIPELINE.dropY },
            ]}
            progress={ramp(
              frame,
              T.dropDraw[k],
              T.dropDraw[k] + T.dropDur,
              easeInOut,
            )}
          />
        ))}
        {flow.map((pip, i) => (
          <div
            key={`pip-${i}`}
            style={{
              position: "absolute",
              left: pip.at.x - 4,
              top: pip.at.y - 4,
              width: 8,
              height: 8,
              backgroundColor: palette.healthy,
              opacity: pip.opacity * 1.15,
              zIndex: 5,
            }}
          />
        ))}
        {flights.map((fl, i) => (
          <Token
            key={`flight-${i}`}
            at={pointOnPoly(dispatchPaths[i].path, ramp(frame, fl.depart, fl.land, easeInOut))}
            opacity={
              ramp(frame, fl.depart, fl.depart + 5) *
              (1 - ramp(frame, fl.land, fl.land + 5))
            }
          />
        ))}

        {/* --- scene 3 · review tray --- */}
        <div
          style={{
            position: "absolute",
            left: TRAY.headerLeft,
            top: TRAY.headerTop,
            fontFamily: v5fonts.mono,
            fontSize: 17,
            letterSpacing: "0.18em",
            color: palette.textSecondary,
            opacity: trayHeaderIn,
            zIndex: 6,
          }}
        >
          review
        </div>
        {CHIP_FLIGHTS.map((flight, i) => {
          const [flyS, flyE] = T.chipFly[i];
          const t = ramp(frame, flyS, flyE, easeInOut);
          const target =
            i === 2 ? PENDING_HOVER : { x: TRAY.slots[i], y: TRAY.chipCy };
          let pos = arcLerp(flight.from, target, t);
          if (i === 2) {
            if (frame >= flyE) {
              pos = {
                x: mix(target.x, TRAY.slots[2], pendingLand),
                y: mix(
                  target.y + pendingBob * (1 - pendingLand),
                  TRAY.chipCy,
                  pendingLand,
                ),
              };
            }
          }
          return (
            <Chip
              key={`chip-${i}`}
              cx={pos.x}
              cy={pos.y}
              label="output"
              opacity={ramp(frame, flyS, flyS + 6)}
            />
          );
        })}
        <div
          style={{
            position: "absolute",
            left: PENDING_HOVER.x - 60,
            top: PENDING_HOVER.y + 44,
            width: 120,
            textAlign: "center",
            fontFamily: v5fonts.mono,
            fontSize: 15,
            letterSpacing: "0.1em",
            color: palette.textSecondary,
            opacity: pendingIn * (1 - pendingLabelFade),
            zIndex: 20,
          }}
        >
          pending
        </div>

        {/* --- the terminals --- */}
        <WindowPiece
          title={HERO.title}
          rows={[...HERO.rows]}
          extra={
            frame >= T.heroRow4In[0]
              ? { text: HERO.row4, opacity: heroRow4 }
              : undefined
          }
          x={hero.x}
          y={hero.y}
          w={hero.w}
          h={hero.h}
          appear={heroIn}
          rowsT={heroRows}
          contentOpacity={1}
          flashWhite={0}
          flashGreen={Math.max(
            ...flights.map((fl) => pulse(frame, fl.land, 2, 6)),
            0,
          ) * 0.5}
          blinkOn={blinkOn}
          opacity={1}
          origin
          fontSize={18}
          lineHeight={32}
          z={7}
        />
        {agents.map((a) => (
          <React.Fragment key={a.spec.id}>
            <WindowPiece
              title={a.spec.title}
              rows={[...a.spec.rows]}
              x={a.x}
              y={a.y}
              w={a.w}
              h={a.h}
              appear={a.appear}
              rowsT={a.rowsT}
              contentOpacity={a.contentOpacity}
              flashWhite={a.flashWhite}
              flashGreen={a.flashGreen}
              flashFail={a.flashFail}
              blinkOn={blinkOn}
              opacity={1}
              z={8 + a.i}
            />
            <TaskToken
              at={a.marker}
              opacity={a.markerIn}
              label={TASK_LABEL}
              scale={1 + 0.25 * a.flashGreen}
            />
          </React.Fragment>
        ))}

        {/* --- hero marker + dispatch port --- */}
        <TaskToken
          at={heroMarker}
          opacity={markerIn}
          label={TASK_LABEL}
          scale={1 + 0.2 * portFlash}
        />
        <Port x={PORT_X} y={heroBottom} opacity={portIn} flash={portFlash} />

        {/* --- scene 3 · travelling task tokens --- */}
        {frame >= T.wrong.move[0] - 2 && (
          <Token
            at={pointOnPoly(WRONG_ROUTE, wrongTokenT)}
            opacity={
              ramp(frame, T.wrong.move[0], T.wrong.move[0] + 5) *
              (1 - ramp(frame, T.wrong.move[1], T.wrong.move[1] + 6))
            }
          />
        )}
        {frame >= T.correct.move[0] && (
          <Token
            at={pointOnPoly(CORRECT_ROUTE, correctTokenT)}
            opacity={
              ramp(frame, T.correct.move[0], T.correct.move[0] + 5) *
              (1 - ramp(frame, T.correct.land, T.correct.land + 6))
            }
          />
        )}

        {/* --- scene 3 · competing task markers --- */}
        {COMPETING.map((m, i) => {
          const appear = ramp(motionT, m.t, m.t + 8);
          const ping = pulse(frame, m.t, 4, 10);
          return (
            <TaskToken
              key={`comp-${i}`}
              at={m.at}
              opacity={appear * (1 - decoFade) * (0.6 + 0.4 * ping)}
              scale={1 + 0.18 * ping}
            />
          );
        })}

        {/* --- scene 1 · hook copy --- */}
        {frame < 168 && (
          <div
            style={{
              position: "absolute",
              inset: 0,
              opacity: 1 - copy1Out,
              transform: `translateY(${-34 * copy1Out}px)`,
              zIndex: 30,
            }}
          >
            <Headline
              lines={["YOU DON'T NEED"]}
              size={COPY.s1.size}
              top={COPY.s1.aTop}
              opacity={copy1A}
              dy={(1 - copy1A) * 26}
            />
            <Headline
              lines={["MORE HANDS."]}
              size={COPY.s1.size}
              top={COPY.s1.bTop}
              opacity={copy1B}
              dy={(1 - copy1B) * 30}
            />
          </div>
        )}

        {/* --- scene 2 · team copy --- */}
        {frame >= T.s2 - 6 && frame < 380 && (
          <div
            style={{
              position: "absolute",
              inset: 0,
              opacity: 1 - copy2Out,
              transform: `translateY(${-34 * copy2Out}px)`,
              zIndex: 30,
            }}
          >
            <Headline
              lines={["YOU NEED"]}
              size={COPY.s2.size}
              top={COPY.s2.aTop}
              opacity={copy2A}
              dy={(1 - copy2A) * 26}
            />
            <Headline
              lines={["THE RIGHT TEAM."]}
              size={COPY.s2.size}
              top={COPY.s2.bTop}
              opacity={copy2B}
              dy={(1 - copy2B) * 30}
            />
          </div>
        )}

        {/* --- scene 3 · cost copy --- */}
        {frame >= 366 && frame < 664 && (
          <div
            style={{
              position: "absolute",
              inset: 0,
              opacity: 1 - copy3Out,
              transform: `translateY(${-30 * copy3Out}px)`,
              zIndex: 30,
            }}
          >
            <Headline
              lines={["A TEAM WITHOUT COORDINATION"]}
              size={COPY.s3.size}
              top={COPY.s3.aTop}
              opacity={copy3A}
              dy={(1 - copy3A) * 24}
            />
            <Headline
              lines={["IS JUST MORE WORK."]}
              size={COPY.s3.size}
              top={COPY.s3.bTop}
              opacity={copy3B}
              dy={(1 - copy3B) * 28}
            />
          </div>
        )}

        {/* --- scene 4 · structure copy --- */}
        {frame >= 650 && frame < T.sceneOut[1] && (
          <div style={{ position: "absolute", inset: 0, zIndex: 30 }}>
            <Headline
              lines={["ONE DEVELOPER."]}
              size={COPY.s4.aSize}
              top={COPY.s4.aTop}
              color={palette.textSecondary}
              opacity={copy4A}
              dy={(1 - copy4A) * 24}
            />
            <div
              style={{
                position: "absolute",
                left: 72,
                top: COPY.s4.bTop,
                opacity: copy4B,
                transform: `translateY(${(1 - copy4B) * 30}px)`,
                fontFamily: v5fonts.display,
                fontWeight: 700,
                fontSize: COPY.s4.bSize,
                lineHeight: 1.06,
                letterSpacing: "-0.015em",
                color: palette.text,
              }}
            >
              A WHOLE TEAM<span style={{ color: palette.healthy }}>.</span>
            </div>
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
              fontFamily: v5fonts.display,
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
              fontFamily: v5fonts.mono,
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
              fontFamily: v5fonts.mono,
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
      <Audio src={staticFile("audio/score-v5.wav")} volume={musicVolume} />
      <Sequence from={T.vo1}>
        <Audio src={staticFile("audio/voiceover_v5/v5_line1.mp3")} />
      </Sequence>
      <Sequence from={T.vo2}>
        <Audio src={staticFile("audio/voiceover_v5/v5_line2.mp3")} />
      </Sequence>
      <Sequence from={T.vo3}>
        <Audio src={staticFile("audio/voiceover_v5/v5_line3.mp3")} />
      </Sequence>
      <Sequence from={T.vo4}>
        <Audio src={staticFile("audio/voiceover_v5/v5_line4.mp3")} />
      </Sequence>
      <Sequence from={T.vo5}>
        <Audio src={staticFile("audio/voiceover_v5/v5_line5.mp3")} />
      </Sequence>
    </AbsoluteFill>
  );
};
