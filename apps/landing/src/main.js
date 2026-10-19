import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "@cortex-ui/styles/tokens.css";
import "./landing.css";
import { init as initBeta } from "./beta.js";

// The recorded run plays once when it is on screen. Without JS, without the observer or with reduced motion, the
// board simply shows its final state (the CSS only hides the bars once .is-ready is set).
const board = document.querySelector(".board[data-play]");
const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
if (board && !reduced && "IntersectionObserver" in window) {
  board.classList.add("is-ready");
  // Plays once the lanes reach the upper three quarters of the viewport; a ratio threshold could never be met when
  // the board is taller than a short viewport (a phone held sideways).
  const observer = new IntersectionObserver(
    (entries) => {
      if (entries.some((entry) => entry.isIntersecting)) {
        board.classList.add("is-playing");
        observer.disconnect();
      }
    },
    { rootMargin: "0px 0px -25% 0px" },
  );
  observer.observe(board.querySelector(".lanes") ?? board);
}

// The mobile menu is a <details>; close it after picking a link or pressing Escape.
const menu = document.querySelector(".nav-menu");
menu?.addEventListener("click", (event) => {
  if (event.target instanceof HTMLAnchorElement) menu.open = false;
});
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && menu?.open) {
    menu.open = false;
    menu.querySelector("summary")?.focus();
  }
});

// The beta steps beside the form follow the view the form is in: 1 enter your details, 2 confirm the code, 3 download.
const STEP_OF_VIEW = { register: 1, full: 1, restore: 1, verify: 2, success: 3 };
const steps = [...document.querySelectorAll(".beta-steps > li")];
function markStep(view) {
  const current = STEP_OF_VIEW[view] ?? 0;
  steps.forEach((li, i) => {
    if (i + 1 === current) li.setAttribute("aria-current", "step");
    else li.removeAttribute("aria-current");
  });
}

// Beta registration: renders into #beta-app; without JavaScript the section keeps its static text.
initBeta({ onView: markStep });
