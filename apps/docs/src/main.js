import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@cortex-ui/styles/tokens.css";
import "./docs.css";
import { initSearch } from "./search.js";

const live = document.getElementById("cx-live");
const announce = (message) => {
  if (!live) return;
  live.textContent = "";
  setTimeout(() => (live.textContent = message), 50);
};

// Copy buttons on code blocks (added here so pages without JS have no dead control).
async function copyText(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const area = Object.assign(document.createElement("textarea"), { value: text });
    area.style.cssText = "position:fixed;opacity:0";
    document.body.append(area);
    area.select();
    let ok = false;
    try {
      ok = document.execCommand("copy");
    } catch {
      /* clipboard unavailable */
    }
    area.remove();
    return ok;
  }
}

for (const box of document.querySelectorAll(".code")) {
  const button = Object.assign(document.createElement("button"), { type: "button", className: "code-copy", textContent: "Copy" });
  button.setAttribute("aria-label", "Copy code");
  let timer;
  button.addEventListener("click", async () => {
    const ok = await copyText(box.querySelector("code").textContent);
    button.focus();
    button.textContent = ok ? "Copied" : "Copy failed";
    announce(ok ? "Copied" : "Copy failed");
    clearTimeout(timer);
    timer = setTimeout(() => (button.textContent = "Copy"), 2000);
  });
  box.querySelector(".code-head").append(button);
}

// "On this page" scroll-spy: the last heading that has passed the top bar is current.
const tocLinks = [...document.querySelectorAll(".toc a")];
const tocTargets = tocLinks.map((a) => document.getElementById(decodeURIComponent(a.hash.slice(1))));
if (tocLinks.length) {
  let shown = -2;
  let queued = false;
  const spy = () => {
    queued = false;
    const line = (parseFloat(getComputedStyle(document.documentElement).scrollPaddingTop) || 76) + 8;
    let current = -1;
    tocTargets.forEach((el, i) => el && el.getBoundingClientRect().top <= line && (current = i));
    if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2) current = tocLinks.length - 1;
    if (current === shown) return;
    shown = current;
    tocLinks.forEach((a, i) => (i === current ? a.setAttribute("aria-current", "location") : a.removeAttribute("aria-current")));
    tocLinks[current]?.scrollIntoView({ block: "nearest" });
  };
  const queue = () => queued || ((queued = true), requestAnimationFrame(spy));
  addEventListener("scroll", queue, { passive: true });
  addEventListener("resize", queue);
  spy();
}

// Below 900px the navigation is an off-canvas drawer.
const menuButton = document.querySelector(".menu-btn");
const drawer = document.getElementById("cx-sidebar");
const inertWhenOpen = document.querySelectorAll("#cx-main, .site-footer");
function setDrawer(open, returnFocus = true) {
  document.documentElement.classList.toggle("nav-open", open);
  menuButton.setAttribute("aria-expanded", String(open));
  inertWhenOpen.forEach((el) => (el.inert = open));
  if (open) (drawer.querySelector("[aria-current]") ?? drawer.querySelector("a"))?.focus();
  else if (returnFocus) menuButton.focus();
}
const isOpen = () => document.documentElement.classList.contains("nav-open");
menuButton?.addEventListener("click", () => setDrawer(!isOpen()));
document.querySelector(".scrim")?.addEventListener("click", () => setDrawer(false));
document.addEventListener("keydown", (e) => e.key === "Escape" && isOpen() && setDrawer(false));
matchMedia("(min-width: 900px)").addEventListener("change", (e) => e.matches && isOpen() && setDrawer(false, false));

if (/Mac|iPhone|iPad/.test(navigator.platform)) document.querySelector(".search-btn kbd").textContent = "⌘ K";
initSearch();
