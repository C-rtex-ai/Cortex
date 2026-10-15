import { existsSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";

// Same approach as apps/landing (ADR 0007): tokens, fonts' CSS and the logo are the app's own files, imported through
// the @cortex-ui alias, never copied. The pages and search index are generated from the Markdown into generated/ (npm run generate).
const appUi = fileURLToPath(new URL("../desktop/ui/src", import.meta.url));
const here = fileURLToPath(new URL(".", import.meta.url));
const generated = fileURLToPath(new URL("./generated", import.meta.url));
const src = fileURLToPath(new URL("./src", import.meta.url));

const pages = existsSync(generated) ? readdirSync(generated).filter((name) => name.endsWith(".html")) : [];

export default defineConfig({
  root: generated,
  base: "./",
  // The pages live in generated/ (the Vite root) and load their script as /src/main.js, which is this package's src/.
  resolve: { alias: [{ find: "@cortex-ui", replacement: appUi }, { find: /^\/src\//, replacement: `${src}/` }] },
  server: { fs: { allow: [here, appUi] } },
  build: {
    outDir: fileURLToPath(new URL("./dist", import.meta.url)),
    emptyOutDir: true,
    rollupOptions: {
      input: Object.fromEntries(pages.map((name) => [name.replace(/\.html$/, ""), `${generated}/${name}`])),
    },
  },
});
