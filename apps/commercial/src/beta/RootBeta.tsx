import React from "react";
import { AbsoluteFill, Sequence, staticFile, Audio } from "remotion";
import { Scene1Opening } from "./scenes/Scene1Opening";
import { Scene2Possibility } from "./scenes/Scene2Possibility";
import { Scene3Thesis } from "./scenes/Scene3Thesis";
import { Scene4Product } from "./scenes/Scene4Product";
import { Scene5Release } from "./scenes/Scene5Release";
import { Scene6CTA } from "./scenes/Scene6CTA";
import { VOICEOVER_TRACKS } from "./voiceover";

// Beta launch ad — "multiple coding agents, coordinated toward one direction."
// Frame-accurate 30s timeline (900 frames @ 30fps):
// S1: 0-60    "YOU'RE STILL USING ONE AGENT?"        voice 0.13-1.63s
// S2: 60-210  "What if your agents worked together?"  voice 2.33-3.83s
// S3: 210-360 "More agents. One direction."           voice 7.3-8.2 / 9.2-10.0s
// S4: 360-690 Product demo                            voice 17.6-20.3s (anchor only)
// S5: 690-810 "The beta is open."                     voice 23.53-24.63s
// S6: 810-900 "JOIN THE BETA" + cortex-ai.pntr.dev    voice 27.13-29.81s
//
// Each scene runs inside a Sequence so its internal animations use local frames
// (they are authored scene-relative). Narration timing lives in ./voiceover.ts.

const SCENES: Array<{
  name: string;
  from: number;
  durationInFrames: number;
  component: React.FC;
}> = [
  { name: "S1 · Hook", from: 0, durationInFrames: 60, component: Scene1Opening },
  { name: "S2 · Possibility", from: 60, durationInFrames: 150, component: Scene2Possibility },
  { name: "S3 · Thesis", from: 210, durationInFrames: 150, component: Scene3Thesis },
  { name: "S4 · Product", from: 360, durationInFrames: 330, component: Scene4Product },
  { name: "S5 · Release", from: 690, durationInFrames: 120, component: Scene5Release },
  { name: "S6 · CTA", from: 810, durationInFrames: 90, component: Scene6CTA },
];

export const RootBeta: React.FC = () => {
  return (
    <AbsoluteFill
      style={{
        backgroundColor: "#0D0F0E",
        overflow: "hidden",
      }}
    >
      {SCENES.map(({ name, from, durationInFrames, component: Scene }) => (
        <Sequence key={name} name={name} from={from} durationInFrames={durationInFrames}>
          <Scene />
        </Sequence>
      ))}

      {/* SCORE — dark electronic bed, ducked under narration by design.
          Regenerate with: node scripts/make-audio-beta.mjs */}
      <Audio src={staticFile("audio/score-beta.wav")} volume={0.28} />

      {/* VOICEOVER — beats and timing live in ./voiceover.ts.
          Swap the files there to insert the ElevenLabs takes without
          rebuilding the timeline. */}
      {VOICEOVER_TRACKS.map((track) => (
        <Sequence
          key={`${track.file}@${track.from}`}
          name={track.file.split("/").pop() ?? track.file}
          from={track.from}
        >
          <Audio
            src={staticFile(track.file)}
            startFrom={track.startFrom}
            endAt={track.endAt}
            volume={track.volume ?? 1}
          />
        </Sequence>
      ))}
    </AbsoluteFill>
  );
};
