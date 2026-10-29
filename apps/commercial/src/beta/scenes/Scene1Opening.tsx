import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate } from "remotion";
import { COLORS } from "../theme";
import { Reveal, typeStyles } from "../components/Text";
import { Screen } from "../components/Screen";

export const Scene1Opening: React.FC = () => {
  const frame = useCurrentFrame();

  const integrityText = frame < 30 ? "PROCESSING" : "READY";

  return (
    <AbsoluteFill
      style={{
        backgroundColor: COLORS.bg,
        overflow: "hidden",
      }}
    >
      <Reveal start={0} duration={24} style={typeStyles.headline}>
        YOU'RE STILL USING ONE AGENT?
      </Reveal>

      <Screen
        src={staticFile("img/screen-processes.png")}
        x={60}
        y={340}
        width={820}
        height={460}
        cropX={0}
        cropY={0}
        cropWidth={0.75}
        cropHeight={1}
        border={true}
      />

      <div
        style={{
          position: "absolute",
          left: 60,
          top: 480,
          display: "flex",
          flexDirection: "column",
          gap: 6,
          opacity: interpolate(frame, [12, 36], [0, 1], { extrapolateLeft: "clamp", extrapolateRight: "clamp" }),
        }}
      >
        {[
          ["SYSTEM", "ready"],
          ["AGENT", "adept"],
          ["STATUS", "stopped"],
        ].map(([label, value]) => (
          <div key={label} style={{ display: "flex", gap: 10 }}>
            <div
              style={{
                fontFamily: "'Space Grotesk', monospace",
                fontWeight: 400,
                fontSize: 14,
                color: COLORS.textSecondary,
                width: 74,
              }}
            >
              {label}
            </div>
            <div
              style={{
                fontFamily: "'Space Grotesk', monospace",
                fontWeight: 500,
                fontSize: 14,
                color: COLORS.accent,
              }}
            >
              {value}
            </div>
          </div>
        ))}
      </div>

      <div
        style={{
          position: "absolute",
          bottom: 120,
          left: 80,
          right: 80,
          height: 1,
          backgroundColor: COLORS.border,
          opacity: 0.3,
        }}
      />

      <div
        style={{
          position: "absolute",
          right: 120,
          top: 100,
          opacity: interpolate(frame, [0, 30], [0, 1]),
        }}
      >
        <div
          style={{
            fontFamily: "'Space Grotesk', monospace",
            fontWeight: 400,
            fontSize: 11,
            color: COLORS.textSecondary,
            letterSpacing: "0.1em",
          }}
        >
          CLI INTEGRITY: {integrityText}
        </div>
      </div>
    </AbsoluteFill>
  );
};