import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate, Easing } from "remotion";
import { COLORS } from "../theme";
import { Text, typeStyles } from "../components/Text";

export const Scene5Release: React.FC = () => {
  const frame = useCurrentFrame();

  const scaleIn = interpolate(frame, [0, 36], [0.7, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outBack,
  });

  const textOpacity = interpolate(frame, [0, 24], [0, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outCubic,
  });

  const transform = "scale(" + scaleIn + ")";

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.bg, overflow: "hidden" }}>
      <div style={{
        position: "absolute", inset: 0,
        display: "flex", flexDirection: "column", alignItems: "center", justifyContent: "center",
      }}>
        <div style={{ opacity: textOpacity, transform: transform }}>
          <Text style={typeStyles.headline}>The beta is open.</Text>
        </div>
      </div>
    </AbsoluteFill>
  );
};