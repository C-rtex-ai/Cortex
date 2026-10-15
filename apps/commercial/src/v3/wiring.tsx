import React from "react";
import {
  LANE_CX,
  LANE_LABELS,
  LANE_LOGS,
  LANE_W,
  LANE_X,
  LOG_LINE_H,
  LOG_Y,
  MARGIN,
  RAIL_Y,
  HEADER_Y,
  STATUS_Y,
  STRIP_LABEL_Y,
  STRIP_Y,
  THREAD_X,
  palette,
  v3fonts,
} from "./theme";
import { StatusChip } from "./ui";

export const INSTRUCTION_INK = palette.text;

/** Pinned instruction strip — the film's causal anchor (graphic device, not a screenshot). */
export const InstructionStrip: React.FC<{
  label: string;
  tone: "muted" | "live" | "done";
  armed: number;
  y: number;
  opacity: number;
}> = ({ label, tone, armed, y, opacity }) => {
  const toneColor =
    tone === "done" ? palette.healthy : tone === "live" ? palette.healthy : palette.textSecondary;
  return (
    <div style={{ position: "absolute", left: 0, top: 0, opacity }}>
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: STRIP_LABEL_Y + (y - STRIP_Y),
          display: "flex",
          alignItems: "center",
          gap: 12,
          fontFamily: v3fonts.mono,
          fontWeight: 500,
          fontSize: 22,
          letterSpacing: "0.2em",
          color: toneColor,
          whiteSpace: "nowrap",
        }}
      >
        <div
          style={{
            width: 10,
            height: 10,
            borderRadius: 10,
            backgroundColor: tone === "muted" ? palette.border : toneColor,
          }}
        />
        {label}
      </div>
      <div
        style={{
          position: "absolute",
          left: MARGIN,
          top: y,
          width: 936,
          height: 100,
          backgroundColor: palette.surface,
          border: `1px solid ${palette.border}`,
          boxSizing: "border-box",
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "0 26px",
        }}
      >
        <div
          style={{
            fontFamily: v3fonts.mono,
            fontSize: 28,
            color: INSTRUCTION_INK,
            whiteSpace: "nowrap",
            overflow: "hidden",
          }}
        >
          fix the flaky retry in webhooks
        </div>
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 18,
          }}
        >
          <div
            style={{
              fontFamily: v3fonts.mono,
              fontSize: 22,
              letterSpacing: "0.12em",
              color: palette.textSecondary,
            }}
          >
            ENTER TO SEND
          </div>
          <div
            style={{
              padding: "12px 24px",
              backgroundColor:
                armed > 0.5
                  ? `rgba(49, 92, 70, ${0.35 + 0.65 * armed})`
                  : palette.elevated,
              color: armed > 0.5 ? palette.text : palette.textSecondary,
              fontFamily: v3fonts.mono,
              fontWeight: 500,
              fontSize: 24,
              letterSpacing: "0.1em",
            }}
          >
            SEND
          </div>
        </div>
      </div>
    </div>
  );
};

/**
 * The wiring motif: thread rises along the right margin, a rail draws across,
 * and three drops fall onto the lane columns.
 */
export const Wiring: React.FC<{
  thread: number;
  rail: number;
  drops: [number, number, number];
  opacity?: number;
}> = ({ thread, rail, drops, opacity = 1 }) => {
  const threadTop = RAIL_Y;
  const threadBottom = STRIP_Y;
  const threadH = (threadBottom - threadTop) * thread;
  return (
    <div style={{ position: "absolute", left: 0, top: 0, opacity }}>
      {/* vertical thread on the right margin, drawn upward from the strip */}
      <div
        style={{
          position: "absolute",
          left: THREAD_X,
          top: threadBottom - threadH,
          width: 2,
          height: threadH,
          backgroundColor: palette.healthy,
        }}
      />
      {/* rail, drawn from right to left */}
      <div
        style={{
          position: "absolute",
          left: THREAD_X - (THREAD_X - MARGIN) * rail,
          top: RAIL_Y,
          width: (THREAD_X - MARGIN) * rail,
          height: 2,
          backgroundColor: palette.border,
        }}
      />
      {LANE_CX.map((cx, i) => (
        <div
          key={cx}
          style={{
            position: "absolute",
            left: cx - 1,
            top: RAIL_Y,
            width: 2,
            height: (HEADER_Y - RAIL_Y) * drops[i],
            backgroundColor: palette.healthy,
            opacity: 0.85,
          }}
        />
      ))}
    </div>
  );
};

/** One lane column: header chip, status chip, streaming illustrative log lines. */
export const LaneColumn: React.FC<{
  index: number;
  headerOpacity: number;
  headerDy: number;
  status: { label: string; tone: "run" | "fail" | "retry" | "done" } | null;
  logCount: number;
  logOpacity: number;
}> = ({ index, headerOpacity, headerDy, status, logCount, logOpacity }) => {
  const lines = LANE_LOGS[index];
  const shown = Math.min(logCount, lines.length);
  return (
    <div style={{ position: "absolute", left: 0, top: 0 }}>
      <div
        style={{
          position: "absolute",
          left: LANE_X[index],
          top: HEADER_Y + headerDy,
          width: LANE_W,
          height: 64,
          backgroundColor: palette.surface,
          border: `1px solid ${
            status?.tone === "fail" ? palette.failure : palette.border
          }`,
          boxSizing: "border-box",
          display: "flex",
          alignItems: "center",
          paddingLeft: 20,
          opacity: headerOpacity,
        }}
      >
        <div
          style={{
            fontFamily: v3fonts.mono,
            fontSize: 24,
            color: palette.text,
            whiteSpace: "nowrap",
          }}
        >
          {LANE_LABELS[index]}
        </div>
      </div>
      {status && (
        <StatusChip
          label={status.label}
          tone={status.tone}
          left={LANE_X[index]}
          top={STATUS_Y}
          opacity={headerOpacity}
        />
      )}
      <div style={{ opacity: logOpacity }}>
        {lines.slice(0, shown).map((line, j) => (
          <div
            key={line + j}
            style={{
              position: "absolute",
              left: LANE_X[index],
              top: LOG_Y + j * LOG_LINE_H,
              width: LANE_W,
              fontFamily: v3fonts.mono,
              fontSize: 26,
              lineHeight: `${LOG_LINE_H}px`,
              color: palette.textSecondary,
              whiteSpace: "nowrap",
            }}
          >
            {line}
          </div>
        ))}
      </div>
    </div>
  );
};
