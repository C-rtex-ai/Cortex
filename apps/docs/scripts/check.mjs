// Validates apps/docs/dist: every local href/src resolves to a file, every #anchor exists on its target page,
// no link still points at a .md file, nothing loads from outside, every page carries its title, description, canonical, Open Graph and Twitter card tags, and every search entry points at a real page and anchor.
// Exits non-zero with the list of problems.
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const dist = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../dist");
const problems = [];
const rel = (file) => path.relative(dist, file).split(path.sep).join("/");
const fail = (where, message) => problems.push(`${where}: ${message}`);

function walk(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    return entry.isDirectory() ? walk(full) : [full];
  });
}

if (!existsSync(dist)) {
  console.error("dist/ not found: run npm run build first");
  process.exit(1);
}

const files = walk(dist);
const pages = files.filter((f) => f.endsWith(".html"));
const idsByPage = new Map();
for (const page of pages) {
  const ids = new Set();
  const html = readFileSync(page, "utf8");
  // The head the generator promises: a template edit that drops one of
  // these otherwise passes here and only surfaces in search results.
  for (const [label, pattern] of [
    ["title", /<title>[^<]+<\/title>/],
    ["meta description", /<meta name="description" content="[^"]+" \/>/],
    ["canonical", /<link rel="canonical" href="https:\/\/cortex-ai\.pntr\.dev\/docs\/[^"]*" \/>/],
    ["color-scheme", /<meta name="color-scheme" content="dark" \/>/],
    ["theme-color", /<meta name="theme-color" content="#0D0F0E" \/>/],
    ["og:type", /<meta property="og:type" content="website" \/>/],
    ["og:locale", /<meta property="og:locale" content="en_US" \/>/],
    ["og:site_name", /<meta property="og:site_name" content="Cortex Orchestrator docs" \/>/],
    ["og:title", /<meta property="og:title" content="[^"]+" \/>/],
    ["og:description", /<meta property="og:description" content="[^"]+" \/>/],
    ["og:url", /<meta property="og:url" content="https:\/\/cortex-ai\.pntr\.dev\/docs\/[^"]*" \/>/],
    ["og:image", /<meta property="og:image" content="https:\/\/cortex-ai\.pntr\.dev\/og\.png" \/>/],
    ["og:image:type", /<meta property="og:image:type" content="image\/png" \/>/],
    ["og:image:width", /<meta property="og:image:width" content="1200" \/>/],
    ["og:image:height", /<meta property="og:image:height" content="630" \/>/],
    ["og:image:alt", /<meta property="og:image:alt" content="[^"]+" \/>/],
    ["favicon svg", /<link rel="icon" type="image\/svg\+xml" href="\.\/favicon\.svg" \/>/],
    ["favicon ico", /<link rel="icon" href="\.\/favicon\.ico" sizes="any" \/>/],
    ["twitter:card", /<meta name="twitter:card" content="summary_large_image" \/>/],
    ["twitter:site", /<meta name="twitter:site" content="@CortexDevs" \/>/],
    ["twitter:title", /<meta name="twitter:title" content="[^"]+" \/>/],
    ["twitter:description", /<meta name="twitter:description" content="[^"]+" \/>/],
    ["twitter:image", /<meta name="twitter:image" content="https:\/\/cortex-ai\.pntr\.dev\/og\.png" \/>/],
    ["twitter:image:alt", /<meta name="twitter:image:alt" content="[^"]+" \/>/],
    ["apple-touch-icon", /<link rel="apple-touch-icon" href="(?:\.\/|\/)?assets\/logo(?:-[^"]+)?\.png" \/>/],
    ["search button aria-controls", /data-search-open aria-haspopup="dialog" aria-controls="cx-search"/],
  ]) {
    if (!pattern.test(html)) fail(rel(page), `missing or empty ${label}`);
  }
  for (const [, id] of html.matchAll(/\sid=["']([^"']*)["']/g)) {
    if (ids.has(id)) fail(rel(page), `duplicate id "${id}"`);
    ids.add(id);
  }
  idsByPage.set(page, ids);
  for (const [, tag, attrs] of html.matchAll(/<(pre|div)\b([^>]*\btabindex="0"[^>]*)>/gi)) {
    if (!/\saria-label="[^"]+"/.test(attrs)) fail(rel(page), `scrollable <${tag}> without aria-label`);
  }
}
if (!pages.some((p) => rel(p) === "index.html")) fail("dist", "index.html is missing");
for (const required of ["search-index.json", "favicon.ico", "favicon.svg", "assets/logo.png"]) {
  if (!existsSync(path.join(dist, required))) fail("dist", `${required} is missing`);
}

const isExternal = (url) => /^([a-z][a-z0-9+.-]*:|\/\/)/i.test(url);
let checked = 0;

// Resolves a reference found in `from`; returns the target file (or undefined after reporting why not).
function resolveLocal(from, url, tag) {
  const where = rel(from);
  if (isExternal(url)) {
    if (/^(https?:)?\/\//i.test(url) && tag !== "a") fail(where, `${tag} loads from outside the site: ${url}`);
    return undefined;
  }
  checked++;
  const [rawPath, ...hashParts] = url.split("#");
  const hash = hashParts.join("#");
  const pathname = rawPath.split("?")[0];
  if (/\.md$/i.test(pathname)) fail(where, `link still ends in .md: ${url}`);
  let decoded = pathname;
  try {
    decoded = decodeURI(pathname);
  } catch {
    /* use as written */
  }
  let target = from;
  if (decoded !== "") {
    target = decoded.startsWith("/") ? path.join(dist, decoded) : path.resolve(path.dirname(from), decoded);
    // The host serves "x" for "x.html", and the pages link that way.
    if (!existsSync(target) && existsSync(`${target}.html`)) target += ".html";
    if (existsSync(target) && statSync(target).isDirectory()) target = path.join(target, "index.html");
    if (!target.startsWith(dist) || !existsSync(target) || !statSync(target).isFile()) {
      fail(where, `${tag} does not resolve to a file in dist: ${url}`);
      return undefined;
    }
  }
  if (hash && target.endsWith(".html")) {
    let id = hash;
    try {
      id = decodeURIComponent(hash);
    } catch {
      /* use as written */
    }
    if (!idsByPage.get(target)?.has(id)) fail(where, `anchor #${id} not found on ${rel(target)} (from ${url})`);
  }
  return target;
}

for (const page of pages) {
  const html = readFileSync(page, "utf8");
  for (const [, tag, attrs] of html.matchAll(/<([a-z][a-z0-9-]*)\b([^>]*)>/gi)) {
    if (/\srel=["']canonical["']/i.test(attrs)) continue; // an absolute URL by design, not a load
    for (const [, , value] of attrs.matchAll(/\s(?:href|src)=(["'])(.*?)\1/gi)) {
      if (value === "" || value === "#") continue;
      resolveLocal(page, value.replace(/&amp;/g, "&"), tag.toLowerCase());
    }
  }
}

for (const css of files.filter((f) => f.endsWith(".css"))) {
  for (const [, , url] of readFileSync(css, "utf8").matchAll(/url\(\s*(["']?)([^"')]+)\1\s*\)/g)) {
    if (!url.startsWith("data:")) resolveLocal(css, url, "css url()");
  }
}

let entries = [];
try {
  entries = JSON.parse(readFileSync(path.join(dist, "search-index.json"), "utf8"));
} catch (error) {
  fail("search-index.json", `unreadable: ${error.message}`);
}
if (!Array.isArray(entries) || entries.length === 0) fail("search-index.json", "no entries");
else {
  entries.forEach((e, i) => {
    const where = `search-index.json[${i}]`;
    for (const key of ["page", "url", "heading", "anchor", "text"]) {
      if (typeof e[key] !== "string") fail(where, `missing string field "${key}"`);
    }
    const target = path.join(dist, String(e.url));
    if (!pages.includes(target)) return fail(where, `url ${e.url} is not a page in dist`);
    if (!e.anchor || !idsByPage.get(target)?.has(e.anchor)) fail(where, `anchor #${e.anchor} not found on ${e.url}`);
  });
}

if (problems.length) {
  console.error(`docs check failed (${problems.length}):`);
  for (const p of problems) console.error(`  - ${p}`);
  process.exit(1);
}
console.log(`docs check passed: ${pages.length} pages, ${checked} local references, ${entries.length} search entries`);
