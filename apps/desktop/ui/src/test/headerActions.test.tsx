import { screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore } from "./fakeCore";
import { openConfig, renderApp } from "./renderApp";

/** CSS modules hash the class name but keep its word: a primary button carries "primary". */
const isPrimary = (button: HTMLElement) => /primary/.test(button.className);

describe("The dominant action of a screen", () => {
  it("is New agent on the Agents screen, and nothing else in its header", async () => {
    await renderApp(new FakeCore());
    const header = within(screen.getByRole("banner"));

    expect(isPrimary(header.getByRole("button", { name: "New agent" }))).toBe(true);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  it("is New task on the Tasks screen, and Refresh is not the dominant one", async () => {
    const { user } = await renderApp(new FakeCore());
    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Tasks" }));
    await screen.findByRole("heading", { name: "Tasks" });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: "New task" }))).toBe(true);
    expect(isPrimary(header.getByRole("button", { name: "Refresh" }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  it("is Connect folder… on the Projects screen, and Look again is not the dominant one", async () => {
    const { user } = await renderApp(new FakeCore());
    await openConfig(user, "Projects");
    await screen.findByRole("heading", { name: "Projects" });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: "Connect folder…" }))).toBe(true);
    expect(isPrimary(header.getByRole("button", { name: "Look again" }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  it.each([["Processes", "Refresh"]] as const)("is not the refresh button of %s", async (screenName, refresh) => {
    const { user } = await renderApp(new FakeCore());
    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: screenName }));
    await screen.findByRole("heading", { name: screenName });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: refresh }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(0);
  });

  it.each([
    ["MCP", "Refresh"],
    ["Skills", "Rescan"],
    ["Hooks", "Refresh"],
    ["Behaviours", "Refresh"],
  ] as const)("is not the refresh button of %s in Settings", async (section, refresh) => {
    const { user } = await renderApp(new FakeCore());
    await openConfig(user, section);
    await screen.findByRole("heading", { name: section });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: refresh }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(0);
  });
});
