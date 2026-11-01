// Builds the documentation site (apps/docs), checks it, and puts it under dist/docs, so the landing and the docs share one
// origin: cortex-ai.pntr.dev/ and cortex-ai.pntr.dev/docs/. Run after `vite build` (the package's build script does).
import { execSync } from "node:child_process";
import { cpSync, existsSync, rmSync } from "node:fs";
import { fileURLToPath } from "node:url";

const docs = fileURLToPath(new URL("../../docs/", import.meta.url));
const built = fileURLToPath(new URL("../../docs/dist/", import.meta.url));
const target = fileURLToPath(new URL("../dist/docs/", import.meta.url));

// A host that installs only apps/landing (Cloudflare Pages, with root directory apps/landing) has no docs dependencies.
if (!existsSync(`${docs}node_modules`)) execSync("npm ci", { cwd: docs, stdio: "inherit" });
execSync("npm run build", { cwd: docs, stdio: "inherit" });
execSync("npm run check", { cwd: docs, stdio: "inherit" });

if (!existsSync(`${built}index.html`)) throw new Error("the docs build produced no index.html");
rmSync(target, { recursive: true, force: true });
cpSync(built, target, { recursive: true });
console.log(`docs copied to ${target}`);
