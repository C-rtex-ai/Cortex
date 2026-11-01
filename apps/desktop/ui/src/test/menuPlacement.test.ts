import { describe, expect, it } from "vitest";

import { VIEWPORT_MARGIN, placeMenu } from "../components/menuPlacement";

const viewport = { width: 1000, height: 700 };
const menu = { width: 180, height: 190 };

describe("placeMenu", () => {
  it("opens down and to the right of the point when there is room", () => {
    expect(placeMenu({ x: 100, y: 120 }, menu, viewport)).toEqual({ left: 100, top: 120, origin: "left top" });
  });

  it("flips to the left of the point when the right side has no room", () => {
    expect(placeMenu({ x: 900, y: 120 }, menu, viewport)).toEqual({ left: 720, top: 120, origin: "right top" });
  });

  it("flips above the point when the bottom has no room", () => {
    expect(placeMenu({ x: 100, y: 600 }, menu, viewport)).toEqual({ left: 100, top: 410, origin: "left bottom" });
  });

  it("flips both ways in the bottom right corner, and the margin still holds after the flip", () => {
    // Flipped above 695 the menu would end 5px from the bottom edge: the 8px margin moves it up by 3.
    expect(placeMenu({ x: 990, y: 695 }, menu, viewport)).toEqual({ left: 810, top: 502, origin: "right bottom" });
  });

  it("keeps the margin when the point is at the very edge", () => {
    const edge = placeMenu({ x: viewport.width, y: viewport.height }, menu, viewport);
    expect(edge.left + menu.width).toBeLessThanOrEqual(viewport.width - VIEWPORT_MARGIN);
    expect(edge.top + menu.height).toBeLessThanOrEqual(viewport.height - VIEWPORT_MARGIN);
    const origin = placeMenu({ x: 0, y: 0 }, menu, viewport);
    expect(origin).toEqual({ left: VIEWPORT_MARGIN, top: VIEWPORT_MARGIN, origin: "left top" });
  });

  it("does not flip when the other side has no room either, and clamps instead", () => {
    const narrow = { width: 200, height: 700 };
    const placed = placeMenu({ x: 150, y: 50 }, menu, narrow);
    expect(placed.origin).toBe("left top");
    expect(placed.left).toBe(narrow.width - menu.width - VIEWPORT_MARGIN);
    expect(placed.left).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
  });

  it("sits at the margin when the menu is larger than the viewport", () => {
    const tiny = { width: 100, height: 100 };
    expect(placeMenu({ x: 50, y: 50 }, menu, tiny)).toMatchObject({ left: VIEWPORT_MARGIN, top: VIEWPORT_MARGIN });
  });

  it("never leaves the viewport, wherever the point is", () => {
    for (let x = -20; x <= viewport.width + 20; x += 37) {
      for (let y = -20; y <= viewport.height + 20; y += 41) {
        const { left, top } = placeMenu({ x, y }, menu, viewport);
        expect(left, `x=${x}`).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
        expect(top, `y=${y}`).toBeGreaterThanOrEqual(VIEWPORT_MARGIN);
        expect(left + menu.width, `x=${x}`).toBeLessThanOrEqual(viewport.width - VIEWPORT_MARGIN);
        expect(top + menu.height, `y=${y}`).toBeLessThanOrEqual(viewport.height - VIEWPORT_MARGIN);
      }
    }
  });
});
