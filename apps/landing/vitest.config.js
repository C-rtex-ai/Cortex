import { defineConfig, mergeConfig } from "vitest/config";
import viteConfig from "./vite.config.js";

// Same alias as the build; the beta logic is DOM code, so tests run under jsdom.
export default mergeConfig(
  viteConfig,
  defineConfig({ test: { environment: "jsdom", include: ["src/**/*.test.js"] } }),
);
