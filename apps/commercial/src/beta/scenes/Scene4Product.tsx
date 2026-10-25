import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate, Easing, staticFile } from "remotion";
import { COLORS } from "../theme";
import { Screen } from "../components/Screen";
import { typeStyles } from "../components/Text";

export const Scene4Product: React.FC = () => {
  const frame = useCurrentFrame();

  const contextOpacity = interpolate(frame, [30, 70], [0, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outCubic,
  });

  const contextY = (1 - contextOpacity) * 20;

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.bg, overflow: "hidden" }}>
      {/* A single real product shot - Cortex app in use */}
      <Screen
        src={staticFile("img/screen-agents.png")}
        x={60}
        y={80}
        width={960}
        height={1120}
        cropX={0}
        cropY={0}
        cropWidth={1}
        cropHeight={1}
        border={true}
      />

      {/* Product context line */}
      <div
        style={{
          position: "absolute", left: 80, top: 940,
          fontFamily: "'Space Grotesk', monospace", fontWeight: 500, fontSize: 15,
          letterSpacing: "0.06em", color: COLORS.text,
          opacity: contextOpacity, transform: "translateY(" + contextY + "px)",
        }}
      >
        Cortex desktop — real app, real agent CLIs
      </div>

      {/* Three agent cards visible */}
      <div style={{
        position: "absolute", left: 80, bottom: 120,
        display: "flex", gap: 14, flexDirection: "column",
      }}>
        <div style={{ fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: 12, color: COLORS.textSecondary }}>Agent · trace · Claude Code · READY</div>
        <div style={{ fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: 12, color: COLORS.accent }}>Agent · fix · Codex · BUSY</div>
        <div style={{ fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: 12, color: COLORS.textSecondary }}>Agent · test · OpenCode · READY</div>
      </div>

      {/* Grid background */}
      <div style={{
        position: "absolute", inset: 0, opacity: 0.02,
        backgroundImage: "linear-gradient(" + COLORS.border + " 1px, transparent 1px), linear-gradient(90deg, " + COLORS.border + " 1px, transparent 1px)",
        backgroundSize: "80px 80px",
      }} />
    </AbsoluteFill>
  );
};