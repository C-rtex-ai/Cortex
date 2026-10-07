import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

// Tokens, fonts' CSS entry points and the logo are the app's own files: imported, never copied.
const appUi = fileURLToPath(new URL("../desktop/ui/src", import.meta.url));

export default defineConfig({
  resolve: { alias: { "@cortex-ui": appUi } },
  server: { fs: { allow: [".", appUi] } },
});
