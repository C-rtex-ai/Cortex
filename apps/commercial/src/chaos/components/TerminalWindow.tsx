import React from "react";
import { palette, fonts } from "../theme";

export interface TerminalLine {
  text: string;
  color?: string;
  isPrompt?: boolean;
}

export interface TerminalWindowProps {
  title?: string;
  status?: string;
  statusColor?: string;
  width?: number | string;
  height?: number | string;
  lines?: TerminalLine[];
  activeLine?: string;
  showCursor?: boolean;
  cursorChar?: string;
  style?: React.CSSProperties;
  children?: React.ReactNode;
  headerAccent?: string;
  folded?: boolean;
  foldAngle?: number;
  isOrganized?: boolean;
  badge?: string;
  isCloseTarget?: boolean;
}

export const TerminalWindow: React.FC<TerminalWindowProps> = ({
  title = "agent@cortex ~",
  status,
  statusColor = palette.terminalGreen,
  width = 520,
  height = 300,
  lines = [],
  activeLine,
  showCursor = false,
  cursorChar = "▋",
  style = {},
  children,
  headerAccent,
  folded = false,
  foldAngle = 0,
  isOrganized = false,
  badge,
  isCloseTarget = false,
}) => {
  return (
    <div
      style={{
        width,
        height,
        backgroundColor: palette.surface,
        borderRadius: 8,
        border: `1px solid ${isOrganized ? palette.brandGreenLight : palette.border}`,
        boxShadow: isOrganized
          ? `0 24px 60px rgba(0, 0, 0, 0.7), 0 0 0 1px ${palette.brandGreen}, 0 0 20px rgba(61, 214, 140, 0.15)`
          : `0 24px 50px rgba(0, 0, 0, 0.65), 0 0 0 1px ${palette.border}`,
        display: "flex",
        flexDirection: "column",
        overflow: "hidden",
        position: "relative",
        boxSizing: "border-box",
        transformOrigin: "center center",
        transform: folded ? `rotateY(${foldAngle}deg)` : undefined,
        ...style,
      }}
    >
      {/* Header bar */}
      <div
        style={{
          height: 34,
          backgroundColor: palette.surfaceElevated,
          borderBottom: `1px solid ${palette.border}`,
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "0 12px",
          userSelect: "none",
        }}
      >
        <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
          <div
            style={{
              width: 10,
              height: 10,
              borderRadius: "50%",
              backgroundColor: isCloseTarget ? "#FF3B30" : palette.terminalRed,
              boxShadow: isCloseTarget ? "0 0 8px #FF3B30" : "none",
            }}
          />
          <div
            style={{
              width: 10,
              height: 10,
              borderRadius: "50%",
              backgroundColor: palette.terminalYellow,
            }}
          />
          <div
            style={{
              width: 10,
              height: 10,
              borderRadius: "50%",
              backgroundColor: palette.terminalGreen,
            }}
          />
          {headerAccent && (
            <div
              style={{
                marginLeft: 6,
                width: 6,
                height: 6,
                borderRadius: "50%",
                backgroundColor: headerAccent,
              }}
            />
          )}
        </div>

        {/* Title */}
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 11,
            color: palette.textMuted,
            letterSpacing: "0.04em",
            whiteSpace: "nowrap",
            overflow: "hidden",
            textOverflow: "ellipsis",
            maxWidth: "60%",
            textAlign: "center",
          }}
        >
          {title}
        </div>

        {/* Right side: status or badge */}
        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          {status && (
            <div
              style={{
                display: "flex",
                alignItems: "center",
                gap: 5,
                backgroundColor: "rgba(0,0,0,0.4)",
                padding: "2px 7px",
                borderRadius: 4,
                border: `1px solid ${palette.border}`,
              }}
            >
              <div
                style={{
                  width: 5,
                  height: 5,
                  borderRadius: "50%",
                  backgroundColor: statusColor,
                }}
              />
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 9,
                  fontWeight: 600,
                  color: statusColor,
                  letterSpacing: "0.06em",
                }}
              >
                {status}
              </span>
            </div>
          )}
          {badge && (
            <span
              style={{
                fontFamily: fonts.mono,
                fontSize: 9,
                color: palette.textSubtle,
                border: `1px solid ${palette.border}`,
                padding: "1px 5px",
                borderRadius: 3,
              }}
            >
              {badge}
            </span>
          )}
        </div>
      </div>

      {/* Terminal content */}
      <div
        style={{
          flex: 1,
          padding: 14,
          fontFamily: fonts.mono,
          fontSize: 12,
          lineHeight: 1.6,
          color: palette.text,
          overflow: "hidden",
          display: "flex",
          flexDirection: "column",
          gap: 4,
        }}
      >
        {children ? (
          children
        ) : (
          <>
            {lines.map((line, idx) => (
              <div
                key={idx}
                style={{
                  display: "flex",
                  gap: 8,
                  alignItems: "baseline",
                  color: line.color || (line.isPrompt ? palette.brandAccent : palette.text),
                  opacity: 0.9,
                }}
              >
                {line.isPrompt && (
                  <span style={{ color: palette.textMuted, userSelect: "none" }}>
                    $
                  </span>
                )}
                <span>{line.text}</span>
              </div>
            ))}
            {activeLine !== undefined && (
              <div
                style={{
                  display: "flex",
                  gap: 8,
                  alignItems: "baseline",
                  color: palette.text,
                }}
              >
                <span style={{ color: palette.brandAccent, userSelect: "none" }}>
                  $
                </span>
                <span>{activeLine}</span>
                {showCursor && (
                  <span
                    style={{
                      color: palette.text,
                      marginLeft: -4,
                      animation: "none",
                    }}
                  >
                    {cursorChar}
                  </span>
                )}
              </div>
            )}
          </>
        )}
      </div>
    </div>
  );
};
