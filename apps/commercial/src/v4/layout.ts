// V4 scene data: the field of execution streams, the scene-3 coordination
// overhead choreography, and the scene-4/5 coordination graph geometry.
// Everything here is illustrative motion-graphics data — no product claims.

export type Pt = { x: number; y: number };
export type Rect = { x: number; y: number; w: number; h: number };

export type WindowSpec = {
  title: string;
  rows: [string, string, string];
  appear: number;
  start: Rect;
  scatter: Rect;
  fan: readonly [number, number];
  reorg: Pt;
  col: 0 | 1 | 2;
  drift: { phase: number; speed: number; amp: number };
  origin: boolean;
};

export const HERO: Rect = { x: 200, y: 820, w: 620, h: 360 };

export const WINDOWS: WindowSpec[] = [
  {
    title: "stream · 01",
    rows: ["plan the change", "edit two files", "run checks"],
    appear: 4,
    start: { ...HERO },
    scatter: { ...HERO },
    fan: [0, 0],
    reorg: { x: 400, y: 980 },
    col: 1,
    drift: { phase: 0.4, speed: 0.021, amp: 2.5 },
    origin: true,
  },
  {
    title: "stream · 02",
    rows: ["queue the review", "walk the diff", "leave notes"],
    appear: 30,
    start: { x: HERO.x + 56, y: HERO.y + 56, w: HERO.w, h: HERO.h },
    scatter: { x: 72, y: 580, w: 288, h: 250 },
    fan: [130, 178],
    reorg: { x: 80, y: 980 },
    col: 0,
    drift: { phase: 2.2, speed: 0.027, amp: 3.2 },
    origin: false,
  },
  {
    title: "stream · 03",
    rows: ["map the call sites", "group by module", "stage the patch"],
    appear: 48,
    start: { x: HERO.x + 112, y: HERO.y + 112, w: HERO.w, h: HERO.h },
    scatter: { x: 720, y: 580, w: 288, h: 250 },
    fan: [134, 184],
    reorg: { x: 720, y: 980 },
    col: 2,
    drift: { phase: 4.1, speed: 0.023, amp: 2.8 },
    origin: false,
  },
  {
    title: "stream · 04",
    rows: ["index the symbols", "scan references", "order the moves"],
    appear: 150,
    start: { x: 396, y: 580, w: 288, h: 250 },
    scatter: { x: 396, y: 580, w: 288, h: 250 },
    fan: [0, 0],
    reorg: { x: 400, y: 1230 },
    col: 1,
    drift: { phase: 1.3, speed: 0.03, amp: 3.4 },
    origin: false,
  },
  {
    title: "stream · 05",
    rows: ["draft the test", "run the suite", "triage output"],
    appear: 182,
    start: { x: 72, y: 1240, w: 420, h: 260 },
    scatter: { x: 72, y: 1240, w: 420, h: 260 },
    fan: [0, 0],
    reorg: { x: 80, y: 1230 },
    col: 0,
    drift: { phase: 3.4, speed: 0.025, amp: 2.6 },
    origin: false,
  },
  {
    title: "stream · 06",
    rows: ["sync the branch", "resolve imports", "hold for review"],
    appear: 214,
    start: { x: 532, y: 1240, w: 448, h: 260 },
    scatter: { x: 532, y: 1240, w: 448, h: 260 },
    fan: [0, 0],
    reorg: { x: 720, y: 1230 },
    col: 2,
    drift: { phase: 5.2, speed: 0.022, amp: 3.0 },
    origin: false,
  },
];

// ---- scene 3 · the hidden cost ---------------------------------------------

/** One task bouncing between three contexts (elbow polylines, drawn in order). */
export const TASK_LEGS: ReadonlyArray<{
  from: Pt;
  to: Pt;
  via?: Pt[];
  draw: readonly [number, number];
  move: readonly [number, number];
  land: number;
}> = [
  {
    from: { x: 40, y: 958 },
    to: { x: HERO.x, y: 1000 },
    draw: [316, 336],
    move: [318, 338],
    land: 340,
  },
  {
    from: { x: 510, y: 1180 },
    to: { x: 282, y: 1240 },
    draw: [348, 362],
    move: [350, 366],
    land: 368,
  },
  {
    from: { x: 282, y: 1500 },
    to: { x: 706, y: 842 },
    via: [
      { x: 620, y: 1500 },
      { x: 620, y: 842 },
    ],
    draw: [392, 416],
    move: [394, 420],
    land: 422,
  },
];

/** Attention pulses — every stream demands a turn, twice, quicker each time. */
export const PULSE_TIMES = (i: number): readonly [number, number] => [
  424 + i * 3,
  446 + i * 3,
];

/** A handoff line overshoots its stream, then reroutes to the right one. */
export const REDIRECT = {
  wrong: {
    points: [
      { x: 864, y: 830 },
      { x: 864, y: 1062 },
      { x: 756, y: 1062 },
      { x: 756, y: 1240 },
    ] as Pt[],
    draw: [452, 468] as const,
    fade: [476, 486] as const,
    flash: 468,
  },
  correct: {
    points: [
      { x: 864, y: 830 },
      { x: 864, y: 1062 },
      { x: 282, y: 1062 },
      { x: 282, y: 1240 },
    ] as Pt[],
    draw: [490, 510] as const,
    land: 512,
  },
};

/** Outputs fly into a review tray while previous ones are still pending. */
export const TRAY = {
  headerIn: [344, 358] as const,
  headerLeft: 386,
  headerTop: 1512,
  chipW: 92,
  chipH: 40,
  chipCy: 1566,
  slots: [432, 540, 648] as const,
};

export const CHIP_FLIGHTS: ReadonlyArray<{
  from: Pt;
  fly: readonly [number, number];
  slot: number;
}> = [
  { from: { x: 600, y: 1500 }, fly: [352, 382], slot: 0 },
  { from: { x: 492, y: 1370 }, fly: [402, 432], slot: 1 },
  { from: { x: 216, y: 830 }, fly: [448, 478], slot: 2 },
];

// ---- scenes 4-5 · the coordination graph -----------------------------------

/** Window columns/rows on the graph; windows map by their `reorg` point. */
export const GRAPH = {
  node: { x: 396, y: 744, w: 288, h: 84 },
  nodeIn: [598, 618] as const,
  trunk: {
    points: [
      { x: 540, y: 828 },
      { x: 540, y: 892 },
    ] as Pt[],
    draw: [618, 630] as const,
  },
  rail: {
    points: [
      { x: 220, y: 892 },
      { x: 860, y: 892 },
    ] as Pt[],
    draw: [628, 644] as const,
  },
  cols: [220, 540, 860] as const,
  rowTop: 980,
  rowBottom: 1230,
  drops: [642, 648, 654] as const,
  dropDur: 12,
  links: [660, 666, 672] as const,
  linkDur: 12,
  breatheFrom: 640,
  /** Coloured flashes riding each column's relationship during the insight. */
  flashes: [740, 754, 768] as const,
  flashDur: 12,
};

export const INSIGHT = {
  aTop: 1478,
  bTop: 1452,
  ruleTop: 1670,
  ruleW: 280,
} as const;

export const ENDCARD = {
  logo: { x: 436, y: 640, size: 208, in: [880, 902] as const },
  word: { top: 916, in: [894, 914] as const },
  rule: { top: 1084, w: 480, in: [908, 934] as const },
  tagline: { top: 1132, in: [922, 938] as const },
  url: { top: 1216, in: [936, 952] as const },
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
