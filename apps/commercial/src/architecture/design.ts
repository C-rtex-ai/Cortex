import { palette } from "../theme";

/**
 * Design tokens for the monolith.
 * Every value is derived from the official Cortex palette so that the film
 * keeps one material and lighting identity across the whole timeline.
 */

export const DESIGN = {
  /** Primary background (#0D0F0E). */
  background: palette.bg,
  /** Primary surface (#151816). */
  surface: palette.surface,
  /** Structural borders (#2A2E2B). */
  border: palette.border,
  /** Forest-green accent — structural connections only. */
  accent: palette.primary,

  /** Matte graphite ramp. Dark but never erased by the black void. */
  graphiteLight: "#33383A",
  graphiteMid: "#262A28",
  graphiteDeep: "#1B1E1C",
  /** Recessed internal plates read darker than the main slabs. */
  recessed: "#191C1A",
  /** Controlled edge highlight on selected slab edges. */
  edge: "#454B48",

  /** Typography. */
  text: palette.text,
  textSecondary: palette.textSecondary,
} as const;
