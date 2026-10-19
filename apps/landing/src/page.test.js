// The static page's contract: what src/beta.js and main.js expect to find in index.html, and links that resolve.
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { pages } from "../../docs/scripts/docs.config.mjs";

const here = (path) => fileURLToPath(new URL(path, import.meta.url));
const html = readFileSync(here("../index.html"), "utf8");
const doc = new DOMParser().parseFromString(html, "text/html");
const all = (selector) => [...doc.querySelectorAll(selector)];

describe("index.html", () => {
  it("keeps the beta section the form and the floating button rely on", () => {
    const section = doc.getElementById("beta");
    expect(section?.tagName).toBe("SECTION");
    const title = doc.getElementById("beta-title");
    expect(title?.tagName).toBe("H2");
    expect(title?.getAttribute("tabindex")).toBe("-1");
    expect(section.contains(title)).toBe(true);
    const app = doc.getElementById("beta-app");
    expect(section.contains(app)).toBe(true);
    expect(app.querySelector(".beta-nojs")?.textContent).toContain("needs JavaScript");
    expect(all(".beta-steps > li")).toHaveLength(3);
  });

  it("has one h1 and no skipped heading levels", () => {
    expect(all("h1")).toHaveLength(1);
    let previous = 1;
    for (const h of all("h1, h2, h3, h4")) {
      const level = Number(h.tagName[1]);
      expect(level - previous, h.textContent).toBeLessThanOrEqual(1);
      previous = level;
    }
  });

  it("points every in-page link at an element that exists", () => {
    const anchors = all('a[href^="#"]');
    expect(anchors.length).toBeGreaterThan(0);
    for (const a of anchors) {
      const id = a.getAttribute("href").slice(1);
      expect(id, a.outerHTML).not.toBe("");
      expect(doc.getElementById(id), a.outerHTML).not.toBeNull();
    }
  });

  it("links only to pages and files that exist", () => {
    const docsOut = new Set(pages.map((p) => p.out));
    const guide = readFileSync(here("../../../docs/user-guide.md"), "utf8");
    for (const a of all("a[href]")) {
      const href = a.getAttribute("href");
      if (href.startsWith("#")) continue;
      if (/^https?:/.test(href)) {
        expect(a.getAttribute("rel") ?? "", href).toContain("noopener");
        continue;
      }
      if (href.startsWith("/docs/")) {
        const [file, hash] = href.slice("/docs/".length).split("#");
        expect(docsOut.has(file || "index.html"), href).toBe(true);
        if (file === "user-guide.html" && hash === "11-limitations") expect(guide).toContain("## 11. Limitations");
        continue;
      }
      expect(existsSync(here(`../public${href}`)), href).toBe(true);
    }
  });

  it("gives every image a description and fixed dimensions", () => {
    for (const img of all("img")) {
      expect(img.getAttribute("alt")?.trim(), img.outerHTML).toBeTruthy();
      expect(Number(img.getAttribute("width")), img.outerHTML).toBeGreaterThan(0);
      expect(Number(img.getAttribute("height")), img.outerHTML).toBeGreaterThan(0);
      for (const src of [img.getAttribute("src"), ...(img.getAttribute("srcset") ?? "").split(",").map((s) => s.trim().split(" ")[0])]) {
        if (src) expect(existsSync(here(`../public${src}`)), src).toBe(true);
      }
    }
  });

  it("states no version that would go stale outside the dated section", () => {
    // The installer version comes from the beta API; static copy names it only where the text is dated.
    const versions = [...html.matchAll(/(?<![\d.])\d+\.\d+\.\d+(?![\d.])/g)].map((m) => m[0]);
    const dated = doc.getElementById("status").textContent;
    for (const v of versions) {
      if (v === "0.1.0") continue; // the screenshot captions say which version they were captured on
      expect(dated, v).toContain(v);
    }
  });
});
