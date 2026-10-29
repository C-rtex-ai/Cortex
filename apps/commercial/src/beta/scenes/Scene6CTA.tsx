import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate, Easing, staticFile } from "remotion";
import { COLORS } from "../theme";
import { Text, typeStyles } from "../components/Text";

export const Scene6CTA: React.FC = () => {
  const frame = useCurrentFrame();

  const logoOpacity = interpolate(frame, [0, 24], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const ctaOpacity = interpolate(frame, [0, 24], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const lineOpacity = interpolate(frame, [24, 60], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  // URL lands at scene-frames 24-54 (abs 27.8-28.8s), fully readable for the
  // last second while "Cortex AI." is spoken (28.89-29.81s).
  const urlOpacity = interpolate(frame, [24, 54], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const lineScale = 1 - (1 - ctaOpacity) * 0.2;
  const scaleStr = "scale(" + lineScale + ")";
  const lineWidth = interpolate(frame, [0, 36], [0, 600], { extrapolateLeft: "clamp", extrapolateRight: "clamp" });

  return (
    <AbsoluteFill
      style={{
        backgroundColor: COLORS.bg,
        overflow: "hidden",
      }}
    >
      {/* Cortex Logo */}
      <div
        style={{
          position: "absolute",
          top: 100,
          left: 80,
          width: 280,
          height: 80,
          backgroundImage: "url(" + staticFile("img/logo.png") + ")",
          backgroundSize: "contain",
          backgroundRepeat: "no-repeat",
          opacity: logoOpacity,
          filter: "grayscale(100%)",
        }}
      />

      {/* The CTA copy */}
      <div
        style={{
          position: "absolute",
          left: 80,
          top: 300,
          transformOrigin: "left center",
          opacity: ctaOpacity,
          transform: scaleStr,
        }}
      >
        <Text style={typeStyles.headline}>JOIN THE BETA</Text>
      </div>

      <div
        style={{
          position: "absolute",
          left: 80,
          top: 380,
          width: 2,
          height: lineWidth,
          backgroundColor: COLORS.accent,
          opacity: lineOpacity,
        }}
      />

      <div
        style={{
          position: "absolute",
          left: 80,
          top: 400,
          opacity: urlOpacity,
        }}
      >
        <Text style={{ ...typeStyles.body, color: COLORS.text }}>cortex-ai.pntr.dev</Text>
      </div>

      {/* Grid */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          opacity: 0.02,
          backgroundImage: `
            linear-gradient(${COLORS.border} 1px, transparent 1px),
            linear-gradient(90deg, ${COLORS.border} 1px, transparent 1px)
          `,
          backgroundSize: "80px 80px",
        }}
      />
    </AbsoluteFill>
  );
};