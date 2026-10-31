import { fireEvent, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { FakeCore, makeAgent } from "./fakeCore";
import { card, renderApp } from "./renderApp";

/** The card's slot: the element that carries its size (face → inner → slot). */
function slotOf(name: string): HTMLElement {
  return card(name).parentElement!.parentElement!;
}

/** Makes every grid report `count` columns, as the real layout would at that width. */
function gridColumns(count: number) {
  const original = window.getComputedStyle.bind(window);
  vi.spyOn(window, "getComputedStyle").mockImplementation((element, pseudo) => {
    const style = original(element, pseudo);
    return new Proxy(style, {
      get: (target, key) =>
        key === "gridTemplateColumns"
          ? Array(count).fill("320px").join(" ")
          : (Reflect.get(target, key) as unknown) instanceof Function
            ? (Reflect.get(target, key) as (...args: unknown[]) => unknown).bind(target)
            : Reflect.get(target, key),
    });
  });
}

afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
});

describe("Agent card size", () => {
  it("grows and shrinks from the keyboard, keeps the size per agent and resets on double-click", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha, makeAgent({ display_name: "beta" })] });
    await renderApp(core);
    expect(slotOf("alpha").style.height).toBe("300px");

    const handle = screen.getByRole("button", { name: "Resize alpha" });
    fireEvent.keyDown(handle, { key: "ArrowDown" });
    fireEvent.keyDown(handle, { key: "ArrowDown" });
    expect(slotOf("alpha").style.height).toBe("340px");
    expect(slotOf("beta").style.height).toBe("300px");
    for (let step = 0; step < 50; step += 1) fireEvent.keyDown(handle, { key: "ArrowUp" });
    expect(slotOf("alpha").style.height).toBe("220px");

    fireEvent.keyDown(handle, { key: "ArrowDown" });
    expect(JSON.parse(localStorage.getItem(`cortex.agentCardSize.${alpha.agent_id}`)!)).toEqual({
      height: 240,
      span: 1,
    });
    fireEvent.doubleClick(handle);
    expect(slotOf("alpha").style.height).toBe("300px");
    expect(localStorage.getItem(`cortex.agentCardSize.${alpha.agent_id}`)).toBeNull();
  });

  it("spans grid columns but never more than the grid has", async () => {
    gridColumns(2);
    const alpha = makeAgent({ display_name: "alpha" });
    localStorage.setItem(`cortex.agentCardSize.${alpha.agent_id}`, JSON.stringify({ height: 400, span: 3 }));
    await renderApp(new FakeCore({ agents: [alpha] }));

    expect(slotOf("alpha").style.height).toBe("400px");
    expect(slotOf("alpha").style.gridColumn).toBe("span 2");
    const handle = screen.getByRole("button", { name: "Resize alpha" });
    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(slotOf("alpha").style.gridColumn).toBe("");
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(slotOf("alpha").style.gridColumn).toBe("span 2");
  });

  it("ignores a saved size it cannot read and does not select the card", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    localStorage.setItem(`cortex.agentCardSize.${alpha.agent_id}`, "{not json");
    const { user } = await renderApp(new FakeCore({ agents: [alpha] }));

    expect(slotOf("alpha").style.height).toBe("300px");
    await user.click(screen.getByRole("button", { name: "Resize alpha" }));
    expect(card("alpha").className).not.toMatch(/selected/);
  });
});
