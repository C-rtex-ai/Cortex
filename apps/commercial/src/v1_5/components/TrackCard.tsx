import React from "react";
import { palette, fonts } from "../theme";

export interface TrackCardProps {
  runtime: string;
  agentName: string;
  pid: string;
  status: "READY" | "BUSY" | "STOPPED" | "ORCHESTRATED" | "RUNNING";
  statusColor?: string;
  logLine: string;
  metrics?: string;
  isIsolated?: boolean;
  highlight?: boolean;
  style?: React.CSSProperties;
}

export const TrackCard: React.FC<TrackCardProps> = ({
  runtime,
  agentName,
  pid,
  status,
  statusColor = palette.terminalGreen,
  logLine,
  metrics = "MEM: 142MB · CPU: 1.2%",
  isIsolated = false,
  highlight = false,
  style = {},
}) => {
  return (
    <div
      style={{
        backgroundColor: palette.surface,
        border: `1px solid ${highlight ? palette.brandGreenLight : palette.border}`,
        borderRadius: 8,
        padding: "16px 20px",
        display: "flex",
        flexDirection: "column",
        gap: 12,
        boxShadow: highlight
          ? `0 12px 30px rgba(0, 0, 0, 0.7), 0 0 0 1px ${palette.brandGreen}`
          : "0 8px 24px rgba(0, 0, 0, 0.5)",
        position: "relative",
        overflow: "hidden",
        ...style,
      }}
    >
      {/* Top Header */}
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <div
            style={{
              width: 8,
              height: 8,
              borderRadius: "50%",
              backgroundColor: statusColor,
              boxShadow: `0 0 8px ${statusColor}`,
            }}
          />
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 14,
              fontWeight: 600,
              color: palette.text,
            }}
          >
            {agentName}
          </span>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 11,
              color: palette.textMuted,
              border: `1px solid ${palette.border}`,
              padding: "1px 6px",
              borderRadius: 3,
            }}
          >
            {runtime}
          </span>
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 11,
              color: palette.textSubtle,
            }}
          >
            {pid}
          </span>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 10,
              fontWeight: 600,
              color: statusColor,
              backgroundColor: "rgba(0,0,0,0.4)",
              padding: "2px 6px",
              borderRadius: 3,
              border: `1px solid ${palette.border}`,
            }}
          >
            {status}
          </span>
        </div>
      </div>

      {/* Terminal Output snippet */}
      <div
        style={{
          backgroundColor: palette.surfaceSubtle,
          borderRadius: 4,
          padding: "10px 14px",
          fontFamily: fonts.mono,
          fontSize: 12,
          color: palette.textMuted,
          lineHeight: 1.5,
          border: `1px solid ${palette.border}`,
          whiteSpace: "nowrap",
          overflow: "hidden",
          textOverflow: "ellipsis",
        }}
      >
        <span style={{ color: palette.brandAccent, marginRight: 6 }}>$</span>
        {logLine}
      </div>

      {/* Bottom telemetry or isolation notice */}
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
          fontFamily: fonts.mono,
          fontSize: 11,
          color: palette.textSubtle,
        }}
      >
        <span>{metrics}</span>
        {isIsolated && (
          <span style={{ color: palette.terminalYellow }}>
            [ISOLATED TRACK · NO COORDINATION]
          </span>
        )}
      </div>
    </div>
  );
};
