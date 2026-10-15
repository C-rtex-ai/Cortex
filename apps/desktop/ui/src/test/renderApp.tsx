import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";

import type { DesktopWindow } from "../api/client";
import { App } from "../App";
import { FakeCore } from "./fakeCore";

interface RenderOptions {
  strict?: boolean;
  awaitLoad?: boolean;
  /** The right panel shows the Orchestrator until its Console tab is picked. */
  tab?: "console";
  /** The host window; without one the UI draws no window controls. */
  desktopWindow?: DesktopWindow;
}

/** Renders the real app against a fake Core and waits until the Agents are loaded. */
export async function renderApp(core: FakeCore, options: RenderOptions = {}) {
  const user = userEvent.setup();
  const tree = <App client={core} desktopWindow={options.desktopWindow} />;
  const view = render(options.strict ? <StrictMode>{tree}</StrictMode> : tree);
  await screen.findByRole("heading", { name: "Agents" });
  if (options.awaitLoad !== false) await screen.findByText(/^\d+ agents?$/);
  if (options.tab === "console") await user.click(screen.getByRole("tab", { name: "Console" }));
  return { user, ...view };
}

export function card(name: string): HTMLElement {
  return screen.getByRole("group", { name });
}
