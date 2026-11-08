import { screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { THEMES, THEME_KEY, storedTheme } from "../theme";
import { FakeCore } from "./fakeCore";
import { renderApp } from "./renderApp";

afterEach(() => {
  localStorage.clear();
  delete document.documentElement.dataset.theme;
});

async function openPicker() {
  const rendered = await renderApp(new FakeCore());
  await rendered.user.click(screen.getByRole("button", { name: "Settings" }));
  await rendered.user.click(await screen.findByRole("button", { name: "Change theme" }));
  return { ...rendered, dialog: screen.getByRole("dialog", { name: "Theme" }) };
}

const card = (name: string) => screen.getByRole("button", { name });
const root = () => document.documentElement.dataset.theme;

describe("The theme picker", () => {
  it("shows a card per theme, each previewed in its own tokens, with the active one marked", async () => {
    const { dialog } = await openPicker();
    const cards = within(within(dialog).getByRole("list", { name: "Themes" })).getAllByRole("button");
    expect(cards.map((button) => button.textContent)).toEqual(THEMES.map((theme) => theme.name));
    expect(cards.map((button) => button.querySelector("[data-theme]")?.getAttribute("data-theme"))).toEqual(
      THEMES.map((theme) => theme.id),
    );
    expect(card("Cortex Dark")).toHaveAttribute("aria-pressed", "true");
    expect(card("Cortex Dark"), "the active theme has the focus").toHaveFocus();
  });

  it("applies each theme to the whole window at once, keeps it, and stays open to try another", async () => {
    const { user } = await openPicker();
    for (const theme of THEMES) {
      await user.click(card(theme.name));
      expect(root()).toBe(theme.id);
      expect(localStorage.getItem(THEME_KEY)).toBe(theme.id);
      expect(card(theme.name)).toHaveAttribute("aria-pressed", "true");
      expect(screen.getAllByRole("button", { pressed: true })).toHaveLength(1);
    }
    expect(screen.getByRole("dialog", { name: "Theme" })).toBeInTheDocument();
  });

  it("works from the keyboard, and closes with Escape, Close or a click outside", async () => {
    const { user } = await openPicker();
    await user.keyboard("{Tab}{Enter}");
    expect(root()).toBe("alternative");
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Theme" })).not.toBeInTheDocument());
    expect(screen.getByRole("region", { name: "Appearance" })).toHaveTextContent("Cortex Alternative");

    await user.click(screen.getByRole("button", { name: "Change theme" }));
    expect(card("Cortex Alternative"), "reopened on the active theme").toHaveAttribute("aria-pressed", "true");
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(screen.queryByRole("dialog", { name: "Theme" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Change theme" }));
    await user.pointer({ keys: "[MouseLeft]", target: screen.getByRole("dialog", { name: "Theme" }).parentElement! });
    expect(screen.queryByRole("dialog", { name: "Theme" })).not.toBeInTheDocument();
  });
});

describe("The kept theme", () => {
  it("is read back at the next run, and falls back to Cortex Dark when missing or unknown", () => {
    expect(storedTheme()).toBe("dark");
    localStorage.setItem(THEME_KEY, "light");
    expect(storedTheme()).toBe("light");
    localStorage.setItem(THEME_KEY, "neon");
    expect(storedTheme()).toBe("dark");
  });
});
