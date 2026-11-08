import { describe, expect, it } from "vitest";

import { THEMES, type ThemeId } from "../theme";

const styles = import.meta.glob("../**/*.css", { query: "?raw", import: "default", eager: true });
const indexHtml = import.meta.glob("../../index.html", { query: "?raw", import: "default", eager: true });

const TOKENS_CSS = "../styles/tokens.css";

/** The colors each theme was specified with; the other tokens of a block are derived and checked for contrast. */
const SPECIFIED: Record<ThemeId, Record<string, string>> = {
  // The current identity: pure black and forest green.
  dark: {
    "--bg": "#000000",
    "--surface": "#000000",
    "--elevated": "#0F0F0F",
    "--border": "#1C1C1C",
    "--text": "#FFFFFF",
    "--text-secondary": "#B3B3B3",
    "--text-disabled": "#6E6E6E",
    "--primary": "#228B22",
    "--primary-hover": "#2FA02F",
    "--primary-text": "#000000",
    "--healthy": "#2FA02F",
  },
  alternative: {
    "--bg": "#252825",
    "--surface": "#2E322F",
    "--elevated": "#383D39",
    "--text": "#F2F3F2",
    "--text-secondary": "#B1B7B1",
    "--primary": "#315C46",
    "--primary-hover": "#3D7056",
    "--border": "#454B46",
  },
  light: {
    "--bg": "#F3EEE5",
    "--surface": "#E8E1D6",
    "--elevated": "#FAF7F1",
    "--text": "#242820",
    "--text-secondary": "#62665D",
    "--primary": "#315C46",
    "--primary-hover": "#244735",
    "--border": "#D6CEC1",
    "--selected": "#D5E2D8",
  },
  retro: {
    "--bg": "#171A16",
    "--surface": "#20251D",
    "--elevated": "#292F24",
    "--text": "#D8DFC8",
    "--text-secondary": "#929D83",
    "--primary": "#A3B86C",
    "--primary-hover": "#C0D68A",
    "--border": "#3A4430",
    "--selected": "#35432B",
  },
  "retro-original": {
    "--bg": "#0D0F0E",
    "--surface": "#151816",
    "--elevated": "#1C201D",
    "--text": "#F2F3F2",
    "--text-secondary": "#A0A5A0",
    "--primary": "#315C46",
    "--primary-hover": "#3D7056",
    "--border": "#2A2E2B",
    "--selected": "#263C30",
  },
};

/** The color tokens of the block for `theme`: the selector list holding `[data-theme="<theme>"]`. */
function themeBlock(css: string, theme: ThemeId): Record<string, string> {
  const block = css.match(new RegExp(`\\[data-theme="${theme}"\\]\\s*\\{([^}]*)\\}`));
  if (!block) throw new Error(`tokens.css has no block for ${theme}`);
  return hexTokens(block[1]);
}

function hexTokens(css: string): Record<string, string> {
  return Object.fromEntries(
    [...css.matchAll(/(--[\w-]+):\s*(#[0-9A-Fa-f]{6})\s*;/g)].map((match) => [match[1], match[2]]),
  );
}

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((start) => {
    const channel = parseInt(hex.slice(start, start + 2), 16) / 255;
    return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

describe("design tokens", () => {
  const css = styles[TOKENS_CSS] as string;
  const blocks = Object.fromEntries(THEMES.map(({ id }) => [id, themeBlock(css, id)])) as Record<ThemeId, Record<string, string>>;

  it("has a block per theme, each with the same color tokens", () => {
    const names = Object.keys(blocks.dark).sort();
    expect(names).toContain("--selected");
    for (const { id } of THEMES) expect(Object.keys(blocks[id]).sort(), id).toEqual(names);
  });

  it("holds the colors each theme was specified with", () => {
    for (const { id } of THEMES) expect(blocks[id], id).toMatchObject(SPECIFIED[id]);
  });

  it("makes Cortex Dark the default, before any theme is applied", () => {
    expect(css).toMatch(/:root,\s*\[data-theme="dark"\]\s*\{/);
  });

  it("keeps text, status and button labels readable on every surface of every theme", () => {
    for (const { id } of THEMES) {
      const tokens = blocks[id];
      for (const surface of ["--bg", "--surface", "--elevated"]) {
        expect(contrast(tokens["--text"], tokens[surface]), `${id} text on ${surface}`).toBeGreaterThanOrEqual(7);
        for (const name of ["--text-secondary", "--healthy", "--failure"]) {
          expect(contrast(tokens[name], tokens[surface]), `${id} ${name} on ${surface}`).toBeGreaterThanOrEqual(4.5);
        }
      }
      expect(contrast(tokens["--primary-text"], tokens["--primary"]), `${id} button label`).toBeGreaterThanOrEqual(4.5);
      expect(contrast(tokens["--text"], tokens["--selected"]), `${id} selected item`).toBeGreaterThanOrEqual(4.5);
    }
  });

  it("is the only place with literal colors", () => {
    const offenders = Object.entries(styles)
      .filter(([path]) => path !== TOKENS_CSS)
      .filter(([, css]) => /#[0-9a-fA-F]{3,8}\b/.test(css as string))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });

  it("makes no external network reference (fonts are bundled)", () => {
    const sources = { ...styles, ...indexHtml };
    expect(Object.keys(indexHtml)).toHaveLength(1);
    const offenders = Object.entries(sources)
      .filter(([, text]) => /https?:\/\//.test(text as string))
      .map(([path]) => path);
    expect(offenders).toEqual([]);
  });
});
