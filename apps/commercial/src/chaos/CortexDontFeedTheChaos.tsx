import React, { useEffect } from "react";
import { AbsoluteFill, Audio, Sequence, staticFile, useVideoConfig } from "remotion";
import { palette } from "./theme";
import { initFonts } from "./fonts";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Multiplication } from "./scenes/Scene2Multiplication";
import { Scene3TabMonster } from "./scenes/Scene3TabMonster";
import { Scene4CortexTransformation } from "./scenes/Scene4CortexTransformation";
import { Scene5BrandReveal } from "./scenes/Scene5BrandReveal";

export const CortexDontFeedTheChaos: React.FC = () => {
  const { fps } = useVideoConfig();

  useEffect(() => {
    initFonts();
  }, []);

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      {/* 1. SCENE 1: ONE LITTLE TASK (0.0s - 4.5s) */}
      <Sequence
        name="1 · One Little Task"
        durationInFrames={135}
        premountFor={fps}
      >
        <Scene1Opening />
      </Sequence>

      {/* 2. SCENE 2: THE MULTIPLICATION (4.5s - 11.0s) */}
      <Sequence
        name="2 · The Multiplication"
        from={135}
        durationInFrames={195}
        premountFor={fps}
      >
        <Scene2Multiplication />
      </Sequence>

      {/* 3. SCENE 3: THE TAB MONSTER (11.0s - 18.5s) */}
      <Sequence
        name="3 · The Tab Monster"
        from={330}
        durationInFrames={225}
        premountFor={fps}
      >
        <Scene3TabMonster />
      </Sequence>

      {/* 4. SCENE 4: CORTEX TRANSFORMATION (18.5s - 27.0s) */}
      <Sequence
        name="4 · Cortex Transformation"
        from={555}
        durationInFrames={255}
        premountFor={fps}
      >
        <Scene4CortexTransformation />
      </Sequence>

      {/* 5. SCENE 5: BRAND REVEAL (27.0s - 35.0s) */}
      <Sequence
        name="5 · Brand Reveal"
        from={810}
        durationInFrames={240}
        premountFor={fps}
      >
        <Scene5BrandReveal />
      </Sequence>

      {/* --- MASTER SCORE & SOUND EFFECTS --- */}
      <Audio
        src={staticFile("audio/chaos-score.wav")}
        volume={0.88}
      />

      {/* --- SYNCHRONIZED NEURAL VOICEOVER NARRATION --- */}
      {/* "It started with one task." */}
      <Sequence from={40} durationInFrames={80} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene1_task.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* "Then one agent. Then another." */}
      <Sequence from={150} durationInFrames={115} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene2_agents.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* "Now you're managing a small army of very talented tabs." */}
      <Sequence from={360} durationInFrames={135} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene3_army.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* "And somehow, you're not building software." */}
      <Sequence from={480} durationInFrames={110} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene3_software.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* "Don't feed the chaos. Orchestrate it." */}
      <Sequence from={585} durationInFrames={125} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene4_orchestrate.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* "Cortex. Not another A.I." */}
      <Sequence from={840} durationInFrames={120} premountFor={fps}>
        <Audio
          src={staticFile("audio/voiceover/scene5_cortex.mp3")}
          volume={1.0}
        />
      </Sequence>

      {/* --- CINEMATIC VIGNETTE OVERLAY --- */}
      <AbsoluteFill
        style={{
          pointerEvents: "none",
          background:
            "radial-gradient(ellipse 75% 75% at 50% 50%, rgba(0,0,0,0) 65%, rgba(0,0,0,0.45) 100%)",
        }}
      />
    </AbsoluteFill>
  );
};
