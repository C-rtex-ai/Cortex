import React from "react";
import { palette, fonts } from "../theme";

export interface TaskNodeProps {
  id: string;
  title: string;
  assignedAgent?: string;
  runtime?: string;
  status: "READY" | "RUNNING" | "COMPLETED" | "FAILED";
  attempt?: string;
  style?: React.CSSProperties;
}

export const TaskNode: React.FC<TaskNodeProps> = ({
  id,
  title,
  assignedAgent,
  runtime,
  status,
  attempt = "1/2",
  style = {},
}) => {
  const getStatusColor = () => {
    switch (status) {
      case "COMPLETED":
        return palette.terminalGreen;
      case "RUNNING":
        return palette.brandAccent;
      case "READY":
        return palette.terminalCyan;
      case "FAILED":
        return palette.terminalRed;
      default:
        return palette.textMuted;
    }
  };

  const statusColor = getStatusColor();

  return (
    <div
      style={{
        backgroundColor: palette.surfaceElevated,
        border: `1px solid ${status === "RUNNING" ? palette.brandAccent : palette.border}`,
        borderRadius: 8,
        padding: "14px 18px",
        display: "flex",
        flexDirection: "column",
        gap: 8,
        boxShadow: status === "RUNNING"
          ? `0 8px 24px rgba(61, 214, 140, 0.2), 0 0 0 1px ${palette.brandGreen}`
          : "0 6px 18px rgba(0,0,0,0.5)",
        ...style,
      }}
    >
      <div
        style={{
          display: "flex",
          justifyContent: "space-between",
          alignItems: "center",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 12,
              fontWeight: 700,
              color: palette.brandAccent,
            }}
          >
            {id}
          </span>
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 10,
              color: palette.textSubtle,
            }}
          >
            ATTEMPT {attempt}
          </span>
        </div>

        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 10,
            fontWeight: 600,
            color: statusColor,
            backgroundColor: "rgba(0,0,0,0.3)",
            padding: "2px 6px",
            borderRadius: 3,
            border: `1px solid ${palette.border}`,
          }}
        >
          {status}
        </div>
      </div>

      <div
        style={{
          fontFamily: fonts.sans,
          fontSize: 15,
          fontWeight: 600,
          color: palette.text,
        }}
      >
        {title}
      </div>

      {assignedAgent && (
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 8,
            fontFamily: fonts.mono,
            fontSize: 11,
            color: palette.textMuted,
            borderTop: `1px solid ${palette.border}`,
            paddingTop: 6,
          }}
        >
          <span>→ {assignedAgent}</span>
          {runtime && (
            <span
              style={{
                color: palette.textSubtle,
                fontSize: 10,
                border: `1px solid ${palette.border}`,
                padding: "0 4px",
                borderRadius: 2,
              }}
            >
              {runtime}
            </span>
          )}
        </div>
      )}
    </div>
  );
};
