import { fireEvent, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { FakeCore, makeAgent } from "./fakeCore";
import { card, renderApp } from "./renderApp";

/** The card's slot: the element that carries its size (face → inner → slot). */
function slotOf(name: string): HTMLElement {
  return card(name).parentElement!.parentElement!;
}

/** Drags the resize corner of a card (the last child of its slot, outside the faces) and releases it. */
function drag(name: string, from: { x: number; y: number }, to: { x: number; y: number }) {
  const corner = slotOf(name).lastElementChild as HTMLElement;
  fireEvent.pointerDown(corner, { pointerId: 1, clientX: from.x, clientY: from.y });
  fireEvent.pointerMove(corner, { pointerId: 1, clientX: to.x, clientY: to.y });
  fireEvent.pointerUp(corner, { pointerId: 1, clientX: to.x, clientY: to.y });
}

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("Agent card size", () => {
  it("a drag past the range stops at the sizes the Settings page offers", async () => {
    // jsdom has no pointer capture; the drag does not need it.
    Element.prototype.setPointerCapture = vi.fn();
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core);

    drag("alpha", { x: 0, y: 0 }, { x: 5000, y: 5000 });
    await waitFor(() => expect(core.preferences).toMatchObject({ card_width: 800, card_height: 800 }));

    drag("alpha", { x: 0, y: 0 }, { x: -5000, y: -5000 });
    await waitFor(() => expect(core.preferences).toMatchObject({ card_width: 280, card_height: 220 }));
    expect(slotOf("alpha").style.height).toBe("220px");
  });

  it("every card has the same size: a size once kept per agent is not read", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    localStorage.setItem(`cortex.agentCardSize.${alpha.agent_id}`, JSON.stringify({ height: 400, span: 3 }));
    await renderApp(new FakeCore({ agents: [alpha, makeAgent({ display_name: "beta" })] }));

    expect(slotOf("alpha").style.height).toBe("300px");
    expect(slotOf("beta").style.height).toBe("300px");
    expect(slotOf("alpha").style.gridColumn).toBe("");
  });
});
