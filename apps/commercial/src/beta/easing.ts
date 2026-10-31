// Easing presets used across the beta scenes. Remotion's `Easing` object ships
// the primitives (cubic, back, in, out, bezier) but not the out*/in* presets,
// so the beta folder defines them once here.
import { Easing as REasing } from "remotion";

export const Easing = Object.assign({}, REasing, {
  outCubic: REasing.out(REasing.cubic),
  inCubic: REasing.in(REasing.cubic),
  outBack: REasing.out(REasing.back(1.70158)),
});
