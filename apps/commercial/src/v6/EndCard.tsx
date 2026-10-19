import React from "react";
import { interpolate } from "remotion";
import { fonts, palette, ramp, ease } from "./theme";
import { T } from "./timeline";
import { BRAND, ENDCARD, SAFE_LEFT, SAFE_W, SIGNATURE } from "./layout";
import { CortexMark, Rule, Wipe } from "./ui";

/**
 * Signature and call to action.
 *
 * The first line arrives while the previous line of narration is still in the
 * air, so the statement is already readable when it is spoken. After the domain
 * lands nothing moves again: the last eight frames are held still so the address
 * can be read.
 */
export const EndCard: React.FC<{ frame: number }> = ({ frame }) => {
  const collapse = ramp(frame, T.collapse[0], T.collapse[1], ease.move);

  if (collapse <= 0) return null;

  const sigIn = [
    ramp(frame, T.moreIn[0], T.moreIn[1], ease.arrive),
    ramp(frame, T.directionIn[0], T.directionIn[1], ease.arrive),
  ];
  const markIn = ramp(frame, T.markIn[0], T.markIn[1], ease.arrive);
  const buildIn = ramp(frame, T.buildIn[0], T.buildIn[1], ease.arrive);
  const betaIn = ramp(frame, T.betaIn[0], T.betaIn[1], ease.snap);
  const domainIn = ramp(frame, T.domainIn[0], T.domainIn[1], ease.arrive);

  // The rules beside the mark draw outward from the centre.
  const ruleIn = ramp(frame, T.markIn[0] + 6, T.markIn[1] + 6, ease.arrive);

  const top = ENDCARD;

  return (
    <div style={{ position: "absolute", inset: 0, opacity: collapse, zIndex: 40 }}>
      {/* ---- the two signature lines ------------------------------------- */}
      {/* The wipe has to be *inside* a sized box: it clips to its own border
          box, and an absolutely positioned child contributes no height. */}
      {SIGNATURE.map((line, i) => {
        if (sigIn[i] <= 0) return null;
        return (
          <div
            key={line}
            style={{
              position: "absolute",
              left: SAFE_LEFT,
              width: SAFE_W,
              top: top.signature.top + i * top.signature.leading,
              transform: `translateY(${(1 - sigIn[i]) * 22 - i * 0}px)`,
            }}
          >
            <Wipe progress={sigIn[i]}>
              <div
                style={{
                  textAlign: "center",
                  fontFamily: fonts.display,
                  fontWeight: 700,
                  fontSize: top.signature.size,
                  lineHeight: 1,
                  letterSpacing: "-0.02em",
                  color: palette.text,
                  whiteSpace: "pre",
                }}
              >
                {line}
              </div>
            </Wipe>
          </div>
        );
      })}

      {/* ---- the mark ----------------------------------------------------- */}
      {/* A short rule either side of the wordmark, on its optical centre. */}
      <div
        style={{
          position: "absolute",
          left: 0,
          width: 1080,
          top: top.mark.wordTop + 36,
          opacity: markIn,
          zIndex: 12,
        }}
      >
        <Rule left={210} top={0} width={110 * ruleIn} height={2} color={palette.forest} />
        <Rule left={760} top={0} width={110 * ruleIn} height={2} color={palette.forest} />
      </div>
      <div style={{ opacity: markIn, transform: `translateY(${(1 - markIn) * 14}px)`, position: "relative", zIndex: 13 }}>
        <CortexMark size={top.mark.logo} left={540 - top.mark.logo / 2} top={top.mark.top} />
      </div>
      <div
        style={{
          position: "absolute",
          left: SAFE_LEFT,
          width: SAFE_W,
          top: top.mark.wordTop,
          textAlign: "center",
          fontFamily: fonts.display,
          fontWeight: 700,
          fontSize: top.mark.wordSize,
          letterSpacing: "0.3em",
          textIndent: "0.3em",
          color: palette.text,
          opacity: markIn,
          transform: `translateY(${(1 - markIn) * 10}px)`,
        }}
      >
        {BRAND.word}
      </div>

      {/* ---- the call to action ------------------------------------------- */}
      <div
        style={{
          position: "absolute",
          left: SAFE_LEFT,
          width: SAFE_W,
          top: top.build.top,
          textAlign: "center",
          fontFamily: fonts.display,
          fontWeight: 700,
          fontSize: top.build.size,
          letterSpacing: "0.01em",
          color: palette.textSecondary,
          opacity: buildIn,
          transform: `translateY(${(1 - buildIn) * 16}px)`,
          whiteSpace: "pre",
        }}
      >
        {BRAND.build}
      </div>

      <div
        style={{
          position: "absolute",
          left: 540 - top.beta.w / 2,
          top: top.beta.top,
          width: top.beta.w,
          height: top.beta.h,
          border: `1px solid ${palette.highlight}`,
          backgroundColor: palette.elevated,
          boxSizing: "border-box",
          display: "flex",
          alignItems: "center",
          justifyContent: "center",
          overflow: "hidden",
          opacity: betaIn,
          transform: `translateY(${(1 - betaIn) * 14}px)`,
        }}
      >
        <span
          style={{
            fontFamily: fonts.display,
            fontWeight: 700,
            fontSize: top.beta.size,
            letterSpacing: "0.06em",
            color: palette.text,
          }}
        >
          {BRAND.beta}
        </span>
        {/* light sweep across the plate on arrival */}
        <div
          style={{
            position: "absolute",
            left: 0,
            top: 0,
            width: top.beta.w,
            height: top.beta.h,
            background:
              "linear-gradient(105deg, rgba(163,214,177,0) 30%, rgba(163,214,177,0.20) 50%, rgba(163,214,177,0) 70%)",
            transform: `translateX(${interpolate(betaIn, [0, 1], [-120, 120])}%)`,
            opacity: betaIn < 1 ? 1 : 0,
          }}
        />
      </div>

      <div
        style={{
          position: "absolute",
          left: SAFE_LEFT,
          width: SAFE_W,
          top: top.domain.top,
          textAlign: "center",
          opacity: domainIn,
        }}
      >
        <Wipe progress={domainIn}>
          <a
            href={BRAND.url}
            target="_blank"
            rel="noreferrer"
            style={{
              fontFamily: fonts.mono,
              fontWeight: 500,
              fontSize: top.domain.size,
              letterSpacing: "0.1em",
              color: palette.lightGreen,
              textDecoration: "none",
            }}
          >
            {BRAND.domain}
          </a>
        </Wipe>
      </div>

      {/* Base rule that grounds the lockup. */}
    </div>
  );
};
