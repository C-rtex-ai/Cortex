import { AbsoluteFill, Audio, Sequence, staticFile } from "remotion";
import { R1Contradiction } from "./scenes/R1Contradiction";
import { R2Friction } from "./scenes/R2Friction";
import { R3Pause } from "./scenes/R3Pause";
import { R4Reframe } from "./scenes/R4Reframe";
import { R5Product } from "./scenes/R5Product";
import { R6Payoff } from "./scenes/R6Payoff";
import { R7Brand } from "./scenes/R7Brand";
import { palette } from "./theme";

// CORTEX AI — "NOT ANOTHER AI" creative reset V2.
// Vertical-native 1080×1920 editorial film. Hard cuts between scenes;
// motion lives inside scenes (wipes, stutters, snaps). No vignette.
export const Reset: React.FC = () => {
  return (
    <AbsoluteFill style={{ backgroundColor: palette.bg }}>
      <Sequence name="1 · Contradiction" durationInFrames={90}>
        <R1Contradiction />
      </Sequence>
      <Sequence name="2 · Friction" from={90} durationInFrames={150}>
        <R2Friction />
      </Sequence>
      <Sequence name="3 · Pause" from={240} durationInFrames={90}>
        <R3Pause />
      </Sequence>
      <Sequence name="4 · Reframe" from={330} durationInFrames={120}>
        <R4Reframe />
      </Sequence>
      <Sequence name="5 · Product" from={450} durationInFrames={180}>
        <R5Product />
      </Sequence>
      <Sequence name="6 · Payoff" from={630} durationInFrames={150}>
        <R6Payoff />
      </Sequence>
      <Sequence name="7 · Brand" from={780} durationInFrames={120}>
        <R7Brand />
      </Sequence>

      <Audio src={staticFile("audio/score-v2.wav")} />
    </AbsoluteFill>
  );
};
