/*
 * The themes of the window. Their colors are the token blocks of `styles/tokens.css`; a theme is applied by setting
 * `data-theme` on the root element, so the whole window follows at once. The choice is kept in local storage, which
 * `public/theme-boot.js` reads before the first paint (no flash of the default theme).
 */

export const THEMES = [
  { id: "dark", name: "Cortex Dark" },
  { id: "alternative", name: "Cortex Alternative" },
  { id: "light", name: "Cortex Light" },
  { id: "retro", name: "Cortex Retro" },
  { id: "retro-original", name: "Cortex Retro Original" },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];

export const DEFAULT_THEME: ThemeId = "dark";
/** Also read by `public/theme-boot.js`. */
export const THEME_KEY = "cortex.theme";
/** Sent on `window` after a theme is applied, for what draws its own colors (the terminal emulator). */
export const THEME_EVENT = "cortex:theme";

function isTheme(value: string | null): value is ThemeId {
  return THEMES.some((theme) => theme.id === value);
}

/** The theme kept from an earlier run; the default when none was kept or it is not one of these. */
export function storedTheme(): ThemeId {
  try {
    const kept = window.localStorage.getItem(THEME_KEY);
    return isTheme(kept) ? kept : DEFAULT_THEME;
  } catch {
    return DEFAULT_THEME;
  }
}

/** Applies `id` to the whole window at once and keeps it for the next runs. */
export function applyTheme(id: ThemeId): void {
  document.documentElement.dataset.theme = id;
  try {
    window.localStorage.setItem(THEME_KEY, id);
  } catch {
    // Kept for this run only.
  }
  window.dispatchEvent(new Event(THEME_EVENT));
}
