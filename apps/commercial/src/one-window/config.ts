// "One Window" constants. Caption cues are data on purpose: after the narration is
// generated and measured, only the frames below need to change. Source of truth for
// the copy is PRODUCTION-ONE-WINDOW.md (caption table) and beats.json (VO text).

export const FPS = 30;
export const DURATION = 840;

export type Rect = { x: number; y: number; w: number; h: number };

export type Cue = {
  id: string;
  /** First frame, inclusive. */
  from: number;
  /** Last frame, inclusive. */
  to: number;
  lines: readonly string[];
};

export const CUES: readonly Cue[] = [
  { id: "c01", from: 0, to: 50, lines: ["Every agent CLI"] },
  { id: "c02", from: 51, to: 104, lines: ["is its own", "terminal."] },
  { id: "c03", from: 105, to: 173, lines: ["Each one has", "its own"] },
  { id: "c04", from: 174, to: 236, lines: ["process, state", "and lifecycle."] },
  { id: "c05", from: 237, to: 290, lines: ["Cortex runs", "Claude Code,"] },
  { id: "c06", from: 291, to: 335, lines: ["Codex and", "OpenCode"] },
  { id: "c07", from: 336, to: 380, lines: ["as managed", "agents,"] },
  { id: "c08", from: 381, to: 425, lines: ["from one", "window."] },
  { id: "c09", from: 426, to: 470, lines: ["See every agent"] },
  { id: "c10", from: 471, to: 515, lines: ["and its state"] },
  { id: "c11", from: 516, to: 560, lines: ["on one screen."] },
  { id: "c12", from: 561, to: 614, lines: ["Start, stop,", "restart."] },
  { id: "c13", from: 615, to: 659, lines: ["Read the", "output."] },
  { id: "c14", from: 660, to: 719, lines: ["Send an", "instruction."] },
  { id: "c15", from: 720, to: 764, lines: ["Cortex AI."] },
  { id: "c16", from: 765, to: 839, lines: ["Join the beta."] },
];

// 1080x1920. Copy lives between y=250 and y=1520, side margin 80.
export const LAYOUT = {
  marginX: 80,
  tagY: 262,
  captionY: 330,
  captionSize: 96,
  captionLine: 1.12,
  frame: { x: 60, y: 600, w: 960 },
  pad: 20,
} as const;

export const TERMINAL = { w: 880, h: 216, titleBar: 58 } as const;

// Frame height over time (frames -> px): hidden until it draws at 245-285, closes
// around the three terminals, merges them into a stack as tall as the real-UI frame
// (709), so the cut at 426 swaps the content inside the same window; then each crop.
export const FRAME_HEIGHT = {
  at: [245, 336, 380, 561, 575, 712, 732],
  px: [768, 768, 709, 709, 630, 630, 640],
} as const;

export const SCREEN = { src: "img/screen-agents.png", w: 2880, h: 1800 } as const;

// Crop regions of public/img/screen-agents.png, in original pixels. None includes
// the sidebar (inert items, v0.1.0) or the header row.
export const REGIONS = {
  grid: { x: 410, y: 190, w: 1740, h: 1265 },
  controls: { x: 2160, y: 0, w: 720, h: 462 },
  output: { x: 2160, y: 230, w: 720, h: 462 },
  composer: { x: 2160, y: 1338, w: 720, h: 462 },
} as const satisfies Record<string, Rect>;

// Highlights, in original pixels of the same capture.
export const CARDS: readonly Rect[] = [
  { x: 432, y: 204, w: 836, h: 600 },
  { x: 1292, y: 204, w: 836, h: 600 },
  { x: 432, y: 828, w: 836, h: 600 },
  { x: 1292, y: 828, w: 836, h: 600 },
];

// The state line of each card; the label quotes the real UI word.
export const STATES: readonly { label: string; ring: Rect; at: number }[] = [
  { label: "READY", ring: { x: 450, y: 284, w: 446, h: 44 }, at: 474 },
  { label: "READY", ring: { x: 1310, y: 284, w: 446, h: 44 }, at: 478 },
  { label: "STOPPED", ring: { x: 450, y: 908, w: 474, h: 44 }, at: 490 },
  { label: "CREATED", ring: { x: 1310, y: 908, w: 474, h: 44 }, at: 503 },
];

export const RINGS = {
  controls: { x: 2492, y: 152, w: 368, h: 64 },
  output: { x: 2184, y: 244, w: 672, h: 404 },
  composer: { x: 2184, y: 1566, w: 672, h: 156 },
} as const satisfies Record<string, Rect>;
