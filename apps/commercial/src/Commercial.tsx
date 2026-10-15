import { AbsoluteFill, Audio, Sequence, staticFile, useVideoConfig } from "remotion";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Fragmentation } from "./scenes/Scene2Fragmentation";
import { Scene3BrandTurn } from "./scenes/Scene3BrandTurn";
import { Scene4Product } from "./scenes/Scene4Product";
import { Scene5Converge } from "./scenes/Scene5Converge";
import { Scene6Statement } from "./scenes/Scene6Statement";
import { Scene7Endcard } from "./scenes/Scene7Endcard";
import { palette } from "./theme";

export const Commercial: React.FC = () => {
  const { fps } = useVideoConfig();

  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <Sequence
        name="1 · Opening"
        durationInFrames={105}
        premountFor={fps}
      >
        <Scene1Opening />
      </Sequence>
      <Sequence
        name="2 · Fragmentation"
        from={105}
        durationInFrames={105}
        premountFor={fps}
      >
        <Scene2Fragmentation />
      </Sequence>
      <Sequence
        name="3 · Brand turn"
        from={210}
        durationInFrames={120}
        premountFor={fps}
      >
        <Scene3BrandTurn />
      </Sequence>
      <Sequence
        name="4 · Product"
        from={330}
        durationInFrames={180}
        premountFor={fps}
      >
        <Scene4Product />
      </Sequence>
      <Sequence
        name="5 · One place"
        from={510}
        durationInFrames={150}
        premountFor={fps}
      >
        <Scene5Converge />
      </Sequence>
      <Sequence
        name="6 · Statement"
        from={660}
        durationInFrames={135}
        premountFor={fps}
      >
        <Scene6Statement />
      </Sequence>
      <Sequence
        name="7 · End card"
        from={795}
        durationInFrames={105}
        premountFor={fps}
      >
        <Scene7Endcard />
      </Sequence>

      <Audio src={staticFile("audio/score.wav")} />

      <AbsoluteFill
        style={{
          pointerEvents: "none",
          background:
            "radial-gradient(ellipse 78% 78% at 50% 50%, rgba(0,0,0,0) 60%, rgba(0,0,0,0.30) 100%)",
        }}
      />
    </AbsoluteFill>
  );
};
