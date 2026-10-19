import React from "react";
import { AbsoluteFill, Audio, Img, Sequence, interpolate, staticFile, useCurrentFrame } from "remotion";
import { fonts, palette, ramp, ease } from "./theme";
import {
  DURATION,
  SFX_GAIN,
  SCORE_BASE,
  SCORE_SHAPE,
  VOICE,
  VOICE_DUCK,
  VOICE_GAIN,
  voiceActive,
} from "./timeline";
import { MissionPlate } from "./MissionPlate";
import { Spine } from "./Spine";
import { Stage } from "./Stage";
import { Benefits } from "./Benefits";
import { EndCard } from "./EndCard";
import { TechnicalGrid, Vignette } from "./ui";

/**
 * CORTEX -- "MORE AGENTS. ONE DIRECTION."
 *
 * Thirty seconds, vertical, 900 frames at 30 fps.
 *
 * The score sits at a fixed base level and is shaped by one macro envelope:
 * it climbs through the agents, holds a defined rhythm through the benefits,
 * drops into near-silence for twelve frames before the reveal, peaks through
 * the dashboard and resolves cleanly under the call to action. A per-line duck
 * then keeps the voice in front whenever it is speaking. Everything is applied
 * as a frame callback so the mix is deterministic and reproducible.
 */
const scoreVolume = (frame: number): number => {
  const shape = interpolate(
    frame,
    SCORE_SHAPE.map((k) => k[0]),
    SCORE_SHAPE.map((k) => k[1]),
    { extrapolateLeft: "clamp", extrapolateRight: "clamp" },
  );
  const duck = 1 - (1 - VOICE_DUCK) * voiceActive(frame);
  return SCORE_BASE * shape * duck;
};

export const MoreAgentsOneDirection: React.FC = () => {
  const frame = useCurrentFrame();

  // The dashboard does not cut away: it retracts into its own rules first.
  const collapse = ramp(frame, 686, 700, ease.move);
  const stageOpacity = 1 - ramp(frame, 690, 701, ease.move);

  // Grain plate shimmers on twos, like film rather than a static overlay.
  const grainShift = Math.floor(frame / 2);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        fontFamily: fonts.ui,
        color: palette.text,
        overflow: "hidden",
      }}
    >
      <TechnicalGrid opacity={0.45} />
      <Vignette />

      {/* --- act 1-2: the plate, the spine, the agents, the dashboard ------- */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          transform: `scaleY(${1 - 0.97 * collapse})`,
          transformOrigin: "50% 54%",
          opacity: stageOpacity,
        }}
      >
        <Spine frame={frame} />
        <Stage frame={frame} />
        <MissionPlate frame={frame} />
      </div>

      {/* --- act 3: benefits ride above the panels --------------------------- */}
      <Benefits frame={frame} />

      {/* --- act 4: signature and call to action ----------------------------- */}
      <EndCard frame={frame} />

      {/* --- film grain ------------------------------------------------------ */}
      <Img
        src={staticFile("img/grain-v6.png")}
        style={{
          position: "absolute",
          left: -160,
          top: -160,
          width: 1400,
          height: 2240,
          opacity: 0.05,
          mixBlendMode: "overlay",
          transform: `translate(${(grainShift * 37) % 64}px, ${(grainShift * 53) % 64}px)`,
          pointerEvents: "none",
          zIndex: 60,
        }}
      />

      {/* --- sound ------------------------------------------------------------ */}
      <Audio src={staticFile("audio/score-v6.wav")} volume={scoreVolume} />
      <Audio src={staticFile("audio/sfx-v6.wav")} volume={SFX_GAIN} />
      {VOICE.map((line) => (
        <Sequence key={line.id} from={line.at} durationInFrames={line.dur} name={`VO · ${line.id}`}>
          <Audio src={staticFile(`audio/voiceover_v6/trim/${line.file}.wav`)} volume={VOICE_GAIN} />
        </Sequence>
      ))}
      {/* Explicit bound so the composition cannot drift from the film length. */}
      <div style={{ position: "absolute", width: 1, height: 1, top: DURATION, opacity: 0 }} />
    </AbsoluteFill>
  );
};
