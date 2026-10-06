import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  base: "./",
  plugins: [react()],
  build: {
    outDir: "C:/Users/artur/AppData/Local/Temp/claude/C--Users-artur-Projects-Cortex/fcffc8f7-c543-416d-bee7-c5a4f075282f/scratchpad/harness",
    emptyOutDir: true,
    assetsInlineLimit: 0,
    rollupOptions: { input: "harness.html" },
  },
});
