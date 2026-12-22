// Builds the documentation site (apps/docs), checks it, and puts it under dist/docs, so the landing and the docs share one
// origin: cortex-ai.pntr.dev/ and cortex-ai.pntr.dev/docs/. Run after `vite build` (the package's build script does).
import { execSync } from "node:child_process";
import { cpSync, existsSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { site } from "../../docs/scripts/docs.config.mjs";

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

// The sitemap lists the landing and every docs page at the URL the host serves (no ".html").
// mobile.html is deliberately absent: it canonicalizes to the home page.
const landingPages = ["politica-de-privacidade", "claude-code-agent-teams", "ai-agent-orchestrator", "desktop-app-for-ai-agents"];
const publicPages = readdirSync(new URL("../public/", import.meta.url)).filter((f) => f.endsWith(".html") && f !== "mobile.html").map((f) => f.slice(0, -5)).sort();
if (JSON.stringify(publicPages) !== JSON.stringify([...landingPages].sort())) throw new Error(`sitemap landing pages out of sync with public/: ${publicPages.join(", ")}`);
const urls = [`${site}/`, ...landingPages.map((p) => `${site}/${p}`), ...readdirSync(built).filter((f) => f.endsWith(".html")).sort().map((f) => `${site}/docs/${f === "index.html" ? "" : f.slice(0, -5)}`)];
writeFileSync(new URL("../dist/sitemap.xml", import.meta.url), `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${urls.map((u) => `  <url><loc>${u}</loc></url>`).join("\n")}\n</urlset>\n`);
