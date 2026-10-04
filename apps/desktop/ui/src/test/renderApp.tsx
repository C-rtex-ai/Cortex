import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { StrictMode } from "react";

import { App } from "../App";
import { FakeCore } from "./fakeCore";

/** Renders the real app against a fake Core and waits until the Agents are loaded. */
export async function renderApp(core: FakeCore, options: { strict?: boolean; awaitLoad?: boolean } = {}) {
  const user = userEvent.setup();
  const tree = <App client={core} />;
  const view = render(options.strict ? <StrictMode>{tree}</StrictMode> : tree);
  await screen.findByRole("heading", { name: "Agents" });
  if (options.awaitLoad !== false) await screen.findByText(/^\d+ agents?$/);
  return { user, ...view };
}

export function card(name: string): HTMLElement {
  return screen.getByRole("group", { name });
}
