import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => {
  cleanup();
  // The selection and the panel tab are kept per window (QA-012), the sidebar's shape across starts: no test sees
  // another's.
  sessionStorage.clear();
  localStorage.clear();
});

// The tests see a wide window (jsdom says 1024), where the Console opens with the app (ADR 0044, section 7).
Object.defineProperty(window, "innerWidth", { value: 1280, writable: true, configurable: true });

// jsdom has no pointer capture nor ResizeObserver; tests that need one stub their own.
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
