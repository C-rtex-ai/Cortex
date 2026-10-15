import React from "react";
import { AbsoluteFill, Img, staticFile, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";
import { HeaderKicker } from "../components/HeaderKicker";

export const Scene4ProductDemo: React.FC = () => {
  const frame = useCurrentFrame();

  // Entrance
  const kickerOpacity = animate(frame, 0, 20, [0, 1], ease.arrive);
  const headlineOpacity = animate(frame, 5, 25, [0, 1], ease.arrive);
  const headlineY = animate(frame, 5, 30, [25, 0], ease.arrive);

  // Window 1: Agent Card crop (invoice-review / billing-service)
  const win1Opacity = animate(frame, 20, 45, [0, 1], ease.arrive);
  const win1Push = animate(frame, 20, 110, [1.0, 1.04], ease.smooth);

  // Window 2: Console panel crop (Start / Stop / Live output / Composer)
  const win2Opacity = animate(frame, 65, 90, [0, 1], ease.arrive);
  const win2Push = animate(frame, 65, 150, [1.0, 1.04], ease.smooth);

  // Region 1: Agent card in screen-agents.png (2880 x 1800)
  // Coordinates in 2880x1800: Agent card is around x: 730, y: 180, w: 960, h: 680
  const win1Width = 1080 - SAFE.left - SAFE.right;
  const s1 = win1Width / 960;
  const win1Height = Math.round(680 * s1);

  // Region 2: Console / Orchestrator side panel in screen-agents.png
  // Coordinates in 2880x1800: Right panel around x: 1720, y: 180, w: 1040, h: 720
  const win2Width = 1080 - SAFE.left - SAFE.right;
  const s2 = win2Width / 1040;
  const win2Height = Math.round(720 * s2);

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
            linear-gradient(to right, rgba(42, 46, 43, 0.2) 1px, transparent 1px),
            linear-gradient(to bottom, rgba(42, 46, 43, 0.2) 1px, transparent 1px)
          `,
          backgroundSize: "60px 60px",
          backgroundPosition: "center center",
          maskImage: "radial-gradient(ellipse 80% 80% at 50% 50%, black 40%, transparent 90%)",
        }}
      />

      {/* Header kicker */}
      <HeaderKicker step="04" label="PRODUCTION PROOF" opacity={kickerOpacity} />

      {/* Headline & Proof Badge */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 50,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 10,
          zIndex: 50,
          opacity: headlineOpacity,
          transform: `translateY(${headlineY}px)`,
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 10,
          }}
        >
          <div
            style={{
              width: 8,
              height: 8,
              borderRadius: "50%",
              backgroundColor: palette.brandAccent,
              boxShadow: `0 0 10px ${palette.brandAccent}`,
            }}
          />
          <span
            style={{
              fontFamily: fonts.mono,
              fontSize: 13,
              fontWeight: 600,
              letterSpacing: "0.15em",
              color: palette.brandAccent,
            }}
          >
            ACTUAL PRODUCT UI
          </span>
        </div>

        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 52,
            fontWeight: 700,
            color: palette.text,
            letterSpacing: "-0.03em",
            lineHeight: 1.05,
          }}
        >
          THE REAL CORTEX.
        </div>
      </div>

      {/* Authentic UI Windows Stack */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 200,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 24,
          zIndex: 40,
        }}
      >
        {/* Product Window 1: Agent Card crop */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            gap: 8,
            opacity: win1Opacity,
          }}
        >
          <div
            style={{
              fontFamily: fonts.mono,
              fontSize: 11,
              color: palette.textMuted,
              letterSpacing: "0.1em",
            }}
          >
            01 · AGENT CARD · RUNTIME CONSOLE &amp; STATUS
          </div>
          <div
            style={{
              width: win1Width,
              height: win1Height,
              overflow: "hidden",
              border: `1px solid ${palette.borderHighlight}`,
              borderRadius: 8,
              backgroundColor: palette.surface,
              boxShadow: "0 16px 40px rgba(0,0,0,0.7)",
              position: "relative",
            }}
          >
            <div
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                width: 2880 * s1,
                height: 1800 * s1,
                transform: `scale(${win1Push})`,
                transformOrigin: "50% 50%",
              }}
            >
              <Img
                src={staticFile("img/screen-agents.png")}
                style={{
                  position: "absolute",
                  left: -730 * s1,
                  top: -180 * s1,
                  width: 2880 * s1,
                  height: 1800 * s1,
                  display: "block",
                }}
              />
            </div>
          </div>
        </div>

        {/* Product Window 2: Right Panel / Console Controls */}
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            gap: 8,
            opacity: win2Opacity,
          }}
        >
          <div
            style={{
              fontFamily: fonts.mono,
              fontSize: 11,
              color: palette.textMuted,
              letterSpacing: "0.1em",
            }}
          >
            02 · ORCHESTRATOR PANEL · INSTRUCTION &amp; OUTPUT
          </div>
          <div
            style={{
              width: win2Width,
              height: win2Height,
              overflow: "hidden",
              border: `1px solid ${palette.brandGreenLight}`,
              borderRadius: 8,
              backgroundColor: palette.surface,
              boxShadow: "0 16px 40px rgba(0,0,0,0.7), 0 0 20px rgba(61, 214, 140, 0.15)",
              position: "relative",
            }}
          >
            <div
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                width: 2880 * s2,
                height: 1800 * s2,
                transform: `scale(${win2Push})`,
                transformOrigin: "50% 50%",
              }}
            >
              <Img
                src={staticFile("img/screen-agents.png")}
                style={{
                  position: "absolute",
                  left: -1720 * s2,
                  top: -180 * s2,
                  width: 2880 * s2,
                  height: 1800 * s2,
                  display: "block",
                }}
              />
            </div>
          </div>
        </div>
      </div>

      {/* Bottom Editorial Callout */}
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
          gap: 14,
        }}
      >
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 13,
            color: palette.text,
            lineHeight: 1.4,
          }}
        >
          <span style={{ color: palette.brandAccent, fontWeight: 600 }}>
            NOT A MOCKUP:
          </span>{" "}
          Real desktop control plane running on Windows, coordinating real
          developer CLIs with process-level telemetry.
        </div>
      </div>
    </AbsoluteFill>
  );
};
