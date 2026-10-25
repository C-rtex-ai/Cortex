import { defineConfig } from "vitest/config";

// The beta logic is DOM code, so tests run under jsdom.
export default defineConfig({ test: { environment: "jsdom", include: ["src/**/*.test.js"] } });
