export interface Point {
  x: number;
  y: number;
}

export interface Size {
  width: number;
  height: number;
}

export interface Placement {
  left: number;
  top: number;
  /** Where the menu grows from, so it opens out of the point it was asked at (CSS `transform-origin`). */
  origin: string;
}

/** The gap the menu keeps from the edge of the window. */
export const VIEWPORT_MARGIN = 8;

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

/**
 * Where a menu of `size` opens when it is asked for at `anchor`, so that it never leaves the viewport: it opens
 * down and to the right of the point, flips to the other side of it when that side has no room (and the other has),
 * and is finally clamped inside the margin. A menu larger than the viewport sits at the margin; its own scroll does
 * the rest.
 */
export function placeMenu(anchor: Point, size: Size, viewport: Size, margin = VIEWPORT_MARGIN): Placement {
  const flipX = anchor.x + size.width + margin > viewport.width && anchor.x - size.width >= margin;
  const flipY = anchor.y + size.height + margin > viewport.height && anchor.y - size.height >= margin;
  const left = clamp(flipX ? anchor.x - size.width : anchor.x, margin, Math.max(margin, viewport.width - size.width - margin));
  const top = clamp(flipY ? anchor.y - size.height : anchor.y, margin, Math.max(margin, viewport.height - size.height - margin));
  return { left, top, origin: `${flipX ? "right" : "left"} ${flipY ? "bottom" : "top"}` };
}
