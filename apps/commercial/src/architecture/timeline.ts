import { Easing } from "remotion";

/**
 * Easing used for deterministic camera interpolation.
 */
const cameraEasing = Easing.inOut(Easing.bezier(0.3, 0, 0.7, 1));

/**
 * Frame schedule for "THE ARCHITECTURE OF ORDER" (40 s @ 30 fps).
 *
 * Every value is an absolute frame inside the composition. Scene changes,
 * module movements, green connections and the brand cut are all driven by
 * this timeline, so the film renders deterministically frame by frame.
 */

export const TOTAL_FRAMES = 1200;

/** Scene boundaries (frame ranges). */
export const SCENE = {
  /** 00:00–00:07 — macro ambiguity, the first movement. */
  opening: { from: 0, to: 210 },
  /** 00:07–00:16 — lateral sweep, the internal mechanism. */
  mechanism: { from: 210, to: 480 },
  /** 00:16–00:26 — receding camera, the chain reaction expands. */
  throughStructure: { from: 480, to: 780 },
  /** 00:26–00:33 — full reveal, nearly complete. */
  reveal: { from: 780, to: 990 },
  /** 00:33–00:36 — perfect alignment. */
  alignment: { from: 990, to: 1080 },
  /** 00:36–00:40 — static brand card. */
  brand: { from: 1080, to: TOTAL_FRAMES },
} as const;

/** Frame at which the monolith is replaced by the static brand card. */
export const BRAND_FROM = SCENE.brand.from;

/** Easing used for every deterministic module movement. */
export const moveEasing = Easing.inOut(Easing.cubic);

/** Camera pose at a given frame, interpolated between the keyframes. */
export type CameraPose = {
  /** Focus point in SVG coordinates. */
  focusX: number;
  focusY: number;
  /** Uniform scale applied to the scene. */
  scale: number;
};

export type CameraKeyframe = CameraPose & { frame: number };

/** Strength of the depth parallax between near and far layers. */
export const PARALLAX = 0.14;

/** Screen centre of the composition, in SVG coordinates. */
export const VIEW_CENTER_X = 540;
export const VIEW_CENTER_Y = 960;

/**
 * Camera language:
 *  - frames 0–210: locked-off macro; the first module moves inside the shot.
 *  - frames 210–480: controlled lateral sweep revealing the internal depth.
 *  - frames 480–780: the camera recedes and the scale of the object is read.
 *  - frames 780–990: progressive pullback to the complete silhouette.
 *  - from 990: the camera is completely stationary until the brand cut.
 */
export const CAMERA: CameraKeyframe[] = [
  { frame: 0, focusX: 436, focusY: 560, scale: 2.7 },
  { frame: 210, focusX: 452, focusY: 600, scale: 2.4 },
  { frame: 480, focusX: 505, focusY: 800, scale: 1.88 },
  { frame: 780, focusX: 540, focusY: 970, scale: 1.6 },
  { frame: 990, focusX: 540, focusY: 1000, scale: 1.42 },
];

const clamp = (value: number, min: number, max: number): number =>
  Math.max(min, Math.min(max, value));

const lerp = (a: number, b: number, t: number): number => a + (b - a) * t;

/** Interpolate between neighbouring camera keyframes; outside, clamp. */
export const cameraPose = (frame: number): CameraPose => {
  const keys = CAMERA;
  if (keys.length === 0) {
    return { focusX: VIEW_CENTER_X, focusY: VIEW_CENTER_Y, scale: 1 };
  }
  const first = keys[0];
  const last = keys[keys.length - 1];
  if (frame <= first.frame) {
    return first;
  }
  if (frame >= last.frame) {
    return last;
  }
  let index = 0;
  while (index + 2 < keys.length && keys[index + 1].frame <= frame) {
    index += 1;
  }
  const from = keys[index];
  const to = keys[index + 1];
  const span = Math.max(1, to.frame - from.frame);
  const t = cameraEasing(clamp((frame - from.frame) / span, 0, 1));
  return {
    focusX: lerp(from.focusX, to.focusX, t),
    focusY: lerp(from.focusY, to.focusY, t),
    scale: lerp(from.scale, to.scale, t),
  };
};

/** A single internal module and when it starts moving and lands. */
export type Movement = {
  id: string;
  start: number;
  land: number;
};

/**
 * Internal movements, in order:
 *  - l1: the first movement (scene 1).
 *  - l2: released by l1 (scene 1).
 *  - l3 / midLeft: released in turn (scene 2).
 *  - midRight: the axis slot forms (scene 3).
 *  - rightRail: the last interior rail (scene 3 → 4).
 *  - baseLeft / baseRight: the lower section closes (scene 4).
 *  - fin: closes the interrupted axis (scene 5).
 *
 * The module geometry lives in Monolith.tsx; these are the same frames,
 * kept here as the single readable schedule for the whole film.
 */
export const MOVEMENTS: Movement[] = [
  { id: "l1", start: 20, land: 90 },
  { id: "l2", start: 120, land: 200 },
  { id: "l3", start: 240, land: 330 },
  { id: "midLeft", start: 350, land: 470 },
  { id: "midRight", start: 520, land: 640 },
  { id: "rightRail", start: 690, land: 800 },
  { id: "baseLeft", start: 830, land: 900 },
  { id: "baseRight", start: 920, land: 975 },
  { id: "fin", start: 1020, land: 1060 },
];

/** Frames on which a contact is made (a module reaches its destination). */
export const CONTACT_FRAMES: number[] = MOVEMENTS.map(
  (movement) => movement.land,
);

/**
 * Green structural connections appear just after a contact is made.
 * Each entry describes where the recessed green line appears.
 */
export type GreenConnection = {
  /** Frame from which the connection is visible. */
  from: number;
  /** x position (in SVG coordinates) of the recessed line. */
  x?: number;
  /** y range (in SVG coordinates) covered by the connection. */
  yTop: number;
  yBottom: number;
};

export const GREEN_CONNECTIONS: GreenConnection[] = [
  { from: 90, yTop: 560, yBottom: 640 },
  { from: 470, yTop: 940, yBottom: 1020 },
  { from: 640, yTop: 1200, yBottom: 1280 },
  { from: 800, x: 652, yTop: 460, yBottom: 580 },
];
