import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@cortex-ui/styles/tokens.css";
import "./landing.css";

document.documentElement.classList.add("js");

// Screenshot tabs: without JS both screens stay visible, one under the other.
const tabs = Array.from(document.querySelectorAll('[role="tab"]'));
const screens = new Map(tabs.map((tab) => [tab, document.getElementById(tab.getAttribute("aria-controls"))]));

function select(selected) {
  for (const tab of tabs) {
    const active = tab === selected;
    tab.setAttribute("aria-selected", String(active));
    tab.tabIndex = active ? 0 : -1;
    screens.get(tab).hidden = !active;
  }
}

if (tabs.length) {
  select(tabs[0]);
  tabs.forEach((tab, index) => {
    tab.addEventListener("click", () => select(tab));
    tab.addEventListener("keydown", (event) => {
      const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
      if (step === undefined) return;
      event.preventDefault();
      const next = tabs[(index + step + tabs.length) % tabs.length];
      select(next);
      next.focus();
    });
  });
}

// The mobile menu is a <details>; close it after picking a section.
const menu = document.querySelector(".menu");
menu?.addEventListener("click", (event) => {
  if (event.target instanceof HTMLAnchorElement) menu.open = false;
});
