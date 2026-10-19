// V6 geometry: the agent stage, the dashboard it becomes, and the end card.
//
// The dashboard is deliberately built on the same left rail and card stack as
// the agent panels, so the transformation between the two reads as one system
// reorganising rather than a cut to a different design.
//
// All dashboard values are illustrative motion-graphics data. They are labelled
// DEMO DATA on screen and never presented as Cortex telemetry.

export type Pt = { x: number; y: number };
export type Rect = { x: number; y: number; w: number; h: number };

/** Interpolate every field of a rect. */
export const lerpRect = (a: Rect, b: Rect, t: number): Rect => ({
  x: a.x + (b.x - a.x) * t,
  y: a.y + (b.y - a.y) * t,
  w: a.w + (b.w - a.w) * t,
  h: a.h + (b.h - a.h) * t,
});

// ---- the spine ----------------------------------------------------------------

/**
 * Trunk, rail and stubs. The trunk leaves the CORTEX plate, the rail runs down
 * the left gutter, and each stub feeds one panel. One rail rather than a mesh:
 * it reads as distribution and coordination, not as a network diagram.
 */
export const SPINE = {
  trunkTop: 356,
  trunkBottom: 420,
  railX: 120,
  railTop: 420,
  railBottom: 1590,
  stubX: 180,
  /** One per agent panel, at its vertical centre. */
  stubY: [710, 1150, 1590] as const,
} as const;

// ---- the mission plate ---------------------------------------------------------

export const CHIP = {
  cx: 540,
  y: 300,
  h: 56,
  /**
   * Width of the plate while it still carries the command, measured from the
   * rendered line: "Build a product analytics dashboard." is 36 mono glyphs and
   * runs to ~871 px at 40 px, so the plate has to be 910 wide to hold it with
   * margin. It contracts to plateW as the type shrinks on the way up.
   */
  commandW: 910,
  /** Height of the plate while it holds the command. */
  commandH: 76,
  /** Width of the plate once it has become the mission statement. */
  plateW: 620,
  /** Width once it becomes the CORTEX lockup. */
  lockupW: 430,
} as const;

/** The command, in the word groups it types in. */
export const COMMAND_GROUPS = ["Build a", "product", "analytics", "dashboard."] as const;

/** The rule the opening pulse crosses, and the command's underline. */
export const RULE = { cx: 540, y: 900, w: 160, h: 2 } as const;

// ---- the agent stage ------------------------------------------------------------

export const PANEL: Rect[] = [
  { x: 180, y: 560, w: 820, h: 300 },
  { x: 180, y: 1000, w: 820, h: 300 },
  { x: 180, y: 1440, w: 820, h: 300 },
];

export const PANEL_HEADER_H = 56;

export type AgentSpec = {
  id: string;
  index: string;
  role: string;
  status: string;
  /** Progress rhythm: three deliberately different patterns. */
  rhythm: { step: number; offset: number };
};

export const AGENTS: AgentSpec[] = [
  {
    id: "interface",
    index: "AGENT 01",
    role: "INTERFACE",
    status: "BUILDING UI",
    rhythm: { step: 7, offset: 0 },
  },
  {
    id: "data",
    index: "AGENT 02",
    role: "DATA",
    status: "PROCESSING DATA",
    rhythm: { step: 0, offset: 0.18 },
  },
  {
    id: "tests",
    index: "AGENT 03",
    role: "TESTS",
    status: "RUNNING CHECKS",
    rhythm: { step: 9, offset: 0.4 },
  },
];

/**
 * Agent 01's body holds three wireframe component blocks. They are the blocks
 * that become the three KPI cards, which is what makes the transformation read
 * as one system rather than a crossfade.
 */
export const WIRE_BLOCKS: Rect[] = [
  { x: 210, y: 692, w: 246, h: 140 },
  { x: 476, y: 692, w: 246, h: 140 },
  { x: 742, y: 692, w: 246, h: 140 },
];

/** The thin bar above them, which fades rather than morphs. */
export const WIRE_BAR: Rect = { x: 210, y: 644, w: 760, h: 26 };

/** Agent 02's body: an abstract flow of nodes and a rising mini chart. */
export const DATA_PLOT: Rect = { x: 210, y: 1084, w: 760, h: 148 };

/** Agent 03's body: a grid of check cells. */
export const TEST_GRID = { x: 210, y: 1484, w: 760, rows: 4, cols: 3 } as const;

// ---- the dashboard ----------------------------------------------------------------

export const DASH = {
  header: { x: 180, y: 560, w: 820, h: 80 } as Rect,
  kpis: [
    { x: 180, y: 660, w: 260, h: 168 },
    { x: 460, y: 660, w: 260, h: 168 },
    { x: 740, y: 660, w: 260, h: 168 },
  ] as Rect[],
  chart: { x: 180, y: 860, w: 820, h: 430 } as Rect,
  aux: { x: 180, y: 1340, w: 820, h: 220 } as Rect,
} as const;

export const CHART = {
  title: "SESSIONS",
  plot: { x: 210, y: 956, w: 760, h: 250 } as Rect,
  labelY: 1222,
  /** Period selector, inside the chart card's header row. */
  selector: { x: 644, y: 892, w: 100, h: 40 } as const,
  periods: ["7 DAYS", "30 DAYS", "90 DAYS"] as const,
} as const;

export const AUX = {
  title: "TRAFFIC SOURCES",
  rows: ["REFERRAL", "DIRECT", "SEARCH", "SOCIAL"] as const,
  firstY: 1408,
  rowStep: 35,
  labelX: 210,
  trackX: 380,
  trackW: 590,
  barH: 12,
} as const;

/** Where the stylised cursor starts and what it selects. */
export const POINTER = {
  from: { x: 760, y: 1200 } as Pt,
  to: { x: 820, y: 912 } as Pt,
} as const;

export type KpiSpec = {
  label: string;
  /** Format the interpolated number. */
  format: (v: number) => string;
  caption: string;
};

export const KPIS: KpiSpec[] = [
  { label: "ACTIVE USERS", format: (v) => Math.round(v).toLocaleString("en-US"), caption: "unique" },
  { label: "CONVERSION", format: (v) => `${v.toFixed(1)}%`, caption: "sign-up rate" },
  { label: "RETENTION", format: (v) => `${Math.round(v)}%`, caption: "day 30" },
];

/**
 * Two deterministic demo states. The 7-day state is deliberately volatile and
 * the 30-day state a steady climb, so the filter visibly changes the picture
 * instead of merely recolouring it.
 */
export const DATA = {
  a: {
    period: "7 DAYS",
    values: [2140, 3.4, 71],
    chart: [0.40, 0.68, 0.30, 0.74, 0.36, 0.62, 0.28, 0.70, 0.44, 0.58, 0.32, 0.66],
    labels: ["MON", "TUE", "THU", "SAT"],
    aux: [0.62, 0.48, 0.35, 0.22],
  },
  b: {
    period: "30 DAYS",
    values: [8412, 4.2, 63],
    chart: [0.18, 0.24, 0.31, 0.29, 0.38, 0.45, 0.51, 0.49, 0.60, 0.68, 0.76, 0.85],
    labels: ["01", "10", "20", "30"],
    aux: [0.44, 0.55, 0.61, 0.30],
  },
} as const;

// ---- the benefit headlines ----------------------------------------------------------

export const BENEFIT_COPY = ["PARALLEL EXECUTION", "UNIFIED VISIBILITY", "COORDINATED WORKFLOW"] as const;

/**
 * Each benefit is set as two lines, on its own words.
 *
 * One line does not fit: "COORDINATED WORKFLOW" measures ~1055 px at 64 px and
 * the safe width is 920 — and dropping the type far enough to fit would make it
 * smaller than the brand wordmark on the end card, inverting the hierarchy. Two
 * lines keeps 64 px and, because the longest word is 11 glyphs, leaves the
 * headline clear of the spine at x=120 as well.
 */
export const BENEFIT = { x: 180, top: 405, size: 64, tagAbove: 34 } as const;

// ---- the end card ---------------------------------------------------------------------

export const ENDCARD = {
  // Placed so the block reads centred in a 9:16 frame while staying clear of
  // the platform chrome that covers the top and bottom of a Reel.
  signature: { top: 520, size: 94, leading: 128 } as const,
  rule: { top: 802, w: 160 } as const,
  mark: { top: 846, logo: 76, wordTop: 944, wordSize: 60 } as const,
  build: { top: 1068, size: 54 } as const,
  beta: { top: 1168, w: 360, h: 76, size: 40 } as const,
  domain: { top: 1308, size: 38 } as const,
} as const;

export const SIGNATURE = ["MORE AGENTS.", "ONE DIRECTION."] as const;

export const BRAND = {
  word: "CORTEX",
  build: "BUILD WITH CORTEX.",
  beta: "JOIN THE BETA",
  domain: "cortex-ai.pntr.dev",
  url: "https://cortex-ai.pntr.dev/",
} as const;

/** The end card container spans the safe width so lines centre by themselves. */
export const SAFE_LEFT = 80;
export const SAFE_W = 920;
