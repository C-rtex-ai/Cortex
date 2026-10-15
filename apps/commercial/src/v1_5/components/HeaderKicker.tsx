import React from "react";
import { palette, fonts, SAFE } from "../theme";

export interface HeaderKickerProps {
  step: string;
  label: string;
  opacity?: number;
}

export const HeaderKicker: React.FC<HeaderKickerProps> = ({
  step,
  label,
  opacity = 1,
}) => {
  return (
    <div
      style={{
        position: "absolute",
        top: SAFE.top,
        left: SAFE.left,
        right: SAFE.right,
        display: "flex",
        flexDirection: "column",
        gap: 12,
        opacity,
        zIndex: 100,
      }}
    >
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          fontFamily: fonts.mono,
          fontSize: 14,
          letterSpacing: "0.18em",
          color: palette.brandAccent,
          textTransform: "uppercase",
          fontWeight: 600,
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <span>{step}</span>
          <span style={{ color: palette.textSubtle }}>/</span>
          <span>{label}</span>
        </div>
        <div
          style={{
            color: palette.textMuted,
            fontSize: 12,
            border: `1px solid ${palette.border}`,
            padding: "2px 8px",
            borderRadius: 4,
          }}
        >
          CORTEX V1.5
        </div>
      </div>
      <div
        style={{
          height: 1,
          width: "100%",
          backgroundColor: palette.border,
        }}
      />
    </div>
  );
};
