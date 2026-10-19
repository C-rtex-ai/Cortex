// V5 scene data: the four terminals, the scene-3 coordination mishaps, and the
// scene-4 pipeline geometry. Everything here is illustrative motion-graphics
// data — conceptual metaphors, not product telemetry or claims.

export type Pt = { x: number; y: number };
export type Rect = { x: number; y: number; w: number; h: number };

// ---- the developer's terminal ------------------------------------------------

export const HERO = {
  title: "WORKSPACE",
  rows: ["scope the fix", "write the change", "run checks"],
  row4: "dispatch · implement · test · review",
  s1: { x: 140, y: 800, w: 800, h: 320 } as Rect,
  s2: { x: 140, y: 570, w: 800, h: 320 } as Rect,
} as const;

/** Hero task marker label — the one task the whole film follows. */
export const TASK_LABEL = "task · retry-fix";

// ---- the three agents ---------------------------------------------------------

export type AgentSpec = {
  id: "implement" | "test" | "review";
  title: string;
  rows: [string, string];
  /** Chosen position while the team assembles (scenes 2-3). */
  stage: Rect;
  /** Final aligned cell on the pipeline (scene 4). */
  grid: Rect;
  col: 0 | 1 | 2;
  drift: { phase: number; speed: number; amp: number };
};

export const AGENTS: AgentSpec[] = [
  {
    id: "implement",
    title: "IMPLEMENT",
    rows: ["apply the patch", "stage the diff"],
    stage: { x: 72, y: 1000, w: 312, h: 248 },
    grid: { x: 72, y: 1180, w: 288, h: 260 },
    col: 0,
    drift: { phase: 0.6, speed: 0.024, amp: 5 },
  },
  {
    id: "test",
    title: "TEST",
    rows: ["run the suite", "triage output"],
    stage: { x: 384, y: 1100, w: 312, h: 248 },
    grid: { x: 396, y: 1180, w: 288, h: 260 },
    col: 1,
    drift: { phase: 2.4, speed: 0.03, amp: 6 },
  },
  {
    id: "review",
    title: "REVIEW",
    rows: ["walk the diff", "leave notes"],
    stage: { x: 696, y: 1000, w: 312, h: 248 },
    grid: { x: 720, y: 1180, w: 288, h: 260 },
    col: 2,
    drift: { phase: 4.3, speed: 0.021, amp: 5 },
  },
];

// ---- scene 3 · the four readable mishaps --------------------------------------

/** 1 · a task heads straight down to the wrong terminal. */
export const WRONG_ROUTE: Pt[] = [
  { x: 540, y: 898 },
  { x: 540, y: 1100 },
];

/** 1b · the correction: over the corridor, then down into the right terminal. */
export const CORRECT_ROUTE: Pt[] = [
  { x: 540, y: 898 },
  { x: 852, y: 898 },
  { x: 852, y: 1000 },
];

/** 2 · outputs fly into a review tray; the third never lands (yet). */
export const TRAY = {
  headerLeft: 386,
  headerTop: 1540,
  chipCy: 1596,
  slots: [432, 540, 648] as const,
} as const;

export const CHIP_FLIGHTS: ReadonlyArray<{
  from: Pt;
  slot: number;
}> = [
  { from: { x: 228, y: 1248 }, slot: 0 },
  { from: { x: 540, y: 1348 }, slot: 1 },
  { from: { x: 852, y: 1248 }, slot: 2 },
];

/** Where the pending output hovers before the reorganisation. */
export const PENDING_HOVER: Pt = { x: 648, y: 1480 };

/** 3 · a handoff line stops short of its destination. */
export const SHORT_LINE: Pt[] = [
  { x: 384, y: 1060 },
  { x: 560, y: 1060 },
];

/** 4 · extra task markers compete for attention (position + ping frame). */
export const COMPETING: ReadonlyArray<{ at: Pt; t: number }> = [
  { at: { x: 180, y: 968 }, t: 536 },
  { at: { x: 420, y: 1030 }, t: 544 },
  { at: { x: 540, y: 1420 }, t: 552 },
  { at: { x: 760, y: 968 }, t: 560 },
  { at: { x: 940, y: 1260 }, t: 568 },
  { at: { x: 240, y: 1460 }, t: 576 },
];

// ---- scene 4 · the pipeline ----------------------------------------------------

/** Dispatch point on the hero's bottom edge (recomputed live while it moves). */
export const PORT_X = 540;

export const PIPELINE = {
  railY: 1040,
  dropY: 1180,
  cols: [216, 540, 864] as const,
} as const;

export const polyLength = (pts: Pt[]): number => {
  let len = 0;
  for (let i = 1; i < pts.length; i++) {
    len += Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
  }
  return len;
};

/** Point at normalised distance t (0-1) along a polyline. */
export const pointOnPoly = (pts: Pt[], t: number): Pt => {
  const total = polyLength(pts);
  let d = Math.max(0, Math.min(1, t)) * total;
  for (let i = 1; i < pts.length; i++) {
    const seg = Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
    if (d <= seg || i === pts.length - 1) {
      const k = seg === 0 ? 0 : d / seg;
      return {
        x: pts[i - 1].x + (pts[i].x - pts[i - 1].x) * k,
        y: pts[i - 1].y + (pts[i].y - pts[i - 1].y) * k,
      };
    }
    d -= seg;
  }
  return pts[pts.length - 1];
};

// ---- copy positions -------------------------------------------------------------

export const COPY = {
  s1: { aTop: 490, bTop: 606, size: 94 },
  s2: { aTop: 290, bTop: 406, size: 94 },
  s3: { aTop: 300, bTop: 362, size: 54 },
  s4: { aTop: 300, aSize: 64, bTop: 400, bSize: 96 },
} as const;

// ---- endcard (established lockup) ----------------------------------------------

export const ENDCARD = {
  logo: { x: 436, y: 640, size: 208, in: [880, 902] as const },
  word: { top: 916, in: [894, 914] as const },
  rule: { top: 1084, w: 480, in: [908, 934] as const },
  tagline: { top: 1132, in: [922, 938] as const },
  url: { top: 1216, in: [936, 952] as const },
} as const;
