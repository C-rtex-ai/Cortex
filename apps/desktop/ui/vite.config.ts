import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

export default defineConfig({
  base: "./",
  // ICONIFY_API_URL: where the tour loads its icons from (`components/Tour.tsx`).
  envPrefix: ["VITE_", "ICONIFY_"],
  plugins: [react()],
  build: {
    outDir: "dist",
    // The Tauri CSP (`default-src 'self'`) blocks `data:` fonts, so nothing is inlined.
    assetsInlineLimit: 0,
  },
  test: {
    environment: "jsdom",
    setupFiles: ["./src/test/setup.ts"],
    // Stylesheets are not applied in tests, only read as text (`?raw`) by the tokens test.
    css: { include: [/[?]raw/] },
  },
});
