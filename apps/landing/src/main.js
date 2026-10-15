import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@fontsource/jetbrains-mono/latin-600.css";
import "@cortex-ui/styles/tokens.css";
import "./landing.css";
import { init as initBeta } from "./beta.js";

document.documentElement.classList.add("js");

// The run timeline draws its bars once it is on screen; without JS or the observer they are simply there.
const timeline = document.querySelector(".timeline");
if (timeline) {
  if ("IntersectionObserver" in window) {
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          timeline.classList.add("is-in");
          observer.disconnect();
        }
      },
      { threshold: 0.35 },
    );
    observer.observe(timeline);
  } else {
    timeline.classList.add("is-in");
  }
}

// The mobile menu is a <details>; close it after picking a section or pressing Escape.
const menu = document.querySelector(".menu");
menu?.addEventListener("click", (event) => {
  if (event.target instanceof HTMLAnchorElement) menu.open = false;
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && menu?.open) {
    menu.open = false;
    menu.querySelector("summary")?.focus();
  }
});

// Beta registration: renders into #beta-app; without JavaScript the section keeps its static text.
initBeta();
