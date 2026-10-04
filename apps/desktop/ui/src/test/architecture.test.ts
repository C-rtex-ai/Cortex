import { describe, expect, it } from "vitest";

const sources = import.meta.glob(["../**/*.{ts,tsx}", "!../test/**"], {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const TAURI_CLIENT = "../api/tauriClient.ts";

function specifiers(source: string): string[] {
  return [...source.matchAll(/(?:from|import)\s*\(?\s*["']([^"']+)["']/g)].map((match) => match[1]);
}

/** Whether a relative import from `file` (keyed `../dir/file.ts`) climbs out of `ui/`. */
function escapesUiRoot(file: string, specifier: string): boolean {
  const segments = file.replace(/^\.\.\//, "src/").split("/").slice(0, -1);
  for (const part of specifier.split("/")) {
    if (part === "..") {
      if (segments.length === 0) return true;
      segments.pop();
    } else if (part !== ".") {
      segments.push(part);
    }
  }
  return false;
}

describe("architecture", () => {
  it("scans the real sources", () => {
    expect(Object.keys(sources)).toContain(TAURI_CLIENT);
    expect(Object.keys(sources).length).toBeGreaterThan(20);
  });

  it("imports @tauri-apps/api only from api/tauriClient.ts", () => {
    const importers = Object.entries(sources)
      .filter(([, source]) => specifiers(source).some((spec) => spec.startsWith("@tauri-apps/api")))
      .map(([path]) => path);
    expect(importers).toEqual([TAURI_CLIENT]);
  });

  it("never imports from outside apps/desktop/ui", () => {
    const offenders = Object.entries(sources).flatMap(([path, source]) =>
      specifiers(source)
        .filter(
          (spec) => /^[A-Za-z]:|^\/|^file:/.test(spec) || (spec.startsWith(".") && escapesUiRoot(path, spec)),
        )
        .map((spec) => `${path} -> ${spec}`),
    );
    expect(offenders).toEqual([]);
  });
});
