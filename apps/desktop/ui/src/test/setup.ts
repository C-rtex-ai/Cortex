import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

afterEach(() => {
  cleanup();
  // The selection and the panel tab are kept per window (QA-012): no test sees another's.
  sessionStorage.clear();
});
