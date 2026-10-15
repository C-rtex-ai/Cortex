import { Easing, interpolate } from "remotion";
import { palette } from "../theme";

export { palette };

export const v3fonts = {
  display: "'Space Grotesk', sans-serif",
  mono: "'JetBrains Mono', monospace",
} as const;

export const MARGIN = 72;
export const CONTENT_W = 936;

export const LANE_W = 296;
export const LANE_X = [72, 392, 712] as const;
export const LANE_CX = [220, 540, 860] as const;

export const KICKER_Y = 140;
export const HEADLINE_Y = 220;
export const RAIL_Y = 600;
export const HEADER_Y = 660;
export const STATUS_Y = 736;
export const LOG_Y = 812;
export const LOG_LINE_H = 46;
export const THREAD_X = 1008;
export const STRIP_LABEL_Y = 1470;
export const STRIP_Y = 1524;

export const easeOut = Easing.bezier(0.16, 1, 0.3, 1);
export const easeInOut = Easing.bezier(0.65, 0, 0.35, 1);

export const ramp = (
  frame: number,
  from: number,
  to: number,
  easing: (t: number) => number = easeOut,
): number =>
  interpolate(frame, [from, to], [0, 1], {
    extrapolateLeft: "clamp",
    extrapolateRight: "clamp",
    easing,
  });

/** Illustrative lane activity. Neutral verbs only — no results, no metrics. */
export const LANE_LOGS: string[][] = [
  ["reading retry.ts", "diff vs main", "patch delay unit", "run webhooks", "review diff", "stage patch", "re-run webhooks", "hold for review"],
  ["reading retry test", "check delay policy", "flag unit mix", "note call site", "re-read patch", "compare branches", "mark review", "sign off"],
  ["index call sites", "map imports", "group by module", "queue moves", "verify shapes", "scan references", "order moves", "apply moves"],
];

export const LANE_LABELS = ["agent-01 · build", "agent-02 · review", "agent-03 · migrate"] as const;

export const INSTRUCTION = "fix the flaky retry in webhooks";
