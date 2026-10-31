import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => {
  cleanup();
  // The selection and the panel tab are kept per window (QA-012): no test sees another's.
  sessionStorage.clear();
});

// jsdom has no pointer capture nor ResizeObserver; tests that need one stub their own.
Element.prototype.setPointerCapture ??= () => {};
Element.prototype.releasePointerCapture ??= () => {};
globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};
