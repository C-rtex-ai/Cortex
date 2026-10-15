// Client-side search over search-index.json (built from the same Markdown as the pages). No server, no library.
const esc = (s) => s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const mark = (text, rx) => (rx ? text.split(rx).map((part, i) => (i % 2 ? `<mark>${esc(part)}</mark>` : esc(part))).join("") : esc(text));

export function initSearch() {
  const dialog = document.getElementById("cx-search");
  const input = document.getElementById("cx-search-input");
  const list = document.getElementById("cx-search-results");
  const status = document.getElementById("cx-search-status");
  if (!dialog || typeof dialog.showModal !== "function") return;
  let index = null; // fetched on first open, relative to the page URL
  let active = -1;

  const load = () =>
    (index ??= fetch(new URL("search-index.json", location.href))
      .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
      .then((rows) => rows.map((e) => ({ ...e, t: e.page.toLowerCase(), h: e.heading.toLowerCase(), b: e.text.toLowerCase() })))
      .catch((error) => {
        index = null;
        throw error;
      }));

  // Every term must match; heading and page title weigh more than the body.
  function rank(rows, terms, phrase) {
    const hits = [];
    for (const e of rows) {
      let score = e.h === phrase ? 20 : 0;
      for (const term of terms) {
        const inHeading = e.h.includes(term);
        const inTitle = e.t.includes(term);
        const inBody = e.b.includes(term);
        if (!inHeading && !inTitle && !inBody) {
          score = -1;
          break;
        }
        score += (inHeading ? 10 : 0) + (inTitle ? 4 : 0) + (inBody ? 1 + Math.min(e.b.split(term).length - 1, 5) / 4 : 0);
      }
      if (score > 0) hits.push({ e, score });
    }
    return hits.sort((a, b) => b.score - a.score).slice(0, 20);
  }

  function snippet(e, terms, rx) {
    const hits = terms.map((t) => e.b.indexOf(t)).filter((i) => i >= 0);
    const at = hits.length ? Math.min(...hits) : 0; // no body hit (the heading matched): show the start of the section
    const from = Math.max(0, at - 50);
    const to = Math.min(e.text.length, at + 110);
    return (from ? "…" : "") + mark(e.text.slice(from, to), rx) + (to < e.text.length ? "…" : "");
  }

  function setActive(i) {
    const nodes = [...list.children];
    if (!nodes.length) return;
    active = (i + nodes.length) % nodes.length;
    nodes.forEach((n, k) => n.setAttribute("aria-selected", String(k === active)));
    input.setAttribute("aria-activedescendant", nodes[active].id);
    nodes[active].scrollIntoView({ block: "nearest" });
  }

  async function update() {
    const query = input.value.trim();
    let rows;
    try {
      rows = await load();
    } catch {
      list.replaceChildren();
      status.textContent = "Search is unavailable: the index could not be loaded.";
      return;
    }
    if (query !== input.value.trim()) return;
    const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
    const hits = terms.length ? rank(rows, terms, query.toLowerCase()) : [];
    const rx = terms.length ? new RegExp(`(${terms.map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|")})`, "gi") : null;
    list.innerHTML = hits
      .map(
        ({ e }, i) =>
          `<a role="option" class="hit" id="cx-hit-${i}" aria-selected="false" href="${esc(e.url + (e.anchor ? `#${e.anchor}` : ""))}">` +
          `<span class="hit-title"><span class="hit-page">${esc(e.page)}</span>${e.heading === e.page ? "" : `<span class="hit-heading">${mark(e.heading, rx)}</span>`}</span>` +
          `<span class="hit-text">${snippet(e, terms, rx)}</span></a>`,
      )
      .join("");
    input.setAttribute("aria-expanded", String(hits.length > 0));
    input.removeAttribute("aria-activedescendant");
    active = -1;
    setActive(0);
    status.textContent = !terms.length ? "Type to search." : hits.length ? `${hits.length} result${hits.length > 1 ? "s" : ""}` : `No results for "${query}".`;
  }

  const open = () => {
    if (dialog.open) return;
    dialog.showModal();
    input.select();
    update();
  };

  document.querySelectorAll("[data-search-open]").forEach((b) => b.addEventListener("click", open));
  document.addEventListener("keydown", (e) => {
    const t = e.target;
    if (e.defaultPrevented || dialog.open || e.altKey) return;
    if (t instanceof HTMLElement && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName))) return;
    if ((e.key === "/" && !e.ctrlKey && !e.metaKey) || (e.key.toLowerCase() === "k" && (e.ctrlKey || e.metaKey))) {
      e.preventDefault();
      open();
    }
  });
  input.addEventListener("input", update);
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      setActive(active + (e.key === "ArrowDown" ? 1 : -1));
    } else if (e.key === "Enter" && active >= 0) {
      e.preventDefault();
      list.children[active].click();
    } else if (e.key === "Escape") {
      // Not left to the native dialog: Chromium may swallow the first Escape of a dialog opened from the keyboard.
      e.preventDefault();
      dialog.close();
    }
  });
  list.addEventListener("click", () => dialog.close()); // a link to the current page does not reload it
  dialog.querySelector(".search-close").addEventListener("click", () => dialog.close());
  dialog.addEventListener("click", (e) => e.target === dialog && dialog.close());
}
