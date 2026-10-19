import React from "react";
import { palette, ramp, ease } from "./theme";
import { T } from "./timeline";
import { BENEFIT, BENEFIT_COPY, SAFE_LEFT, SAFE_W } from "./layout";

/**
 * The three benefits, one at a time.
 *
 * Each headline is answered by the panels underneath rather than sitting alone:
 * the rails advance for the first, the alignment line sweeps for the second,
 * and the panel internals reorder for the third. Only one is ever on screen, so
 * the reader is never asked to parse a slogan next to a full sentence.
 *
 * Every line is set left at BENEFIT.x, which is the same x the agent panels
 * occupy, so the headline reads as a caption to the stage rather than a title
 * floating over it. It also keeps the type clear of the spine rail at x=120.
 *
 * A copy headline and a spoken line never run at the same moment — each
 * headline lands on the breath before its narration, which keeps the eye and
 * the ear from competing.
 */
export const Benefits: React.FC<{ frame: number }> = ({ frame }) => (
  <>
    {BENEFIT_COPY.map((copy, i) => {
      const { in: on, out: off } = T.benefits[i];
      const tIn = ramp(frame, on[0], on[1], ease.arrive);
      const tOut = ramp(frame, off[0], off[1], ease.move);
      const opacity = tIn * (1 - tOut);
      if (opacity <= 0.002) return null;

      // Both lines are written left to right, then the whole block leaves.
      const clip = tOut * 100;
      const offset = BENEFIT.x - SAFE_LEFT;

      return (
        <div
          key={copy}
          style={{
            position: "absolute",
            left: SAFE_LEFT,
            width: SAFE_W,
            top: BENEFIT.top,
            opacity,
            zIndex: 34,
          }}
        >
          {/* index row — the number and a rule that draws beside it, so the
              accent costs no extra vertical space between plate and panel */}
          <div
            style={{
              position: "absolute",
              left: offset,
              top: -BENEFIT.tagAbove,
              display: "flex",
              alignItems: "center",
              gap: 14,
            }}
          >
            <span
              style={{
                fontFamily: "'JetBrains Mono', monospace",
                fontSize: 16,
                letterSpacing: "0.2em",
                color: palette.highlight,
                transform: `translateX(${(1 - tIn) * -12}px)`,
              }}
            >
              {`0${i + 1} / 03`}
            </span>
            <span
              style={{
                width: 120 * tIn * (1 - tOut),
                height: 1,
                backgroundColor: palette.highlight,
                opacity: 0.55,
              }}
            />
          </div>

          <div
            style={{
              position: "absolute",
              left: offset,
              fontFamily: "'Space Grotesk', sans-serif",
              fontWeight: 700,
              fontSize: BENEFIT.size,
              lineHeight: 0.98,
              letterSpacing: "-0.015em",
              color: palette.text,
              whiteSpace: "pre",
              clipPath: `inset(0 ${clip}% 0 0)`,
              transform: `translateY(${(1 - tIn) * 20 - tOut * 22}px)`,
            }}
          >
            {copy.split(" ").map((word) => (
              <div key={word}>{word}</div>
            ))}
          </div>
        </div>
      );
    })}
  </>
);
