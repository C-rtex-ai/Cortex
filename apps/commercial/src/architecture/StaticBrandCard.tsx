import React from "react";
import { AbsoluteFill, Img, staticFile } from "remotion";
import { DESIGN } from "./design";

/**
 * The static brand end card.
 *
 * Rendered only after the hard cut (frame BRAND_FROM). It is completely
 * static — no animation, no opacity ramps, no transitions.
 */

const LOGO_SIZE = 200;

export const StaticBrandCard: React.FC = () => (
  <AbsoluteFill style={{ backgroundColor: DESIGN.background }}>
    <div
      style={{
        position: "absolute",
        left: (1080 - LOGO_SIZE) / 2,
        top: 540,
        width: LOGO_SIZE,
        height: LOGO_SIZE,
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
        width: "100%",
        textAlign: "center",
        fontFamily: "'Inter', sans-serif",
        fontWeight: 700,
        fontSize: 104,
        letterSpacing: "0.06em",
        color: DESIGN.text,
      }}
    >
      CORTEX
    </div>

    <div
      style={{
        position: "absolute",
        left: 0,
        top: 1030,
        width: "100%",
        textAlign: "center",
        fontFamily: "'Inter', sans-serif",
        fontWeight: 500,
        fontSize: 30,
        letterSpacing: "0.18em",
        color: DESIGN.text,
      }}
    >
      INTELLIGENCE, <span style={{ color: DESIGN.accent }}>ORCHESTRATED.</span>
    </div>
  </AbsoluteFill>
);
