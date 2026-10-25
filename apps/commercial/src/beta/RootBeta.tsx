import React from "react";
import { AbsoluteFill, useCurrentFrame, Easing, staticFile, Audio, Img } from "remotion";
import { COLORS } from "./theme";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Possibility } from "./scenes/Scene2Possibility";
import { Scene3Thesis } from "./scenes/Scene3Thesis";
import { Scene4Product } from "./scenes/Scene4Product";
import { Scene5Release } from "./scenes/Scene5Release";
import { Scene6CTA } from "./scenes/Scene6CTA";

// Beta launch ad — "multiple coding agents, coordinated toward one direction."
// Frame-accurate 30s timeline:
// S1: 0-60   "YOU'RE STILL USING ONE AGENT?"
// S2: 60-210 "What if your agents worked together?"
// S3: 210-360 "More agents. One direction."
// S4: 360-690 Product demo
// S5: 690-810 "The beta is open."
// S6: 810-900 "JOIN THE BETA"

export const RootBeta: React.FC = () => {
  const frame = useCurrentFrame();

  // ---------- SCENE 1: THE INTERRUPTION (0-60) ----------
  const s1Visible = frame >= 0 && frame < 60;
  const s1Opacity = frame < 60 ? 1 : 0;

  // ---------- SCENE 2: THE POSSIBILITY (60-210) ----------
  const s2Visible = frame >= 60 && frame < 210;
  const s2Opacity = frame < 210 ? 1 : 0;

  // ---------- SCENE 3: THE THESIS (210-360) ----------
  const s3Visible = frame >= 210 && frame < 360;
  const s3Opacity = frame < 360 ? 1 : 0;

  // ---------- SCENE 4: THE PRODUCT (360-690) ----------
  const s4Visible = frame >= 360 && frame < 690;
  const s4Opacity = frame < 690 ? 1 : 0;

  // ---------- SCENE 5: THE RELEASE (690-810) ----------
  const s5Visible = frame >= 690 && frame < 810;
  const s5Opacity = frame < 810 ? 1 : 0;

  // ---------- SCENE 6: THE CTA (810-900) ----------
  const s6Visible = frame >= 810 && frame < 900;
  const s6Opacity = frame < 900 ? 1 : 0;

  const EASING = Easing.linear;

  return (
    <AbsoluteFill
      style={{
        backgroundColor: "#0D0F0E",
        overflow: "hidden",
      }}
    >
      {/* SCENE 1 — THE INTERRUPTION */}
      <div style={{ position: "absolute", inset: 0, opacity: s1Opacity }}>
        <Scene1Opening />
      </div>

      {/* SCENE 2 — THE POSSIBILITY */}
      <div style={{ position: "absolute", inset: 0, opacity: s2Opacity }}>
        <Scene2Possibility />
      </div>

      {/* SCENE 3 — THE THESIS */}
      <div style={{ position: "absolute", inset: 0, opacity: s3Opacity }}>
        <Scene3Thesis />
      </div>

      {/* SCENE 4 — THE PRODUCT */}
      <div style={{ position: "absolute", inset: 0, opacity: s4Opacity }}>
        <Scene4Product />
      </div>

      {/* SCENE 5 — THE RELEASE */}
      <div style={{ position: "absolute", inset: 0, opacity: s5Opacity }}>
        <Scene5Release />
      </div>

      {/* SCENE 6 — THE CTA */}
      <div style={{ position: "absolute", inset: 0, opacity: s6Opacity }}>
        <Scene6CTA />
      </div>

      {/* AUDIO */}
      <Audio src={staticFile("audio/voiceover/narration_hook.mp3")} />

      {/* GLOBAL AUDIO MIX */}
      <Audio
        src={staticFile("audio/score-v3.wav")}
        volume={0.18}
        />
    </AbsoluteFill>
  );
};
