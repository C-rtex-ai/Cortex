import React from "react";
import { AbsoluteFill, Audio, Easing, Img, staticFile, useCurrentFrame } from "remotion";
import { HEADLINE_Y, KICKER_Y, MARGIN, STRIP_Y, palette, ramp, v3fonts } from "./theme";
import { Headline, Kicker, ProductWindow, Rule } from "./ui";
import { InstructionStrip, LaneColumn, Wiring } from "./wiring";

const linear = Easing.linear;
const softOut = Easing.inOut(Easing.cubic);

const AGENTS_REGION = { x: 395, y: 200, w: 880, h: 700 };
const CONSOLE_REGION = { x: 2168, y: 8, w: 712, h: 1784 };

const stripPose = (frame: number) => {
  if (frame < 352) {
    if (frame < 330) {
      const enter = ramp(frame, 10, 34);
      return { y: STRIP_Y + (1 - enter) * 220, opacity: enter };
    }
    const out = ramp(frame, 330, 352, softOut);
    return { y: STRIP_Y + out * 280, opacity: 1 - out };
  }
  if (frame >= 648) {
    if (frame < 780) {
      const enter = ramp(frame, 648, 672);
      return { y: STRIP_Y + (1 - enter) * 220, opacity: enter };
    }
    const out = ramp(frame, 780, 802, softOut);
    return { y: STRIP_Y + out * 280, opacity: 1 - out };
  }
  return { y: STRIP_Y + 280, opacity: 0 };
};

const laneCount = (frame: number, start: number, step: number, freezeAt?: number) => {
  const t = freezeAt === undefined ? frame : Math.min(frame, freezeAt);
  return Math.max(0, Math.min(8, Math.floor((t - start) / step)));
};

// CORTEX AI — "NOT ANOTHER AI" · V3 "ONE INSTRUCTION".
// Causal-chain vertical film: one instruction is sent once and every shot is
// its consequence. Pinned instruction strip + right-margin thread/rail/drops
// are the signature devices. Product shots are authentic captures, hard-cropped.
export const Dispatch: React.FC = () => {
  const frame = useCurrentFrame();

  // ---- act A (0-330): hook, dispatch, break --------------------------------
  const underline = ramp(frame, 6, 36);
  const s1Out = ramp(frame, 90, 108, softOut);
  const s2In = ramp(frame, 112, 134);
  const s2Out = ramp(frame, 252, 270, softOut);
  const s3In = ramp(frame, 266, 288);
  const kick1Out = ramp(frame, 252, 268);
  const kick2In = ramp(frame, 258, 276);

  const actAOut = ramp(frame, 330, 352, softOut);
  const actAOpacity = 1 - actAOut;
  const actADy = actAOut * 240;

  const thread = ramp(frame, 64, 104);
  const rail = ramp(frame, 100, 130);
  const drops: [number, number, number] = [
    ramp(frame, 122, 142),
    ramp(frame, 130, 150),
    ramp(frame, 138, 158),
  ];

  const laneHeadIn = ramp(frame, 132, 152);
  const broken = frame >= 240;

  // ---- act B (330-648): product --------------------------------------------
  const p1In = ramp(frame, 330, 354);
  const p1Out = ramp(frame, 510, 532, softOut);
  const p1Push = 1 + 0.05 * ramp(frame, 354, 509, linear);
  const copy1In = ramp(frame, 338, 360);
  const copy1Out = ramp(frame, 500, 518, softOut);

  const p2In = ramp(frame, 512, 538);
  const p2Out = ramp(frame, 630, 652, softOut);
  const p2Drift = -28 * ramp(frame, 538, 629, linear);
  const copy2In = ramp(frame, 522, 546);
  const copy2Out = ramp(frame, 618, 636, softOut);

  // ---- act C (648-802): resolution -----------------------------------------
  const cIn = ramp(frame, 648, 672);
  const cOut = ramp(frame, 780, 802, softOut);
  const cOpacity = cIn * (1 - cOut);
  const cDy = (1 - cIn) * 120 - cOut * 90;
  const cHeadIn = ramp(frame, 650, 672);
  const cThread = ramp(frame, 648, 692);
  const cRail = ramp(frame, 654, 684);
  const cDrops: [number, number, number] = [
    ramp(frame, 672, 692),
    ramp(frame, 678, 698),
    ramp(frame, 684, 704),
  ];
  const done = ramp(frame, 690, 706);

  // ---- strip ---------------------------------------------------------------
  const strip = stripPose(frame);
  const armed = ramp(frame, 40, 72);
  const stripLabel =
    frame < 90
      ? { label: "ORCHESTRATOR · WORKSPACE", tone: "muted" as const }
      : frame < 700
        ? { label: "OBJECTIVE · RUNNING", tone: "live" as const }
        : { label: "OBJECTIVE · COMPLETED", tone: "done" as const };

  // ---- endcard -------------------------------------------------------------
  const logoIn = ramp(frame, 792, 824);
  const wordIn = ramp(frame, 808, 834);
  const ruleIn = ramp(frame, 822, 848);
  const line1In = ramp(frame, 834, 856);
  const line2In = ramp(frame, 846, 868);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      {/* ============================ ACT A layers ============================ */}
      {frame < 356 && (
        <div style={{ position: "absolute", inset: 0, opacity: actAOpacity }}>
          <div style={{ position: "absolute", inset: 0, transform: `translateY(${actADy}px)` }}>
            {frame >= 64 && <Wiring thread={thread} rail={rail} drops={drops} />}
            {frame >= 122 &&
              [0, 1, 2].map((i) => (
                <LaneColumn
                  key={i}
                  index={i}
                  headerOpacity={laneHeadIn}
                  headerDy={(1 - laneHeadIn) * 16}
                  status={
                    laneHeadIn <= 0
                      ? null
                      : broken && i === 1
                        ? { label: "FAILED", tone: "fail" }
                        : { label: "RUNNING", tone: "run" }
                  }
                  logCount={
                    i === 1
                      ? laneCount(frame, 154, 14, 240)
                      : laneCount(frame, i === 0 ? 150 : 158, 14, 300)
                  }
                  logOpacity={broken && frame >= 300 ? 0.75 : 1}
                />
              ))}
          </div>
        </div>
      )}

      {/* ============================ ACT B layers ============================ */}
      {frame >= 326 && frame <= 656 && (
        <>
          <ProductWindow
            src="img/screen-agents.png"
            region={AGENTS_REGION}
            win={{ x: MARGIN, y: 700, w: 936 }}
            push={p1Push}
            dx={(1 - p1In) * 520 - p1Out * 980}
            opacity={p1In * (1 - p1Out)}
          />
          <ProductWindow
            src="img/screen-agents.png"
            region={CONSOLE_REGION}
            win={{ x: 448, y: 240, w: 560 }}
            push={1 + 0.02 * ramp(frame, 538, 629, linear)}
            dx={(1 - p2In) * 520 + p2Out * 980}
            dy={p2Drift}
            opacity={p2In * (1 - p2Out)}
          />
        </>
      )}

      {/* ============================ ACT C layers ============================ */}
      {frame >= 644 && frame < 806 && (
        <div style={{ position: "absolute", inset: 0, opacity: cOpacity }}>
          <div style={{ position: "absolute", inset: 0, transform: `translateY(${cDy}px)` }}>
            <Wiring thread={cThread} rail={cRail} drops={cDrops} />
            {[0, 1, 2].map((i) => (
              <LaneColumn
                key={i}
                index={i}
                headerOpacity={cIn}
                headerDy={(1 - cIn) * 16}
                status={
                  i === 1 && done < 0.5
                    ? { label: "ATTEMPT 2", tone: "retry" }
                    : { label: "COMPLETED", tone: "done" }
                }
                logCount={laneCount(frame, 660 + i * 8, 10)}
                logOpacity={1}
              />
            ))}
          </div>
        </div>
      )}

      {/* ============================ TEXT LAYERS ============================= */}
      {/* V3-1 hook */}
      {frame < 112 && (
        <>
          <Kicker top={KICKER_Y} tone="muted">
            INSTRUCTION — 1 OF 1
          </Kicker>
          <Rule top={200} width={936} />
          <Headline
            lines={["One instruction."]}
            size={96}
            top={430}
            opacity={1 - s1Out}
            dy={-s1Out * 70}
          />
          <Rule
            top={560}
            width={280 * underline}
            height={4}
            color={palette.healthy}
            opacity={1 - s1Out}
          />
        </>
      )}

      {/* V3-2 dispatch + V3-3 break */}
      {frame >= 90 && frame < 356 && (
        <div style={{ position: "absolute", inset: 0, opacity: actAOpacity }}>
          <div style={{ position: "absolute", inset: 0, transform: `translateY(${actADy}px)` }}>
            <Kicker top={KICKER_Y} tone="muted">
              <span style={{ opacity: ramp(frame, 96, 114) * (1 - kick1Out) }}>01 — DISPATCH</span>
            </Kicker>
            <Kicker top={KICKER_Y} tone="muted">
              <span style={{ opacity: kick2In }}>02 — BREAK</span>
            </Kicker>
            <Headline
              lines={["One line in.", "Three agents out."]}
              top={HEADLINE_Y}
              opacity={s2In * (1 - s2Out)}
              dy={(1 - s2In) * 60 - s2Out * 70}
            />
            <Headline
              lines={["One fails.", "The thread holds."]}
              top={HEADLINE_Y}
              opacity={s3In}
              dy={(1 - s3In) * 60}
            />
          </div>
        </div>
      )}

      {/* V3-4 product 01 */}
      {frame >= 336 && frame < 520 && (
        <div style={{ opacity: copy1In * (1 - copy1Out) }}>
          <div
            style={{ position: "absolute", inset: 0, transform: `translateY(${(1 - copy1In) * 30}px)` }}
          >
            <Kicker top={360} tone="green">
              PRODUCT UI — 01
            </Kicker>
            <Headline lines={["Every agent.", "One screen."]} size={84} top={410} />
            <div
              style={{
                position: "absolute",
                left: MARGIN,
                top: 620,
                fontFamily: v3fonts.mono,
                fontSize: 26,
                color: palette.textSecondary,
              }}
            >
              state · output · runtime
            </div>
          </div>
        </div>
      )}

      {/* V3-5 product 02 */}
      {frame >= 520 && frame < 640 && (
        <div style={{ opacity: copy2In * (1 - copy2Out) }}>
          <div
            style={{ position: "absolute", inset: 0, transform: `translateY(${(1 - copy2In) * 30}px)` }}
          >
            <Kicker top={560} tone="green">
              PRODUCT UI — 02
            </Kicker>
            <Headline lines={["Start.", "Instruct.", "Watch."]} size={62} top={620} />
            <div
              style={{
                position: "absolute",
                left: MARGIN,
                top: 860,
                fontFamily: v3fonts.mono,
                fontSize: 24,
                color: palette.textSecondary,
              }}
            >
              console · output
            </div>
          </div>
        </div>
      )}

      {/* V3-6 resolution */}
      {frame >= 650 && frame < 806 && (
        <div style={{ opacity: cHeadIn * (1 - cOut) }}>
          <div
            style={{
              position: "absolute",
              inset: 0,
              transform: `translateY(${(1 - cHeadIn) * 50 - cOut * 60}px)`,
            }}
          >
            <Kicker top={KICKER_Y} tone="muted">
              03 — RESOLUTION
            </Kicker>
            <Headline lines={["Send once.", "Watch everything."]} top={HEADLINE_Y} />
          </div>
        </div>
      )}

      {/* ============================ STRIP =================================== */}
      <InstructionStrip
        label={stripLabel.label}
        tone={stripLabel.tone}
        armed={armed}
        y={strip.y}
        opacity={strip.opacity}
      />

      {/* ============================ ENDCARD ================================= */}
      {frame >= 788 && (
        <div style={{ position: "absolute", inset: 0 }}>
          <div
            style={{
              position: "absolute",
              left: (1080 - 208) / 2,
              top: 640,
              width: 208,
              height: 208,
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
              top: 920,
              width: 1080,
              textAlign: "center",
              fontFamily: v3fonts.display,
              fontWeight: 700,
              fontSize: 88,
              letterSpacing: "0.01em",
              color: palette.text,
              opacity: wordIn,
            }}
          >
            CORTEX AI
          </div>
          <div
            style={{
              position: "absolute",
              left: (1080 - 480) / 2,
              top: 1080,
              width: 480 * ruleIn,
              height: 2,
              backgroundColor: palette.border,
            }}
          />
          <div
            style={{
              position: "absolute",
              left: 0,
              top: 1128,
              width: 1080,
              textAlign: "center",
              fontFamily: v3fonts.mono,
              fontWeight: 500,
              fontSize: 30,
              letterSpacing: "0.18em",
              color: palette.textSecondary,
              opacity: line1In,
            }}
          >
            NOT ANOTHER AI.
          </div>
          <div
            style={{
              position: "absolute",
              left: 0,
              top: 1188,
              width: 1080,
              textAlign: "center",
              fontFamily: v3fonts.mono,
              fontSize: 26,
              letterSpacing: "0.16em",
              color: palette.textSecondary,
              opacity: line2In * 0.75,
            }}
          >
            INTELLIGENCE, ORCHESTRATED.
          </div>
        </div>
      )}

      <Audio src={staticFile("audio/score-v3.wav")} />
    </AbsoluteFill>
  );
};
