import React from "react";
import { staticFile, Img } from "remotion";
import { fonts, palette, ramp, mix, ease } from "./theme";
import { T } from "./timeline";
import { BRAND, CHIP, COMMAND_GROUPS, RULE, SAFE_LEFT, SAFE_W } from "./layout";

const BLINK = 16;

/**
 * The opening cursor, the command, and the plate that carries the brand.
 *
 * One element owns all three states so the hand-off is a single transform: the
 * command types in on the rule at the centre of frame, the Enter flash confirms
 * it, and the whole block contracts and rises to become the plate that later
 * signs off as CORTEX.
 */
export const MissionPlate: React.FC<{ frame: number }> = ({ frame }) => {
  const rise = ramp(frame, T.chipRise[0], T.chipRise[1], ease.move);

  // Everything below is derived from the same `rise`, so the command, the plate
  // around it and its underline travel as one block. If the plate had a fixed
  // geometry the type would appear to fly up into a bar that was already
  // sitting at the top of frame.
  const y = mix(RULE.y - 34, CHIP.y + 15, rise);
  const fontSize = mix(40, 22, rise);
  const plateW = mix(CHIP.commandW, CHIP.plateW, rise);
  const plateH = mix(CHIP.commandH, CHIP.h, rise);
  const plateTop = mix(RULE.y - 46, CHIP.y, rise);
  const ruleGrow = ramp(frame, T.ruleGrow[0], T.ruleGrow[1], ease.arrive);
  const ruleW = mix(RULE.w, plateW, ruleGrow);
  const ruleY = mix(RULE.y + 24, CHIP.y + CHIP.h - 1, rise);

  // Which groups of the command are on screen.
  const visible: { text: string; t: number }[] = [];
  COMMAND_GROUPS.forEach((g, i) => {
    const start = T.typeGroups[i];
    if (frame >= start) visible.push({ text: g, t: ramp(frame, start, start + 4, ease.arrive) });
  });

  const typed = visible.length === COMMAND_GROUPS.length && frame >= T.typeEnd;
  const blinkOn = Math.floor(frame / (BLINK / 2)) % 2 === 0;
  const caretOn = frame < T.enter ? blinkOn : false;

  const flash = ramp(frame, T.ruleFlash[0], T.ruleFlash[0] + 4, ease.snap);
  const flashBack = 1 - ramp(frame, T.ruleFlash[0] + 6, T.ruleFlash[1]);
  const ruleColor =
    flash * flashBack > 0.02
      ? flash * flashBack > 0.6
        ? palette.lightGreen
        : palette.highlight
      : palette.border;

  // The plate surface materialises only as the block arrives, so the command
  // does not appear to fly up into a plate that was already there.
  const plate = ramp(frame, T.chipRise[0] + 8, T.chipRise[1], ease.arrive);
  const commandOut = ramp(frame, T.cortexIn[0], T.cortexIn[0] + 10);
  const lockupIn = ramp(frame, T.cortexIn[0] + 6, T.cortexIn[1], ease.arrive);
  const plateOut = ramp(frame, 450, 466);

  return (
    <>
      {/* plate surface — same block as the command, so it carries it upward */}
      <div
        style={{
          position: "absolute",
          left: CHIP.cx - plateW / 2,
          top: plateTop,
          width: plateW,
          height: plateH,
          border: `1px solid ${palette.border}`,
          backgroundColor: palette.surface,
          boxSizing: "border-box",
          opacity: plate * (1 - plateOut),
          zIndex: 18,
        }}
      />
      {/* opening pulse crossing the short rule */}
      {frame < T.typeGroups[0] ? (
        <div
          style={{
            position: "absolute",
            left: RULE.cx - RULE.w / 2,
            top: ruleY,
            width: RULE.w,
            height: RULE.h,
            backgroundColor: palette.border,
            zIndex: 17,
          }}
        >
          <div
            style={{
              position: "absolute",
              left: `${ramp(frame, T.openingPulse[0], T.openingPulse[1], ease.move) * 100}%`,
              top: -2,
              width: 34,
              height: RULE.h + 4,
              backgroundColor: palette.highlight,
            }}
          />
        </div>
      ) : null}
      {/* the command's underline */}
      {frame >= T.typeGroups[0] ? (
        <div
          style={{
            position: "absolute",
            left: CHIP.cx - ruleW / 2,
            top: ruleY,
            width: ruleW,
            height: RULE.h,
            backgroundColor: ruleColor,
            opacity: (1 - commandOut * 0.7) * (1 - plateOut),
            zIndex: 17,
          }}
        />
      ) : null}

      {/* the opening cursor, before the command begins to type */}
      {frame < T.typeGroups[0] ? (
        <div
          style={{
            position: "absolute",
            left: SAFE_LEFT,
            width: SAFE_W,
            top: RULE.y - 34,
            textAlign: "center",
            opacity: ramp(frame, T.cursorIn[0], T.cursorIn[1]),
            zIndex: 19,
          }}
        >
          <span
            style={{
              display: "inline-block",
              width: 22,
              height: 46,
              backgroundColor: blinkOn ? palette.text : "transparent",
            }}
          />
        </div>
      ) : null}

      {/* command text */}
      {frame >= T.typeGroups[0] && commandOut < 1 ? (
        <div
          style={{
            position: "absolute",
            left: SAFE_LEFT,
            width: SAFE_W,
            top: y,
            textAlign: "center",
            opacity: (1 - commandOut) * (1 - plateOut),
            fontFamily: fonts.mono,
            fontWeight: 500,
            fontSize,
            letterSpacing: "0.01em",
            color: palette.text,
            whiteSpace: "pre",
            zIndex: 19,
          }}
        >
          {visible.map((v, i) => (
            <span key={COMMAND_GROUPS[i]} style={{ opacity: 0.35 + 0.65 * v.t }}>
              {v.text}
              {i < visible.length - 1 ? " " : ""}
            </span>
          ))}
          {caretOn ? (
            <span
              style={{
                display: "inline-block",
                width: Math.max(10, fontSize * 0.5),
                height: fontSize * 0.92,
                marginLeft: 6,
                backgroundColor: typed ? palette.lightGreen : palette.text,
                transform: "translateY(2px)",
              }}
            />
          ) : null}
        </div>
      ) : null}

      {/* CORTEX lockup */}
      {lockupIn > 0.001 && plateOut < 1 ? (
        <div
          style={{
            position: "absolute",
            left: CHIP.cx - 220,
            top: CHIP.y,
            width: 440,
            height: CHIP.h,
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
            gap: 15,
            opacity: lockupIn * (1 - plateOut),
            transform: `translateY(${(1 - lockupIn) * 8}px)`,
            zIndex: 19,
          }}
        >
          <Img
            src={staticFile("img/logo.png")}
            width={30}
            height={30}
            alt=""
            style={{ display: "block" }}
          />
          <span
            style={{
              fontFamily: fonts.display,
              fontWeight: 700,
              fontSize: 27,
              letterSpacing: "0.24em",
              textIndent: "0.24em",
              color: palette.text,
              lineHeight: 1,
            }}
          >
            {BRAND.word}
          </span>
          {/* short green rule under the lockup, the plate's accent */}
          <div
            style={{
              position: "absolute",
              left: 220 - 34,
              top: 45,
              width: 68,
              height: 2,
              backgroundColor: palette.highlight,
              opacity: 0.5 + 0.5 * Math.sin(frame / 9),
            }}
          />
        </div>
      ) : null}
    </>
  );
};
