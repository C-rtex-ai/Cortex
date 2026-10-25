import React from "react";
import { AbsoluteFill, useCurrentFrame, interpolate, Easing, staticFile } from "remotion";
import { COLORS } from "../theme";
import { Text, typeStyles } from "../components/Text";
import { AgentCard } from "../components/Agent";

export const Scene2Possibility: React.FC = () => {
  const frame = useCurrentFrame();

  const agent1Progress = interpolate(frame, [-90, 0], [0, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outBack,
  });
  const agent2Progress = interpolate(frame, [-70, 0], [0, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outBack,
  });
  const agent3Progress = interpolate(frame, [-50, 0], [0, 1], {
    extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outBack,
  });

  return (
    <AbsoluteFill style={{ backgroundColor: COLORS.bg, overflow: "hidden" }}>
      {/* SUBTITLE */}
      <div style={{ position: "absolute", top: 60, left: 80, ...typeStyles.eyebrow }}>
        What if your agents worked together?
      </div>

      {/* CENTER: connection hub */}
      <div
        style={{
          position: "absolute", left: 540, top: 480, width: 8, height: 8,
          borderRadius: "50%", backgroundColor: COLORS.accent,
          marginLeft: -4, marginTop: -4,
          opacity: interpolate(frame, [60, 120], [0, 0.5]),
          boxShadow: "0 0 24px " + COLORS.accent,
        }}
      />

      {/* THREE AGENTS FROM SINGLE SOURCE */}
      <div style={{ position: "absolute", left: 540 + 150, top: 480, transform: "translate(-50%, -50%) rotate(" + interpolate(frame, [0, 40], [0, -30]) + "deg)", opacity: agent1Progress }}>
        <AgentCard x={-160} y={-100} width={320} height={200} label="agent-1" runtime="Claude Code" status="READY" />
      </div>

      <div style={{ position: "absolute", left: 540, top: 480, opacity: agent2Progress }}>
        <AgentCard x={-160} y={-100} width={320} height={200} label="agent-2" runtime="Codex" status="BUSY" />
      </div>

      <div style={{ position: "absolute", left: 540 - 150, top: 480, transform: "translate(-50%, -50%) rotate(" + interpolate(frame, [0, 40], [0, 30]) + "deg)", opacity: agent3Progress }}>
        <AgentCard x={-160} y={-100} width={320} height={200} label="agent-3" runtime="OpenCode" status="STOPPED" />
      </div>

      {/* CONNECTING LINES */}
      {frame > 80 && (
        <>
          <div style={{ position: "absolute", left: 540, top: 480, width: 160, height: 2, backgroundColor: COLORS.border, opacity: 0.4, transform: "rotate(-30deg)", transformOrigin: "0 0" }} />
          <div style={{ position: "absolute", left: 540, top: 480, width: 160, height: 2, backgroundColor: COLORS.border, opacity: 0.4, transform: "rotate(30deg)", transformOrigin: "0 0" }} />
        </>
      )}

      {/* CODE SNIPPETS */}
      <div style={{ position: "absolute", right: 60, top: 200, ...typeStyles.eyebrow, opacity: 0.1, fontSize: 11, whiteSpace: "pre" }}>
        {"// trace\n// fix\n// test"}
      </div>

      <div style={{ position: "absolute", right: 60, top: 680, ...typeStyles.eyebrow, opacity: 0.1, fontSize: 11, whiteSpace: "pre" }}>
        {"const objective = {\n  tasks: [\n    ...\n  ]\n}"}
      </div>

      {/* GRID */}
      <div style={{
        position: "absolute", inset: 0, opacity: 0.02,
        backgroundImage: "linear-gradient(" + COLORS.border + " 1px, transparent 1px), linear-gradient(90deg, " + COLORS.border + " 1px, transparent 1px)",
        backgroundSize: "80px 80px",
      }} />
    </AbsoluteFill>
  );
};