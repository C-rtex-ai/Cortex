import { render, screen, within } from "@testing-library/react";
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

/** Opens a section of Settings the way a person does: the gear, then the Configuration sidebar. */
export async function openConfig(user: ReturnType<typeof userEvent.setup>, name: "General" | "MCP" | "Skills" | "Hooks" | "Behaviours") {
  await user.click(screen.getByRole("button", { name: /^Settings/ }));
  const nav = within(screen.getByRole("navigation", { name: "Configuration" }));
  await user.click(nav.getByRole("button", { name: new RegExp(`^${name}`) }));
}

/** Opens "Show details" inside `scope`: the technical side of a message stays closed until a person asks for it. */
export async function showDetails(user: ReturnType<typeof userEvent.setup>, scope: HTMLElement) {
  await user.click(within(scope).getByRole("button", { name: "Show details" }));
}

/** A button of the Agent console (the Console tab): the card's own Start, on its front, has the same name. */
export function inConsole(name: string): HTMLElement {
  return within(screen.getByRole("complementary", { name: "Agent console" })).getByRole("button", { name });
}

export function card(name: string): HTMLElement {
  return screen.getByRole("group", { name });
}
