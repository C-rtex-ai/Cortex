import { screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";

import { THEMES, THEME_KEY, storedTheme } from "../theme";
import { FakeCore } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

afterEach(() => {
  localStorage.clear();
  delete document.documentElement.dataset.theme;
});

/** The themes sit in Settings › General as a row of choices (WIT-61), no dialog of their own. */
async function openThemes() {
  const rendered = await renderApp(new FakeCore());
  await openPage(rendered.user, "General");
  return { ...rendered, themes: within(await screen.findByRole("radiogroup", { name: "Theme" })) };
}

const root = () => document.documentElement.dataset.theme;
const short = (name: string) => name.replace(/^Cortex /, "");

describe("The theme choice", () => {
  it("shows one choice per theme, each previewed in its own tokens, with the active one checked", async () => {
    const { themes } = await openThemes();
    const choices = themes.getAllByRole("radio");
    expect(choices.map((choice) => choice.textContent)).toEqual(THEMES.map((theme) => short(theme.name)));
    expect(choices.map((choice) => choice.querySelector("[data-theme]")?.getAttribute("data-theme"))).toEqual(
      THEMES.map((theme) => theme.id),
    );
    expect(themes.getByRole("radio", { name: "Dark" })).toHaveAttribute("aria-checked", "true");
  });

  it("applies each theme to the whole window at once and keeps it", async () => {
    const { user, themes } = await openThemes();
    for (const theme of THEMES) {
      await user.click(themes.getByRole("radio", { name: short(theme.name) }));
      expect(root()).toBe(theme.id);
      expect(localStorage.getItem(THEME_KEY)).toBe(theme.id);
      expect(themes.getAllByRole("radio", { checked: true }).map((choice) => choice.textContent)).toEqual([short(theme.name)]);
    }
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
