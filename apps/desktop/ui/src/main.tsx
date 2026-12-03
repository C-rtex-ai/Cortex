import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "./styles/tokens.css";
import "./styles/global.css";

import { StrictMode } from "react";
import { createRoot } from "react-dom/client";

import { App } from "./App";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { inDesktopApp, tauriClient, tauriDesktopWindow } from "./api/tauriClient";
import { storedTheme } from "./theme";

// `theme-boot.js` applied it before the first paint; this keeps it applied should that script not have run.
document.documentElement.dataset.theme = storedTheme();
// An app, not a web page: right-click opens no browser menu. The few menus Cortex has draw themselves.
document.addEventListener("contextmenu", (event) => event.preventDefault());

const root = document.getElementById("root");
if (!root) throw new Error("index.html has no #root element");

createRoot(root).render(
  <StrictMode>
    {/* In a plain browser there is no host window to read or control (QUAL-009). */}
    <ErrorBoundary>
      <App client={tauriClient} desktopWindow={inDesktopApp() ? tauriDesktopWindow : undefined} />
    </ErrorBoundary>
  </StrictMode>,
);
