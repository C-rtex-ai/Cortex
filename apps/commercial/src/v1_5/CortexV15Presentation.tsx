import React from "react";
import {
  AbsoluteFill,
  Audio,
  Sequence,
  staticFile,
  useVideoConfig,
  interpolate,
} from "remotion";
import { THEME } from "./theme";
import { Scene1Evolution } from "./scenes/Scene1Evolution";
import { Scene2Coordination } from "./scenes/Scene2Coordination";
import { Scene3Mechanics } from "./scenes/Scene3Mechanics";
import { Scene4ProductDemo } from "./scenes/Scene4ProductDemo";
import { Scene5Positioning } from "./scenes/Scene5Positioning";
import { Scene6BrandReveal } from "./scenes/Scene6BrandReveal";

/**
 * Cortex V1.5 Product Presentation
 * Master 9:16 Vertical Composition
 * 1080 x 1920 @ 30 FPS, 1350 frames (45.0 seconds)
 */
export const CortexV15Presentation: React.FC = () => {
  const { fps } = useVideoConfig();

  return (
    <AbsoluteFill
      style={{
        backgroundColor: THEME.colors.bg,
        fontFamily: THEME.fonts.body,
        color: THEME.colors.textPrimary,
        overflow: "hidden",
      }}
    >
      {/* ─────────────────────────────────────────────────────────────
          1. VISUAL SCENE SEQUENCES
          ───────────────────────────────────────────────────────────── */}
      {/* Scene 1: From Control to Chaos (0.0s - 7.0s / 210 frames) */}
      <Sequence durationInFrames={210} name="Scene 1: Evolution">
        <Scene1Evolution />
      </Sequence>

      {/* Scene 2: The Missing Dimension — Coordination (7.0s - 14.0s / 210 frames) */}
      <Sequence from={210} durationInFrames={210} name="Scene 2: Coordination">
        <Scene2Coordination />
      </Sequence>

      {/* Scene 3: The Four Verified Pillars (14.0s - 26.0s / 360 frames) */}
      <Sequence from={420} durationInFrames={360} name="Scene 3: Mechanics">
        <Scene3Mechanics />
      </Sequence>

      {/* Scene 4: Real System in Action (26.0s - 33.5s / 225 frames) */}
      <Sequence from={780} durationInFrames={225} name="Scene 4: Product Demo">
        <Scene4ProductDemo />
      </Sequence>

      {/* Scene 5: Architecture & Positioning (33.5s - 39.5s / 180 frames) */}
      <Sequence from={1005} durationInFrames={180} name="Scene 5: Positioning">
        <Scene5Positioning />
      </Sequence>

      {/* Scene 6: Brand Reveal & CTA (39.5s - 45.0s / 165 frames) */}
      <Sequence from={1185} durationInFrames={165} name="Scene 6: Brand Reveal">
        <Scene6BrandReveal />
      </Sequence>

      {/* ─────────────────────────────────────────────────────────────
          2. AUDIO TRACKS
          ───────────────────────────────────────────────────────────── */}
      {/* Dynamic Background Score with Audio Ducking during Narration */}
      <Audio
        src={staticFile("audio/score-v15.wav")}
        volume={(f) => {
          // Fade in at start
          if (f < 30) {
            return interpolate(f, [0, 30], [0, 0.65], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
            });
          }
          // Fade out at finish
          if (f > 1290) {
            return interpolate(f, [1290, 1345], [0.65, 0], {
              extrapolateLeft: "clamp",
              extrapolateRight: "clamp",
            });
          }
          // Ducking slightly during intense VO parts, dynamic breathing
          return 0.6;
        }}
      />

      {/* Voiceover Track 1: Scene 1 Intro (Frame 15) */}
      <Sequence from={15} durationInFrames={205} premountFor={fps} name="VO 1">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene1.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 2: Scene 2 Coordination (Frame 218) */}
      <Sequence from={218} durationInFrames={215} premountFor={fps} name="VO 2">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene2.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 3A: Scene 3 Runtimes & Tasks (Frame 428) */}
      <Sequence from={428} durationInFrames={165} premountFor={fps} name="VO 3A">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene3_runtimes.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 3B: Scene 3 MCP & Skills (Frame 598) */}
      <Sequence from={598} durationInFrames={175} premountFor={fps} name="VO 3B">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene3_mechanics.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 4: Scene 4 Product UI (Frame 788) */}
      <Sequence from={788} durationInFrames={180} premountFor={fps} name="VO 4">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene4_ui.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 5: Scene 5 Positioning (Frame 1012) */}
      <Sequence from={1012} durationInFrames={175} premountFor={fps} name="VO 5">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene5_positioning.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* Voiceover Track 6: Scene 6 Brand Tagline (Frame 1195) */}
      <Sequence from={1195} durationInFrames={150} premountFor={fps} name="VO 6">
        <Audio
          src={staticFile("audio/voiceover_v15/v15_scene6_brand.mp3")}
          volume={1.0}
        />
      </Sequence>
    </AbsoluteFill>
  );
};
