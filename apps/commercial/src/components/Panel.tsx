import type { CSSProperties } from "react";
import { palette } from "../theme";

type PanelProps = {
  label: string;
  status?: string;
  bars?: number[];
  width: number;
  height: number;
  style?: CSSProperties;
};

export const Panel: React.FC<PanelProps> = ({
  label,
  status,
  bars,
  width,
  height,
  style,
}) => {
  return (
    <div
      style={{
        position: "absolute",
        boxSizing: "border-box",
        width,
        height,
        padding: 26,
        display: "flex",
        flexDirection: "column",
        justifyContent: "space-between",
        backgroundColor: palette.surface,
        border: `1px solid ${palette.border}`,
        borderRadius: 6,
        ...style,
      }}
    >
      <div
        style={{
          display: "flex",
          alignItems: "center",
          gap: 14,
        }}
      >
        <div
          style={{
            width: 10,
            height: 10,
            borderRadius: 5,
            backgroundColor: status ? palette.healthy : palette.textSecondary,
          }}
        />
        <div
          style={{
            fontFamily: "'JetBrains Mono', monospace",
            fontWeight: 500,
            fontSize: 26,
            letterSpacing: "0.14em",
            color: palette.text,
          }}
        >
          {label}
        </div>
        {status ? (
          <div
            style={{
              marginLeft: "auto",
              fontFamily: "'JetBrains Mono', monospace",
              fontWeight: 400,
              fontSize: 22,
              letterSpacing: "0.14em",
              color: palette.healthy,
            }}
          >
            {status}
          </div>
        ) : null}
      </div>
      <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
        {(bars ?? []).map((widthPercent, index) => (
          <div
            key={index}
            style={{
              width: `${widthPercent}%`,
              height: 10,
              borderRadius: 5,
              backgroundColor: palette.border,
            }}
          />
        ))}
      </div>
    </div>
  );
};
