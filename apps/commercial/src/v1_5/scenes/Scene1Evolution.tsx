import React from "react";
import { AbsoluteFill, useCurrentFrame } from "remotion";
import { palette, fonts, SAFE, ease, animate } from "../theme";
import { HeaderKicker } from "../components/HeaderKicker";
import { TrackCard } from "../components/TrackCard";

export const Scene1Evolution: React.FC = () => {
  const frame = useCurrentFrame();

  // Entrance animations
  const kickerOpacity = animate(frame, 0, 20, [0, 1], ease.arrive);
  const headlineOpacity = animate(frame, 5, 25, [0, 1], ease.arrive);
  const headlineY = animate(frame, 5, 30, [25, 0], ease.arrive);

  // Cards cascade entrance
  const card1Y = animate(frame, 15, 45, [40, 0], ease.overshoot);
  const card1Opacity = animate(frame, 15, 35, [0, 1], ease.arrive);

  const card2Y = animate(frame, 30, 60, [40, 0], ease.overshoot);
  const card2Opacity = animate(frame, 30, 50, [0, 1], ease.arrive);

  const card3Y = animate(frame, 45, 75, [40, 0], ease.overshoot);
  const card3Opacity = animate(frame, 45, 65, [0, 1], ease.arrive);

  // Second beat: "BUT CONTROL ISN'T COORDINATION" (frame 105)
  const isSecondBeat = frame >= 105;
  const secondBeatOpacity = animate(frame, 105, 125, [0, 1], ease.arrive);
  const secondBeatY = animate(frame, 105, 130, [15, 0], ease.arrive);

  return (
    <AbsoluteFill
      style={{
        backgroundColor: palette.bg,
        overflow: "hidden",
      }}
    >
      {/* Background editorial grid lines */}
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
      <HeaderKicker step="01" label="EVOLUTION" opacity={kickerOpacity} />

      {/* Headline Stack */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 50,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 8,
          zIndex: 50,
        }}
      >
        <div
          style={{
            fontFamily: fonts.display,
            fontSize: 56,
            fontWeight: 700,
            color: isSecondBeat ? palette.textMuted : palette.text,
            letterSpacing: "-0.03em",
            lineHeight: 1.05,
            opacity: headlineOpacity,
            transform: `translateY(${headlineY}px)`,
          }}
        >
          V1: MANAGE YOUR AGENTS.
        </div>

        {isSecondBeat && (
          <div
            style={{
              fontFamily: fonts.display,
              fontSize: 44,
              fontWeight: 700,
              color: palette.terminalYellow,
              letterSpacing: "-0.03em",
              lineHeight: 1.1,
              opacity: secondBeatOpacity,
              transform: `translateY(${secondBeatY}px)`,
            }}
          >
            BUT CONTROL ISN'T COORDINATION.
          </div>
        )}
      </div>

      {/* 3 Isolated Vertical Agent Tracks */}
      <div
        style={{
          position: "absolute",
          top: SAFE.top + 280,
          left: SAFE.left,
          right: SAFE.right,
          display: "flex",
          flexDirection: "column",
          gap: 20,
          zIndex: 40,
        }}
      >
        {/* Track 1: Claude Code */}
        <div
          style={{
            transform: `translateY(${card1Y}px)`,
            opacity: card1Opacity,
            borderLeft: "2px dashed #3A403C",
            paddingLeft: 12,
          }}
        >
          <TrackCard
            agentName="backend-01"
            runtime="Claude Code"
            pid="pid: 8412"
            status="READY"
            statusColor={palette.terminalGreen}
            logLine="Running in /cortex-app · listening on stdin"
            isIsolated
          />
        </div>

        {/* Track 2: Codex */}
        <div
          style={{
            transform: `translateY(${card2Y}px)`,
            opacity: card2Opacity,
            borderLeft: "2px dashed #3A403C",
            paddingLeft: 12,
          }}
        >
          <TrackCard
            agentName="migrator"
            runtime="Codex (per_turn)"
            pid="pid: 9104"
            status="BUSY"
            statusColor={palette.terminalYellow}
            logLine="Executing database schema migration v2"
            isIsolated
          />
        </div>

        {/* Track 3: OpenCode */}
        <div
          style={{
            transform: `translateY(${card3Y}px)`,
            opacity: card3Opacity,
            borderLeft: "2px dashed #3A403C",
            paddingLeft: 12,
          }}
        >
          <TrackCard
            agentName="reviewer"
            runtime="OpenCode"
            pid="pid: 11204"
            status="READY"
            statusColor={palette.terminalGreen}
            logLine="ACP socket open · waiting for instruction"
            isIsolated
          />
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
          opacity: animate(frame, 60, 85, [0, 1], ease.arrive),
        }}
      >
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
            fontFamily: fonts.mono,
            fontSize: 13,
            color: palette.textMuted,
            lineHeight: 1.4,
          }}
        >
          <strong style={{ color: palette.text }}>THE LIMITATION:</strong> Three
          processes running in three silos. Zero shared context, no dependency
          awareness, and no coordinated execution.
        </div>
      </div>
    </AbsoluteFill>
  );
};
