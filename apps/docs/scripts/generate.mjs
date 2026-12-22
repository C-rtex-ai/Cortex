// Builds the docs site's HTML pages and search index from README.md and docs/*.md (the only source of content).
// Output goes to apps/docs/generated/ (gitignored); Vite then bundles it (root: generated/).
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { Marked, Renderer } from "marked";
import { pages as configured, site } from "./docs.config.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const repo = path.resolve(here, "../../..");
const outDir = path.resolve(here, "../generated");
const iconSource = path.join(repo, "apps/desktop/src-tauri/icons/icon.ico");
const svgIconSource = path.join(repo, "apps/landing/public/favicon.svg");
const touchIconSource = path.join(repo, "apps/landing/public/assets/logo.png");
const warned = new Set();
const warn = (message) => {
  if (!warned.has(message)) {
    warned.add(message);
    console.warn(`warning: ${message}`);
  }
};

const esc = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

// Pages are served without ".html" (the host redirects "x.html" to "x"), so links point at the final URL.
const pageHref = (p) => (p.out === "index.html" ? "./" : p.out.replace(/\.html$/, ""));
const pageUrl = (p) => `${site}/docs/${p.out === "index.html" ? "" : p.out.replace(/\.html$/, "")}`;

function workspaceVersion() {
  let inside = false;
  for (const line of readFileSync(path.join(repo, "Cargo.toml"), "utf8").split(/\r?\n/)) {
    const section = line.match(/^\s*\[([^\]]+)\]\s*$/);
    if (section) inside = section[1] === "workspace.package";
    else if (inside) {
      const v = line.match(/^\s*version\s*=\s*"([^"]+)"/);
      if (v) return v[1];
    }
  }
  throw new Error("version not found under [workspace.package] in Cargo.toml");
}

// GitHub's heading slugs: lowercase, drop punctuation except hyphens and underscores, spaces to hyphens, repeats get -1, -2.
function makeSlugger() {
  const seen = Object.create(null);
  return (text) => {
    const base = text.toLowerCase().replace(/[^\p{L}\p{M}\p{N}\p{Pc}\- ]/gu, "").replace(/ /g, "-") || "section";
    let slug = base;
    while (slug in seen) slug = `${base}-${++seen[base]}`;
    seen[slug] = 0;
    return slug;
  };
}

// Plain text of inline tokens / of a block token (heading ids, descriptions, search index).
const stripTags = (html) => html.replace(/<[^>]*>/g, " ");
const squash = (s) => s.replace(/\s+/g, " ").trim();
const ALERT = /^\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*/i;
function plain(tokens = []) {
  return tokens
    .map((t) => (t.tokens ? plain(t.tokens) : t.type === "br" ? " " : t.type === "html" ? stripTags(t.text) : (t.text ?? t.raw ?? "")))
    .join("");
}
function blockText(t) {
  switch (t.type) {
    case "code":
      return t.text;
    case "html":
      return stripTags(t.text);
    case "table":
      return [...t.header, ...t.rows.flat()].map((c) => plain(c.tokens)).join(" ");
    case "list":
      return t.items.map(blockText).join(" ");
    case "space":
    case "hr":
      return "";
    case "blockquote":
    case "list_item":
      return t.tokens.map(blockText).join(" ");
    default:
      return plain(t.tokens ?? [{ text: t.text }]).replace(ALERT, "");
  }
}

const ALERTS = { note: "Note", tip: "Tip", important: "Important", warning: "Warning", caution: "Caution" };

function renderMarkdown(page, ctx) {
  const marked = new Marked({ gfm: true });
  const tokens = marked.lexer(page.markdown);
  const slug = makeSlugger();
  const headings = [];
  marked.walkTokens(tokens, (t) => {
    if (t.type !== "heading") return;
    t.plainText = squash(plain(t.tokens));
    t.id = slug(t.plainText);
    headings.push({ depth: t.depth, text: t.plainText, id: t.id });
  });

  // Links between sources become links between pages; other repository files link to GitHub (the repository is public).
  function link({ href, title, tokens: inline }) {
    const inner = this.parser.parseInline(inline);
    const attr = title ? ` title="${esc(title)}"` : "";
    if (href.startsWith("#")) return `<a href="${esc(href)}"${attr}>${inner}</a>`;
    if (/^(https?:)?\/\//i.test(href)) return `<a href="${esc(href)}" rel="noopener"${attr}>${inner}</a>`;
    if (/^mailto:/i.test(href)) return `<a href="${esc(href)}"${attr}>${inner}</a>`;
    if (/^[a-z][a-z0-9+.-]*:/i.test(href)) {
      warn(`${page.source}: link with unsupported scheme left as text: ${href}`);
      return inner;
    }
    const [target, ...rest] = href.split("#");
    const hash = rest.length ? `#${rest.join("#")}` : "";
    let decoded = target.split("?")[0];
    try {
      decoded = decodeURI(decoded);
    } catch {
      /* keep as written */
    }
    const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(page.source), decoded));
    const dest = ctx.bySource.get(resolved);
    // A link whose text is just the file name ("installation.md") reads as the page's title on the site.
    const text = /^[\w./-]+\.md$/i.test(squash(plain(inline))) ? esc(dest?.label ?? "") : "";
    if (dest) return `<a href="${esc(pageHref(dest) + hash)}"${attr}>${text || inner}</a>`;
    if (ctx.missing.has(resolved)) warn(`${page.source}: link to ${resolved} left as plain repo path (page not generated)`);
    if (resolved.startsWith("../")) return inner;
    const kind = decoded.endsWith("/") ? "tree" : "blob";
    return `<a href="https://github.com/C-rtex-ai/Cortex/${kind}/main/${encodeURI(resolved)}${hash}" rel="noopener"${attr}>${inner}</a>`;
  }

  marked.use({
    renderer: {
      heading(t) {
        const inner = this.parser.parseInline(t.tokens);
        const anchor =
          t.depth === 2 || t.depth === 3
            ? `<a class="anchor" href="#${t.id}" aria-label="Link to this section: ${esc(t.plainText)}">#</a>`
            : "";
        return `<h${t.depth} id="${t.id}">${inner}${anchor}</h${t.depth}>\n`;
      },
      code({ text, lang }) {
        const label = (lang ?? "").trim().split(/\s+/)[0] || "text";
        const name = label === "text" ? "Code block" : `${label} code block`;
        return `<div class="code"><div class="code-head"><span class="code-lang">${esc(label)}</span></div><pre tabindex="0" role="region" aria-label="${esc(name)}"><code>${esc(text)}</code></pre></div>\n`;
      },
      link,
      image({ href, text }) {
        warn(`${page.source}: image ${href} is not supported; alt text used`);
        return esc(text);
      },
      // Default table markup, wrapped so wide tables scroll inside their own box.
      table(t) {
        const name = t.header.map((c) => squash(plain(c.tokens))).join(", ");
        return `<div class="table-wrap" tabindex="0" role="region" aria-label="Table: ${esc(name)}">${Renderer.prototype.table.call(this, t)}</div>\n`;
      },
      // GitHub alerts become labelled callouts; other quotes stay quotes.
      blockquote({ tokens: inner }) {
        const body = this.parser.parse(inner);
        const m = body.match(/^<p>\s*\[!(NOTE|TIP|IMPORTANT|WARNING|CAUTION)\]\s*/i);
        if (!m) return `<blockquote>\n${body}</blockquote>\n`;
        const kind = m[1].toLowerCase();
        const rest = `<p>${body.slice(m[0].length).replace(/^<br>\s*/, "")}`.replace(/^<p><\/p>\s*/, "");
        return `<div class="callout callout-${kind}" role="note"><p class="callout-title">${ALERTS[kind]}</p>\n${rest}</div>\n`;
      },
    },
  });

  // Images that are repository files (the README's screenshots) are copied next to the pages and linked from there.
  const html = marked.parser(tokens).replace(/(<img\b[^>]*?\ssrc=")([^"]+)(")/g, (whole, open, src, close) => {
    if (/^([a-z][a-z0-9+.-]*:|\/)/i.test(src)) return whole;
    const resolved = path.posix.normalize(path.posix.join(path.posix.dirname(page.source), src));
    const file = path.join(repo, resolved);
    if (!existsSync(file)) return whole;
    ctx.images.set(path.basename(file), file);
    return `${open}img/${path.basename(file)}${close}`;
  });

  // Search sections: one per h1/h2/h3, holding the plain text that follows it.
  const firstHeading = tokens.find((t) => t.type === "heading");
  const sections = [];
  let current = { heading: firstHeading?.plainText ?? page.source, anchor: firstHeading?.id ?? "", depth: firstHeading?.depth ?? 1, text: [] };
  for (const t of tokens) {
    if (t === firstHeading) continue;
    if (t.type === "heading" && t.depth <= 3) {
      sections.push(current);
      current = { heading: t.plainText, anchor: t.id, depth: t.depth, text: [] };
    } else {
      current.text.push(blockText(t.type === "heading" ? { type: "text", text: t.plainText } : t));
    }
  }
  sections.push(current);
  const firstParagraph = tokens.find((t) => t.type === "paragraph");
  return {
    html,
    headings,
    h1: headings.find((h) => h.depth === 1)?.text,
    description: firstParagraph ? squash(plain(firstParagraph.tokens)) : "",
    sections: sections
      .map((s) => ({ ...s, text: squash(s.text.join(" ")) }))
      .filter((s) => s.anchor && (s.text || s.depth > 1)),
  };
}

// Only the pages in docs.config.mjs are published. Other docs/*.md (audits, QA reports) are internal and stay out.
function loadPages() {
  const list = configured.map((p) => ({ ...p }));
  const present = [];
  const missing = new Set();
  for (const p of list) {
    const file = path.join(repo, p.source);
    if (!existsSync(file)) {
      warn(`${p.source} not found: page ${p.out} left out`);
      missing.add(p.source);
      continue;
    }
    present.push({ ...p, markdown: readFileSync(file, "utf8").replace(/^﻿/, "").replace(/\r\n?/g, "\n") });
  }
  const outs = new Set();
  for (const p of present) {
    if (outs.has(p.out)) throw new Error(`two sources map to ${p.out}`);
    outs.add(p.out);
  }
  return { present, missing };
}

function navHtml(pages, current) {
  const groups = [];
  for (const p of pages) {
    let g = groups.find((x) => x.name === p.group);
    if (!g) groups.push((g = { name: p.group, items: [] }));
    g.items.push(p);
  }
  return groups
    .map((g) => {
      const items = g.items
        .map((p) => `<li><a href="${pageHref(p)}"${p === current ? ' aria-current="page"' : ""}>${esc(p.label)}</a></li>`)
        .join("");
      return `        <div class="nav-group"><p class="nav-title">${esc(g.name)}</p><ul>${items}</ul></div>`;
    })
    .join("\n");
}

function pageHtml(page, pages, version) {
  const i = pages.indexOf(page);
  const toc = page.headings.filter((h) => h.depth === 2 || h.depth === 3);
  const description = page.description.length > 160 ? `${page.description.slice(0, 157).replace(/\s+\S*$/, "").replace(/[\s.,;:]+$/, "")}...` : page.description;
  const pager = (p, cls, label) =>
    p ? `<a class="${cls}" href="${pageHref(p)}" rel="${cls}"><small>${label}</small><span>${esc(p.label)}</span></a>` : "";
  const tocHtml = toc.length
    ? `
        <nav class="toc" aria-labelledby="cx-toc-title">
          <p class="toc-title" id="cx-toc-title">On this page</p>
          <ul>${toc.map((h) => `<li class="d${h.depth}"><a href="#${h.id}">${esc(h.text)}</a></li>`).join("")}</ul>
        </nav>
      `
    : "";
  return `<!doctype html>
<html lang="en">
  <head>
    <meta charset="utf-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1" />
    <meta name="color-scheme" content="dark" />
    <meta name="theme-color" content="#0D0F0E" />
    <title>${esc(page.label)} | Cortex Orchestrator docs</title>
    <meta name="description" content="${esc(description)}" />
    <link rel="canonical" href="${pageUrl(page)}" />
    <meta property="og:type" content="website" />
    <meta property="og:locale" content="en_US" />
    <meta property="og:site_name" content="Cortex Orchestrator docs" />
    <meta property="og:title" content="${esc(`${page.label} | Cortex Orchestrator docs`)}" />
    <meta property="og:description" content="${esc(description)}" />
    <meta property="og:url" content="${pageUrl(page)}" />
    <meta property="og:image" content="${site}/og.png" />
    <meta property="og:image:type" content="image/png" />
    <meta property="og:image:width" content="1200" />
    <meta property="og:image:height" content="630" />
    <meta property="og:image:alt" content="Cortex — Windows app that runs Claude Code, Codex and OpenCode as owned processes" />
    <meta name="twitter:card" content="summary_large_image" />
    <meta name="twitter:site" content="@CortexDevs" />
    <meta name="twitter:title" content="${esc(`${page.label} | Cortex Orchestrator docs`)}" />
    <meta name="twitter:description" content="${esc(description)}" />
    <meta name="twitter:image" content="${site}/og.png" />
    <meta name="twitter:image:alt" content="Cortex — Windows app that runs Claude Code, Codex and OpenCode as owned processes" />
    <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
    <link rel="icon" href="/favicon.ico" sizes="any" />
    <link rel="apple-touch-icon" href="/assets/logo.png" />
    <script>document.documentElement.classList.add("js");</script>
    <script type="module" src="/src/main.js"></script>
  </head>
  <body>
    <a class="skip" href="#cx-main">Skip to content</a>
    <header class="topbar">
      <div class="topbar-row">
        <button class="menu-btn" type="button" aria-expanded="false" aria-controls="cx-sidebar">Menu</button>
        <a class="brand" href="./" aria-label="Cortex documentation, overview">
          <span class="mark" aria-hidden="true"></span>
          <span class="wordmark">CORTEX</span>
        </a>
        <span class="docs-label">Docs</span>
        <button class="search-btn" type="button" data-search-open aria-haspopup="dialog" aria-controls="cx-search" aria-keyshortcuts="Control+K Meta+K /">
          <span>Search</span><kbd>Ctrl K</kbd>
        </button>
      </div>
    </header>
    <div class="layout">
      <nav class="sidenav" id="cx-sidebar" aria-label="Documentation">
${navHtml(pages, page)}
      </nav>
      <main id="cx-main" class="content">
        <article class="doc">
          <p class="eyebrow">${esc(page.group)}</p>
${page.html}
        </article>
        <nav class="pager" aria-label="Previous and next page">${pager(pages[i - 1], "prev", "Previous")}${pager(pages[i + 1], "next", "Next")}</nav>
      </main>
      <aside class="toc-col">${tocHtml}</aside>
    </div>
    <div class="scrim" aria-hidden="true"></div>
    <footer class="site-footer">
      <p>These pages are generated from README.md and docs/*.md in the Cortex repository. Cortex ${esc(version)}.</p>
    </footer>
    <dialog class="search" id="cx-search" role="dialog" aria-modal="true" aria-label="Search the documentation">
      <div class="search-panel">
        <div class="search-box">
          <label class="sr-only" for="cx-search-input">Search the documentation</label>
          <input id="cx-search-input" type="search" role="combobox" aria-expanded="false" aria-controls="cx-search-results" aria-autocomplete="list" autocomplete="off" spellcheck="false" placeholder="Search the documentation" />
          <button class="search-close" type="button" aria-label="Close search">Esc</button>
        </div>
        <p class="search-status" id="cx-search-status" role="status" aria-live="polite">Type to search.</p>
        <div class="search-results" id="cx-search-results" role="listbox" aria-label="Results"></div>
      </div>
    </dialog>
    <div class="sr-only" id="cx-live" role="status" aria-live="polite"></div>
  </body>
</html>
`;
}

function main() {
  const version = workspaceVersion();
  const { present, missing } = loadPages();
  const ctx = { bySource: new Map(present.map((p) => [p.source, p])), missing, images: new Map() };
  // Labels first: a page's links may name pages rendered after it.
  for (const p of present) p.label ??= /^# (.+)$/m.exec(p.markdown)?.[1].trim() ?? path.basename(p.source, ".md");
  for (const p of present) Object.assign(p, renderMarkdown(p, ctx));
  const index = present.flatMap((p) =>
    p.sections.map((s) => ({ page: p.label, url: p.out, heading: s.heading, anchor: s.anchor, text: s.text })),
  );

  rmSync(outDir, { recursive: true, force: true });
  mkdirSync(path.join(outDir, "public"), { recursive: true });
  for (const p of present) writeFileSync(path.join(outDir, p.out), pageHtml(p, present, version));
  writeFileSync(path.join(outDir, "public", "search-index.json"), JSON.stringify(index));
  copyFileSync(iconSource, path.join(outDir, "public", "favicon.ico"));
  copyFileSync(svgIconSource, path.join(outDir, "public", "favicon.svg"));
  mkdirSync(path.join(outDir, "public", "assets"), { recursive: true });
  copyFileSync(touchIconSource, path.join(outDir, "public", "assets", "logo.png"));
  mkdirSync(path.join(outDir, "public", "img"), { recursive: true });
  for (const [name, file] of ctx.images) copyFileSync(file, path.join(outDir, "public", "img", name));
  console.log(`generated ${present.length} pages and ${index.length} search entries (Cortex ${version})`);
}

main();
