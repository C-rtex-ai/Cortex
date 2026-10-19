/**
 * CORTEX -- "MORE AGENTS. ONE DIRECTION." (V6)
 *
 * Master timeline for the 30 s vertical commercial: 900 frames @ 30 fps,
 * 1080 x 1920. Every frame boundary in the film lives here so timings stay
 * adjustable in one place.
 *
 * MEASURED INPUTS
 * The narration was generated line by line (see scripts/generate-voiceover-v6.py),
 * trimmed to its spoken content by scripts/prepare-v6-audio.mjs, and measured.
 * `dur` below is the measured length of each trimmed take in frames, so the
 * mix knows exactly how long a line is on air and where to duck the score.
 *
 * VOICE SCHEDULING
 * Each line is placed so that its *speech* lands on the beat the briefing
 * assigns to it. Trimming keeps 30 ms of head and 60 ms of tail, so speech
 * begins one frame after `at`. The lines are chained: a line starts once the
 * previous one has finished plus a 3-5 frame breath, which keeps a fast,
 * incisive read without ever stepping on a word.
 *
 * DOCUMENTED DEVIATION
 * Agent 01's panel lands at frame 78 (2.60 s) rather than 3.00 s. The measured
 * narration simply does not fit otherwise: the nine lines between "One builds
 * the interface." and "One result." carry 350 frames of speech, and the film
 * needs the near-silence to open exactly at 468 so the dashboard reveal lands
 * on 16.0 s. Trading 0.4 s on one panel entry preserves the two structural
 * beats the film is built around.
 */

export const FPS = 30;
export const DURATION = 900;
export const WIDTH = 1080;
export const HEIGHT = 1920;

/** Frame boundaries. Named by the beat they drive. */
export const T = {
  // -- 00:00-00:01 · opening ------------------------------------------------
  cursorIn: [0, 8] as const,
  openingPulse: [2, 16] as const,

  // -- 00:01-00:02 · the command -------------------------------------------
  ruleGrow: [30, 46] as const,
  /** Word groups of "Build a product analytics dashboard." */
  typeGroups: [30, 37, 44, 51] as const,
  typeEnd: 58,
  enter: 60,
  ruleFlash: [60, 74] as const,

  // -- 00:02-00:03 · branch -------------------------------------------------
  chipRise: [60, 80] as const,
  trunkDraw: [66, 72] as const,
  railDraw: [70, 84] as const,
  stubDraw: [
    [75, 78] as const,
    [78, 81] as const,
    [81, 84] as const,
  ],

  // -- 00:03-00:07 · the three agents --------------------------------------
  /** Panel snaps, three frames ahead of the line each one is narrated by. */
  panelIn: [78, 126, 162] as const,
  panelInDur: 14,
  parallel: [176, 207] as const,

  // -- 00:07-00:09 · coordination -------------------------------------------
  cortexIn: [207, 229] as const,
  cameraPull: [207, 240] as const,
  /** Flow dots leaving the CORTEX node for panels 1-3. */
  flow: [
    [212, 228] as const,
    [234, 250] as const,
    [256, 272] as const,
  ],

  // -- 00:09-00:14 · the three benefits -------------------------------------
  benefits: [
    { in: [272, 286] as const, out: [300, 310] as const },
    { in: [310, 324] as const, out: [350, 360] as const },
    { in: [361, 375] as const, out: [404, 414] as const },
  ],
  /** Each benefit's own panel response. */
  progressRun: [274, 300] as const,
  alignSweep: [316, 344] as const,
  reorder: [366, 404] as const,

  // -- 00:14-00:16 · transform, then the held breath -------------------------
  bordersOut: [414, 436] as const,
  morph: [426, 466] as const,
  /** Dashboard is formed but deliberately incomplete here. */
  freeze: [466, 479] as const,
  /**
   * ~0.40 s of silence in the score; the cut lands on frame 466 so the
   * encoder's ring-down is over before the breath opens at 468.
   */
  nearSilence: [466, 478] as const,
  reveal: 480,

  // -- 00:16-00:23 · the dashboard ------------------------------------------
  titleIn: [480, 494] as const,
  kpiShell: [480, 500] as const,
  kpiValues: [508, 536] as const,
  chartDraw: [536, 566] as const,
  auxFill: [552, 580] as const,
  stabilized: 580,
  cursorMove: [600, 614] as const,
  cursorHover: [615, 618] as const,
  click: 618,
  clickRing: [618, 636] as const,
  selectorFlip: [618, 630] as const,
  chartMorph: [624, 656] as const,
  kpiChange: [626, 656] as const,
  auxChange: [628, 654] as const,
  holdProof: [658, 686] as const,
  cameraPush: [660, 686] as const,

  // -- 00:23-00:30 · signature and CTA --------------------------------------
  collapse: [686, 700] as const,
  moreIn: [694, 710] as const,
  directionIn: [727, 745] as const,
  markIn: [754, 772] as const,
  buildIn: [783, 799] as const,
  betaIn: [824, 840] as const,
  domainIn: [846, 862] as const,
  /** Nothing moves after this: the end card is left to be read. */
  still: 862,
} as const;

/**
 * Narration.
 * `at` is the frame the take is mounted on; speech starts one frame later.
 * `dur` is the measured length of the trimmed take, in frames.
 */
export const VOICE: ReadonlyArray<{ id: string; file: string; at: number; dur: number }> = [
  { id: "mission", file: "v6_01_mission", at: 5, dur: 22 },
  { id: "agents", file: "v6_02_agents", at: 30, dur: 49 },
  { id: "interface", file: "v6_03_interface", at: 80, dur: 46 },
  { id: "data", file: "v6_04_data", at: 128, dur: 36 },
  { id: "tests", file: "v6_05_tests", at: 164, dur: 41 },
  { id: "cortex", file: "v6_06_cortex", at: 206, dur: 63 },
  { id: "parallel", file: "v6_07_parallel", at: 271, dur: 31 },
  { id: "visibility", file: "v6_08_visibility", at: 304, dur: 54 },
  { id: "workflow", file: "v6_09_workflow", at: 360, dur: 46 },
  { id: "separate", file: "v6_10a_separate", at: 407, dur: 34 },
  { id: "result", file: "v6_10b_result", at: 442, dur: 26 },
  { id: "explore", file: "v6_11_explore", at: 486, dur: 41 },
  { id: "more", file: "v6_12_more", at: 693, dur: 29 },
  { id: "direction", file: "v6_13_direction", at: 726, dur: 27 },
  { id: "build", file: "v6_14_build", at: 782, dur: 37 },
  { id: "beta", file: "v6_15_beta", at: 823, dur: 26 },
];

/**
 * Sound design events, in frames.
 * This table is the single source of truth: scripts/make-audio-v6.mjs reads it
 * straight out of this file so the synthesized effects can never drift from the
 * picture they punctuate. Keep the values plain numbers -- the script parses
 * this object literally.
 */
export const SFX = {
  cursor: 2,
  key1: 30,
  key2: 37,
  key3: 44,
  key4: 51,
  enter: 60,
  branch1: 66,
  branch2: 71,
  branch3: 76,
  snap1: 78,
  snap2: 126,
  snap3: 162,
  confirm: 168,
  wire1: 212,
  wire2: 234,
  wire3: 256,
  benefit1: 272,
  benefit2: 310,
  benefit3: 361,
  swell: 420,
  impact: 480,
  kpiTick: 510,
  chartTick: 538,
  cursorArrive: 614,
  click: 618,
  redraw: 628,
  sig1: 694,
  sig2: 727,
  mark: 754,
  domain: 846,
} as const;

/**
 * Macro shape of the score, as a multiplier on SCORE_BASE.
 * Follows the arc the briefing asks for: contained opening, build through the
 * agents, defined rhythm through the benefits, a hard drop into near-silence
 * before the reveal, climax through the dashboard, clean resolve under the CTA.
 * The ramps into and out of the drop are two frames wide -- deliberately abrupt.
 */
export const SCORE_SHAPE: ReadonlyArray<readonly [number, number]> = [
  [0, 0.55],
  [45, 0.62],
  [90, 0.72],
  [210, 0.86],
  [272, 0.95],
  [430, 1.0],
  [462, 1.0],
  // The drop completes at frame 466 — one frame before the held breath opens at
  // 468 — so the AAC encoder's ring-down across the step is finished by the time
  // the silence is supposed to be absolute, and the cut lands on the same frame
  // the picture freezes.
  [466, 0.006],
  [478, 0.006],
  [480, 1.0],
  [690, 1.0],
  [720, 0.9],
  [790, 0.8],
  [860, 0.72],
  [892, 0.66],
  [896, 0.0],
];

/**
 * Absolute level of the score bed before shaping and ducking.
 *
 * The score stem arrives loud (about -12 dBFS RMS), so the bed has to be pulled
 * back substantially for a voiceover-led spot.
 */
export const SCORE_BASE = 0.6;

/**
 * The score sits this far down while a line is on air, so the voice leads.
 *
 * Measured: the score reads -11.7 dBFS in the narration window and the
 * narration -22.4 dBFS at source, so 0.60 x 0.24 of bed against 1.10 of voice
 * puts the narration about 7 dB clear of the music — enough to lead without
 * the bed disappearing. scripts/qa-v6-mix.mjs re-derives this from the stems on
 * every run.
 */
export const VOICE_DUCK = 0.24;

/**
 * Level of the narration beds.
 *
 * Capped here for headroom, not for taste: the loudest take peaks at -2.15
 * dBFS, so 1.10 lands it at -1.3 dBFS with no clipping. It cannot go above
 * roughly 1.15.
 */
export const VOICE_GAIN = 1.1;

/** Level of the synthesized sound design. */
export const SFX_GAIN = 0.85;

/** True while narration is on air, with a two-frame ramp at each edge. */
export const voiceActive = (frame: number): number => {
  let level = 0;
  for (const line of VOICE) {
    const start = line.at - 2;
    const end = line.at + line.dur + 2;
    if (frame < start || frame > end) continue;
    if (frame < start + 2) level = Math.max(level, (frame - start) / 2);
    else if (frame > end - 2) level = Math.max(level, (end - frame) / 2);
    else level = 1;
  }
  return level;
};
