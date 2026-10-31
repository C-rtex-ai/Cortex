import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate, Easing } from "remotion";
import { COLORS } from "../theme";
import { Text, Fade } from "../components/Text";
import { typeStyles } from "../components/Text";

export const Scene3Thesis: React.FC = () => {
  const frame = useCurrentFrame();

  // Voice sync: "More agents." is spoken at scene-frames 9-37 (abs 7.3-8.22s),
  // "One direction." at scene-frames 66-90 (abs 9.2-10.01s). The second line
  // and the accent rule land with the narration.
  const line1Progress = interpolate(frame, [0, 40], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const line2Progress = interpolate(frame, [62, 92], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const accentLineProgress = interpolate(frame, [96, 130], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  const line1Y = (1 - line1Progress) * 60;
  const line2Y = (1 - line2Progress) * 60;
  const lineWidth = interpolate(frame, [96, 130], [0, 600], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing: Easing.outCubic,
  });

  return (
    <AbsoluteFill
      style={{
        backgroundColor: COLORS.bg,
        overflow: "hidden",
      }}
    >
      {/* MAJOR TYPOGRAPHIC COMPOSITION */}
      <div
        style={{
          position: "absolute",
          left: 80,
          top: 280,
          transformOrigin: "left center",
          opacity: line1Progress,
          transform: `translateY(${line1Y}px)`,
        }}
      >
        <Text style={typeStyles.headline}>MORE AGENTS.</Text>
      </div>

      <div
        style={{
          position: "absolute",
          left: 80,
          top: 520,
          transformOrigin: "left center",
          opacity: line2Progress,
          transform: `translateY(${line2Y}px)`,
        }}
      >
        <Text style={{ ...typeStyles.headline, color: COLORS.accent }}>
          ONE DIRECTION.
        </Text>
      </div>

      {/* ACCENT LINE - THE UNIFYING ELEMENT */}
      <div
        style={{
          position: "absolute",
          left: 80,
          top: 480,
          width: lineWidth,
          height: 3,
          backgroundColor: COLORS.accent,
          opacity: accentLineProgress,
        }}
      />

      {/* SUBTLE CODE FRAGMENTS - BACKGROUND TEXTURE */}
      <Fade start={80} duration={40} out={140} outDuration={20}>
        <div
          style={{
            position: "absolute",
            right: 60,
            top: 300,
            fontFamily: "'Space Grotesk', monospace",
            fontWeight: 400,
            fontSize: 11,
            color: COLORS.textSecondary,
            opacity: 0.15,
            whiteSpace: "pre",
            lineHeight: 1.6,
          }}
        >
          {"const objective = createObjective({\n  tasks: [\n    { agent: 'trace', ... },\n    { agent: 'fix', dependsOn: ['trace'] },\n    { agent: 'test', dependsOn: ['trace'] }\n  ]\n});"}
        </div>
      </Fade>

      <Fade start={100} duration={40} out={140} outDuration={20}>
        <div
          style={{
            position: "absolute",
            right: 60,
            bottom: 180,
            fontFamily: "'Space Grotesk', monospace",
            fontWeight: 400,
            fontSize: 11,
            color: COLORS.textSecondary,
            opacity: 0.12,
            whiteSpace: "pre",
            lineHeight: 1.6,
          }}
        >
          {"// Cortex runs each task on its\n// assigned agent in dependency order.\n// Results propagate automatically."}
        </div>
      </Fade>

      {/* GRID BACKGROUND */}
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