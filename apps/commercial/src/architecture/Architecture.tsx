import React from "react";
import { AbsoluteFill, Audio, staticFile, useCurrentFrame } from "remotion";
import { DESIGN } from "./design";
import { BRAND_FROM } from "./timeline";
import { Monolith } from "./Monolith";
import { StaticBrandCard } from "./StaticBrandCard";

/**
 * Composition root: camera, monolith, audio and the brand card.
 *
 * Before BRAND_FROM the camera and the monolith are rendered; from that
 * frame onward the static brand card replaces them in a single hard cut.
 */
export const Architecture: React.FC = () => {
  const frame = useCurrentFrame();
  const showBrand = frame >= BRAND_FROM;
  return (
    <>
      <AbsoluteFill style={{ backgroundColor: DESIGN.background }} />
      {!showBrand && <Monolith />}
      {showBrand && <StaticBrandCard />}
      <Audio src={staticFile("audio/architecture-score.wav")} />
    </>
  );
};
