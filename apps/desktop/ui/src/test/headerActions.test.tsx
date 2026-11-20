import { screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

/** CSS modules hash the class name but keep its word: a primary button carries "primary". */
const isPrimary = (button: HTMLElement) => /primary/.test(button.className);

describe("The dominant action of a screen", () => {
  it("is New agent on the Agents screen, and nothing else in its header", async () => {
    await renderApp(new FakeCore());
    const header = within(screen.getByRole("banner"));

    expect(isPrimary(header.getByRole("button", { name: "New agent" }))).toBe(true);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  // ADR 0044, section 7: the Console toggle closes the row, so the dominant action is never pushed past it.
  it("comes right before the Console toggle, which is the last action of the header", async () => {
    await renderApp(new FakeCore());
    const names = within(screen.getByRole("banner"))
      .getAllByRole("button")
      .map((button) => button.textContent);
    expect(names.slice(-2)).toEqual(["New agent", "Hide console"]);
    expect(screen.queryByRole("button", { name: "Agent CLI usage" })?.closest("header")).toBeFalsy();
  });

  it("is New task on the Tasks screen, and Refresh is not the dominant one", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Tasks");
    await screen.findByRole("heading", { name: "Tasks" });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: "New task" }))).toBe(true);
    expect(isPrimary(header.getByRole("button", { name: "Refresh" }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  it("is Connect folder… on the Projects screen, and Look again is not the dominant one", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Projects");
    await screen.findByRole("heading", { name: "Projects" });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: "Connect folder…" }))).toBe(true);
    expect(isPrimary(header.getByRole("button", { name: "Look again" }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(1);
  });

  it.each([["Processes", "Refresh"]] as const)("is not the refresh button of %s", async (screenName, refresh) => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, screenName);
    await screen.findByRole("heading", { name: screenName });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: refresh }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(0);
  });

  it.each([
    ["MCP", "Refresh"],
    ["Skills", "Rescan"],
    ["Hooks", "Refresh"],
  ] as const)("is not the refresh button of %s in Extensions", async (section, refresh) => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, section);
    await screen.findByRole("heading", { name: section });

    const header = within(screen.getByRole("banner"));
    expect(isPrimary(header.getByRole("button", { name: refresh }))).toBe(false);
    expect(header.getAllByRole("button").filter(isPrimary)).toHaveLength(0);
  });

  it("offers no refresh on Behaviours: nothing it could re-read changes before a restart", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Behaviours");
    await screen.findByRole("heading", { name: "Behaviours" });

    expect(within(screen.getByRole("banner")).queryByRole("button", { name: "Refresh" })).toBeNull();
  });
});
