import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";

import type { DesktopWindow } from "../api/client";
import { App } from "../App";
import { PAGE_LABELS, type PageId, isSettingsPage } from "../navigation";
import { FakeCore } from "./fakeCore";

interface RenderOptions {
  strict?: boolean;
  awaitLoad?: boolean;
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
  return { user, ...view };
}

/** Opens a page the way a person does: its button in the sidebar, or Settings and then its section (WIT-61). */
export async function openPage(user: ReturnType<typeof userEvent.setup>, label: string) {
  const page = (Object.keys(PAGE_LABELS) as PageId[]).find((id) => PAGE_LABELS[id] === label);
  if (!page) throw new Error(`No page is named ${label}`);
  const primary = within(screen.getByRole("navigation", { name: "Primary" }));
  if (isSettingsPage(page)) {
    if (!screen.queryByRole("dialog", { name: "Settings" })) await user.click(primary.getByRole("button", { name: /^Settings/ }));
    const sections = within(await screen.findByRole("navigation", { name: "Settings sections" }));
    return user.click(sections.getByRole("button", { name: new RegExp(`^${label}`) }));
  }
  await user.click(primary.getByRole("button", { name: new RegExp(`^${label}`) }));
}

/** Opens the direct chat with an Agent in Chats (WIT-47), the place that took over from the Agent console. */
export async function openChat(user: ReturnType<typeof userEvent.setup>, agentName: string) {
  await openPage(user, "Chats");
  await user.click(
    within(screen.getByRole("navigation", { name: "Chats" })).getByRole("button", {
      name: new RegExp(`(^|\\s)${agentName}(\\s|$)`),
    }),
  );
}

/** The direct chat on screen: the selected Agent, its reports and its instruction field. */
export function chatPane(): HTMLElement {
  return screen.getByRole("region", { name: /^Chat with / });
}

/** Opens "Show details" inside `scope`: the technical side of a message stays closed until a person asks for it. */
export async function showDetails(user: ReturnType<typeof userEvent.setup>, scope: HTMLElement) {
  await user.click(within(scope).getByRole("button", { name: "Show details" }));
}

/** A button of the direct chat on screen: the card's own Start, on its front, has the same name. */
export function inConsole(name: string): HTMLElement {
  return within(chatPane()).getByRole("button", { name });
}

export function card(name: string): HTMLElement {
  return screen.getByRole("group", { name });
}
