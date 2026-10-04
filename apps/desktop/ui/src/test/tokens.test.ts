import { describe, expect, it } from "vitest";

const styles = import.meta.glob("../**/*.css", { query: "?raw", import: "default", eager: true });
const indexHtml = import.meta.glob("../../index.html", { query: "?raw", import: "default", eager: true });

const TOKENS_CSS = "../styles/tokens.css";

const APPROVED_PALETTE: Record<string, string> = {
  "--bg": "#0D0F0E",
  "--surface": "#151816",
  "--elevated": "#1C201D",
  "--border": "#2A2E2B",
  "--text": "#F2F3F2",
  "--text-secondary": "#A5AAA6",
  "--text-disabled": "#686D69",
  "--primary": "#315C46",
  "--primary-hover": "#3B7055",
  "--primary-text": "#F3F6F4",
  "--healthy": "#5E9E7A",
};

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
  const tokens = hexTokens(styles[TOKENS_CSS] as string);

  it("holds the approved palette plus a single failure red", () => {
    const { "--failure": failure, ...palette } = tokens;
    expect(palette).toEqual(APPROVED_PALETTE);
    expect(failure).toBeDefined();
  });

  it("keeps the failure red readable on the surfaces it is drawn on", () => {
    const failure = tokens["--failure"];
    for (const surface of ["--bg", "--surface", "--elevated"]) {
      expect(contrast(failure, tokens[surface])).toBeGreaterThanOrEqual(4.5);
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
