import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, ease, animate } from "../theme";
import { TerminalWindow } from "../components/TerminalWindow";

export const Scene4CortexTransformation: React.FC = () => {
  const frame = useCurrentFrame();

  // 1. Forest green Cortex geometric monolith drops in (frames 0 - 35)
  const monolithY = animate(frame, 0, 32, [-450, 0], ease.overshoot);
  const monolithScale = animate(frame, 0, 32, [0.3, 1.0], ease.overshoot);
  const monolithRotateZ = animate(frame, 0, 32, [45, 0], ease.smooth);
  const monolithGlow = animate(frame, 28, 45, [0, 1], ease.arrive);

  // 2. Shockwave expanding outward (frames 30 - 75)
  const shockwaveScale = animate(frame, 30, 75, [0, 32], ease.expoOut);
  const shockwaveOpacity = animate(frame, 30, 75, [0.8, 0], ease.expoOut);

  // 3. Origami unfolding & alignment progress (frames 45 - 130)
  // Chaos (rotated, scattered) -> Pure Order (0 rot, aligned grid)
  const foldProgress = animate(frame, 45, 125, [0, 1], ease.arrive);

  // 4. Organized UI Docking into 3 pristine columns (frames 90 - 180)
  const gridScale = animate(frame, 80, 140, [0.85, 1.0], ease.smooth);
  const gridOpacity = animate(frame, 55, 95, [0, 1], ease.arrive);

  // 5. Connecting circuit lines draw in (frames 110 - 170)
  const lineDraw = animate(frame, 110, 160, [0, 1], ease.smooth);

  // 6. Typography reveal (frames 70 - 140)
  const textOpacity = animate(frame, 70, 105, [0, 1], ease.arrive);
  const textY = animate(frame, 70, 115, [25, 0], ease.arrive);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        perspective: 1400,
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
          maskImage: "radial-gradient(ellipse 70% 70% at 50% 50%, black 30%, transparent 80%)",
        }}
      />

      {/* Radial Shockwave Ring on Impact */}
      {frame >= 30 && (
        <div
          style={{
            position: "absolute",
            width: 80,
            height: 80,
            borderRadius: "50%",
            border: `2px solid ${palette.brandAccent}`,
            boxShadow: `0 0 20px ${palette.brandAccent}`,
            transform: `scale(${shockwaveScale})`,
            opacity: shockwaveOpacity,
            pointerEvents: "none",
            zIndex: 15,
          }}
        />
      )}

      {/* Forest-Green Monolith (Cortex Core Object) in center */}
      {frame < 120 && (
        <div
          style={{
            position: "absolute",
            transform: `translateY(${monolithY}px) scale(${monolithScale}) rotate(${monolithRotateZ}deg)`,
            zIndex: 50,
          }}
        >
          <div
            style={{
              width: 84,
              height: 84,
              backgroundColor: palette.brandGreen,
              borderRadius: 14,
              border: `2px solid ${palette.brandAccent}`,
              boxShadow: `
                0 20px 50px rgba(0,0,0,0.8),
                0 0 ${monolithGlow * 40}px rgba(61, 214, 140, 0.4)
              `,
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
            }}
          >
            {/* Inner geometric core */}
            <div
              style={{
                width: 36,
                height: 36,
                borderRadius: 6,
                border: "2px solid rgba(255,255,255,0.9)",
                transform: `rotate(${frame * 1.5}deg)`,
              }}
            />
          </div>
        </div>
      )}

      {/* ORGANIZED MODULAR CORTEX WORKSPACE GRID */}
      {frame >= 55 && (
        <div
          style={{
            display: "flex",
            gap: 24,
            alignItems: "center",
            justifyContent: "center",
            transform: `scale(${gridScale})`,
            opacity: gridOpacity,
            zIndex: 30,
            width: 1540,
            marginTop: 40,
          }}
        >
          {/* COLUMN 1: ORCHESTRATED AGENTS */}
          <div
            style={{
              flex: 1,
              display: "flex",
              flexDirection: "column",
              gap: 16,
              transform: `
                rotateY(${(1 - foldProgress) * 45}deg)
                translateX(${(1 - foldProgress) * -120}px)
              `,
              transformOrigin: "right center",
            }}
          >
            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.brandAccent,
                letterSpacing: "0.15em",
                fontWeight: 600,
                display: "flex",
                alignItems: "center",
                gap: 8,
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
              ORCHESTRATED RUNTIMES
            </div>

            <TerminalWindow
              title="claude-code — billing-service"
              status="READY"
              statusColor={palette.brandAccent}
              width="100%"
              height={180}
              isOrganized
              lines={[
                { text: "context: workspace / git branch: feat/sync", color: palette.textMuted },
                { text: "Objective assigned: 'Resolve timeout in billing'", color: palette.text },
                { text: "Status: RUNNING · Memory: 142MB", color: palette.brandAccent },
              ]}
            />

            <TerminalWindow
              title="codex-agent — test-suite"
              status="READY"
              statusColor={palette.brandAccent}
              width="100%"
              height={180}
              isOrganized
              lines={[
                { text: "Integration suite running: 42 passed", color: palette.terminalGreen },
                { text: "Parallel worker 2: awaiting review", color: palette.textMuted },
              ]}
            />
          </div>

          {/* CONNECTING CIRCUIT TRACE 1 */}
          <div
            style={{
              width: 32,
              height: 2,
              backgroundColor: palette.borderHighlight,
              position: "relative",
            }}
          >
            <div
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                height: "100%",
                width: `${lineDraw * 100}%`,
                backgroundColor: palette.brandAccent,
                boxShadow: `0 0 8px ${palette.brandAccent}`,
              }}
            />
          </div>

          {/* COLUMN 2: OBJECTIVES & PIPELINE HUB */}
          <div
            style={{
              flex: 1.2,
              display: "flex",
              flexDirection: "column",
              gap: 16,
              transform: `scale(${foldProgress * 0.2 + 0.8})`,
            }}
          >
            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.brandAccent,
                letterSpacing: "0.15em",
                fontWeight: 600,
                display: "flex",
                alignItems: "center",
                gap: 8,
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
              CORTEX PIPELINE COORDINATOR
            </div>

            <TerminalWindow
              title="cortex-orchestrator — master dispatch"
              status="ORCHESTRATED"
              statusColor={palette.brandAccent}
              width="100%"
              height={380}
              isOrganized
              headerAccent={palette.brandAccent}
              lines={[
                { text: "▶ Pipeline status: ACTIVE [3 agents, 2 CLIs]", color: palette.brandAccent },
                { text: "── Objective 01: Build & lint [COMPLETED]", color: palette.terminalGreen },
                { text: "── Objective 02: Database schema sync [COMPLETED]", color: palette.terminalGreen },
                { text: "── Objective 03: Pull Request review [STREAMING]", color: palette.brandAccent },
                { text: "All processes synchronized through Cortex MCP server.", color: palette.textMuted },
                { text: "Zero conflicts. Unified telemetry active.", color: palette.text },
              ]}
            />
          </div>

          {/* CONNECTING CIRCUIT TRACE 2 */}
          <div
            style={{
              width: 32,
              height: 2,
              backgroundColor: palette.borderHighlight,
              position: "relative",
            }}
          >
            <div
              style={{
                position: "absolute",
                left: 0,
                top: 0,
                height: "100%",
                width: `${lineDraw * 100}%`,
                backgroundColor: palette.brandAccent,
                boxShadow: `0 0 8px ${palette.brandAccent}`,
              }}
            />
          </div>

          {/* COLUMN 3: UNIFIED PROCESS & TELEMETRY */}
          <div
            style={{
              flex: 1,
              display: "flex",
              flexDirection: "column",
              gap: 16,
              transform: `
                rotateY(${(1 - foldProgress) * -45}deg)
                translateX(${(1 - foldProgress) * 120}px)
              `,
              transformOrigin: "left center",
            }}
          >
            <div
              style={{
                fontFamily: fonts.mono,
                fontSize: 12,
                color: palette.brandAccent,
                letterSpacing: "0.15em",
                fontWeight: 600,
                display: "flex",
                alignItems: "center",
                gap: 8,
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
              UNIFIED CLI &amp; MCP
            </div>

            <TerminalWindow
              title="mcp-server — tools daemon"
              status="CONNECTED"
              statusColor={palette.terminalGreen}
              width="100%"
              height={180}
              isOrganized
              lines={[
                { text: "MCP tools registered: 18 tools online", color: palette.terminalGreen },
                { text: "Resource attribution: active", color: palette.textMuted },
                { text: "Latency: 2ms across local sockets", color: palette.brandAccent },
              ]}
            />

            <TerminalWindow
              title="cortex-cli — watch"
              status="IDLE"
              statusColor={palette.textMuted}
              width="100%"
              height={180}
              isOrganized
              lines={[
                { text: "Watching 1 workspace for instructions...", color: palette.textMuted },
                { text: "Listening on :4242", color: palette.text },
              ]}
            />
          </div>
        </div>
      )}

      {/* On-screen Typography: DON'T FEED THE CHAOS. ORCHESTRATE IT. */}
      <div
        style={{
          position: "absolute",
          top: 70,
          left: 140,
          display: "flex",
          flexDirection: "column",
          gap: 6,
          zIndex: 100,
          opacity: textOpacity,
          transform: `translateY(${textY}px)`,
        }}
      >
        <div
          style={{
            fontFamily: fonts.mono,
            fontSize: 13,
            fontWeight: 600,
            letterSpacing: "0.2em",
            color: palette.brandAccent,
            textTransform: "uppercase",
          }}
        >
          04 / RESOLUTION
        </div>
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 50,
            fontWeight: 700,
            letterSpacing: "-0.03em",
            color: palette.text,
            lineHeight: 1.1,
          }}
        >
          DON'T FEED THE CHAOS.
          <br />
          <span style={{ color: palette.brandAccent }}>ORCHESTRATE IT.</span>
        </div>
      </div>
    </AbsoluteFill>
  );
};
