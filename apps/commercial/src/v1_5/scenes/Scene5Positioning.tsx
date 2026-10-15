import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";
import { HeaderKicker } from "../components/HeaderKicker";

export const Scene5Positioning: React.FC = () => {
  const frame = useCurrentFrame();

  // Entrance
  const kickerOpacity = animate(frame, 0, 20, [0, 1], ease.arrive);
  const headline1Opacity = animate(frame, 5, 25, [0, 1], ease.arrive);
  const headline1Y = animate(frame, 5, 30, [25, 0], ease.arrive);

  // Transition to "TO COORDINATED WORK" at frame 60
  const isSecondLine = frame >= 60;
  const headline2Opacity = animate(frame, 60, 80, [0, 1], ease.arrive);
  const headline2Y = animate(frame, 60, 85, [25, 0], ease.arrive);

  // Convergence Diagram progress
  const diagramOpacity = animate(frame, 20, 50, [0, 1], ease.arrive);
  const linesDraw = animate(frame, 40, 90, [0, 1], ease.smooth);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        overflow: "hidden",
      }}
    >
      {/* Background digital grid */}
      <div
        style={{
          position: "absolute",
          inset: 0,
          backgroundImage: `
            linear-gradient(to right, rgba(49, 92, 70, 0.2) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(49, 92, 70, 0.2) 1px, transparent 1px)
          `,
          backgroundSize: "60px 60px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(ellipse 80% 80% at 50% 50%, black 40%, transparent 90%)",
        }}
      />

      {/* Header kicker */}
      <HeaderKicker step="05" label="THE SHIFT" opacity={kickerOpacity} />

      {/* Main Positioning Headline */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 50,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 12,
          zIndex: 50,
        }}
      >
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 54,
            fontWeight: 700,
            color: isSecondLine ? palette.textMuted : palette.text,
            letterSpacing: "-0.03em",
            lineHeight: 1.05,
            opacity: headline1Opacity,
            transform: `translateY(${headline1Y}px)`,
          }}
        >
          FROM INDIVIDUAL
          <br />
          AGENTS
        </div>

        {isSecondLine && (
          <div
            style={{
              fontFamily: fonts.display,
              fontSize: 54,
              fontWeight: 700,
              color: palette.brandAccent,
              letterSpacing: "-0.03em",
              lineHeight: 1.05,
              opacity: headline2Opacity,
              transform: `translateY(${headline2Y}px)`,
            }}
          >
            TO COORDINATED
            <br />
            WORK.
          </div>
        )}
      </div>

      {/* Architectural Convergence Graphic */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 340,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          alignItems: "center",
          gap: 20,
          opacity: diagramOpacity,
          zIndex: 40,
        }}
      >
        {/* Top: 3 separate agent inputs */}
        <div
          style={{
            display: "flex",
            justifyContent: "space-between",
            width: "100%",
            gap: 14,
          }}
        >
          {["Claude Code", "Codex CLI", "Custom MCP Tools"].map((source, i) => (
            <div
              key={i}
              style={{
                flex: 1,
                backgroundColor: palette.surface,
                border: `1px solid ${palette.border}`,
                borderRadius: 6,
                padding: "14px 10px",
                textAlign: "center",
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.textMuted,
                boxShadow: "0 6px 16px rgba(0,0,0,0.4)",
              }}
            >
              {source}
            </div>
          ))}
        </div>

        {/* Converging Convergence SVG Lines */}
        <svg
          width="100%"
          height="120"
          viewBox="0 0 936 120"
          fill="none"
          style={{ overflow: "visible" }}
        >
          {/* Left Line */}
          <path
            d="M 156 0 C 156 60, 468 60, 468 120"
            stroke={palette.borderHighlight}
            strokeWidth="2"
          />
          <path
            d="M 156 0 C 156 60, 468 60, 468 120"
            stroke={palette.brandAccent}
            strokeWidth="2"
            strokeDasharray="400"
            strokeDashoffset={400 * (1 - linesDraw)}
          />

          {/* Center Line */}
          <path
            d="M 468 0 L 468 120"
            stroke={palette.borderHighlight}
            strokeWidth="2"
          />
          <path
            d="M 468 0 L 468 120"
            stroke={palette.brandAccent}
            strokeWidth="2"
            strokeDasharray="120"
            strokeDashoffset={120 * (1 - linesDraw)}
          />

          {/* Right Line */}
          <path
            d="M 780 0 C 780 60, 468 60, 468 120"
            stroke={palette.borderHighlight}
            strokeWidth="2"
          />
          <path
            d="M 780 0 C 780 60, 468 60, 468 120"
            stroke={palette.brandAccent}
            strokeWidth="2"
            strokeDasharray="400"
            strokeDashoffset={400 * (1 - linesDraw)}
          />
        </svg>

        {/* Unified Cortex Core Hub Box */}
        <div
          style={{
            width: "100%",
            backgroundColor: palette.surfaceElevated,
            border: `1px solid ${palette.brandGreenLight}`,
            borderRadius: 10,
            padding: "24px 28px",
            display: "flex",
            flexDirection: "column",
            gap: 12,
            boxShadow: `0 16px 40px rgba(0,0,0,0.7), 0 0 30px rgba(61, 214, 140, 0.2)`,
          }}
        >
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
                  width: 10,
                  height: 10,
                  borderRadius: "50%",
                  backgroundColor: palette.brandAccent,
                  boxShadow: `0 0 12px ${palette.brandAccent}`,
                }}
              />
              <span
                style={{
                  fontFamily: fonts.mono,
                  fontSize: 14,
                  fontWeight: 700,
                  color: palette.text,
                  letterSpacing: "0.1em",
                }}
              >
                CORTEX V1.5 CONTROL PLANE
              </span>
            </div>
            <span
              style={{
                fontFamily: fonts.mono,
                fontSize: 11,
                color: palette.brandAccent,
                border: `1px solid ${palette.brandGreen}`,
                padding: "2px 8px",
                borderRadius: 4,
              }}
            >
              ORCHESTRATED
            </span>
          </div>

          <div
            style={{
              fontFamily: fonts.mono,
              fontSize: 12,
              color: palette.textMuted,
              display: "flex",
              justifyContent: "space-between",
              borderTop: `1px solid ${palette.border}`,
              paddingTop: 10,
            }}
          >
            <span>TASK GRAPH · ADAPTERS · MCP · SKILLS</span>
            <span style={{ color: palette.text }}>DETERMINISTIC CORE</span>
          </div>
        </div>
      </div>

      {/* Bottom Statement Box */}
      <div
        style={{
          position: "absolute",
          bottom: SAFE.bottom,
          left: SAFE.left,
          right: SAFE.right,
          backgroundColor: palette.surfaceElevated,
          border: `1px solid ${palette.border}`,
          borderRadius: 8,
          padding: "16px 20px",
          display: "flex",
          alignItems: "center",
        }}
      >
        <div
          style={{
            fontFamily: fonts.sans,
            fontSize: 15,
            color: palette.text,
            lineHeight: 1.4,
          }}
        >
          <strong>The next step isn't managing more agents.</strong> It's
          coordinating how they work.
        </div>
      </div>
    </AbsoluteFill>
  );
};
