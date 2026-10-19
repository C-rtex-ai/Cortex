import { useCurrentFrame } from "remotion";
import { cameraPose, CameraPose } from "./timeline";

/**
 * Cinematic camera.
 *
 * The camera is a pure function of the frame. It exposes the focus point and
 * scale for the current frame; the scene applies it to every module, weighted
 * by each module's depth, so the layers move relative to each other while the
 * camera travels.
 */
export const useCamera = (): CameraPose => {
  const frame = useCurrentFrame();
  return cameraPose(frame);
};

/**
 * Depth-based parallax factor for a module.
 * Near layers travel slightly more than far layers, which reads as depth
 * without depending on a 3D renderer.
 */
export const parallax = (depth: number, strength: number): number =>
  1 + (depth - 0.5) * strength;
