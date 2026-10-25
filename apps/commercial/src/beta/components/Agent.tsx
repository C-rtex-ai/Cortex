import type { CSSProperties } from "react";
import { useCurrentFrame, interpolate, Easing } from "remotion";
import { COLORS } from "../theme";

export const AgentCard: React.FC<{
  x: number; y: number; width: number; height: number; label: string; runtime: string;
  status?: string; frameStart?: number; frameDuration?: number; scaleIn?: boolean;
}> = ({ x, y, width, height, label, runtime, status = "READY", frameStart = 0, frameDuration = 30, scaleIn = true }) => {
  const frame = useCurrentFrame();

  const enterProgress = interpolate(
    frame, [frameStart, frameStart + frameDuration], [0, 1],
    { extrapolateLeft: "clamp", extrapolateRight: "clamp", easing: Easing.outBack }
  );

  const scale = scaleIn ? 0.8 + 0.2 * enterProgress : 1;
  const opacity = enterProgress;

  return (
    <div
      style={{
        position: "absolute", left: x, top: y, width, height,
        backgroundColor: COLORS.surface,
        border: "1px solid " + COLORS.border,
        borderRadius: 4,
        overflow: "hidden", opacity,
        transform: "scale(" + scale + ")",
      }}
    >
      <div style={{
        display: "flex", alignItems: "center", gap: 14, padding: "26px 10px 10px 10px",
        fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: 14,
        color: COLORS.textSecondary, borderBottom: "1px solid " + COLORS.border,
      }}>
        <div style={{ width: 10, height: 10, borderRadius: 5, backgroundColor: status ? (status === "READY" ? COLORS.accent : COLORS.textSecondary) : COLORS.textSecondary }} />
        <div style={{ letterSpacing: "0.14em" }}>{label}</div>
        <div style={{ marginLeft: "auto", letterSpacing: "0.14em", opacity: 0.5 }}>{runtime}</div>
      </div>
      <div style={{
        fontFamily: "'Space Grotesk', monospace", fontWeight: 400, fontSize: 12,
        letterSpacing: "0.14em", padding: "8px 10px", color: status === "READY" ? COLORS.accent : COLORS.textSecondary,
        display: "flex", alignItems: "center", gap: 8,
      }}>
        <div style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: status === "READY" ? COLORS.accent : COLORS.border }} />
        {status}
      </div>
      <div style={{
        position: "absolute", bottom: 10, left: 10, right: 10, height: 4,
        backgroundColor: COLORS.border, borderRadius: 2, overflow: "hidden",
      }}>
        <div style={{ width: "60%", height: "100%", backgroundColor: COLORS.accent, opacity: 0.3 }}></div>
      </div>
    </div>
  );
};