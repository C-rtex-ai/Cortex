import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import type { CoreStatusDto } from "../api/types";
import { Sidebar, type Screen } from "../components/Sidebar";

const READY: CoreStatusDto = {
  version: "0.1.0",
  phase: "READY",
  startup_error: null,
  data_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex",
  data_dir_display: "~\\AppData\\Local\\Cortex",
};

function renderSidebar(screen: Screen = "agents", onNavigate = vi.fn()) {
  render(<Sidebar core={READY} screen={screen} onNavigate={onNavigate} />);
  return onNavigate;
}

describe("Sidebar", () => {
  it("lists the sections of the approved layout", () => {
    renderSidebar();
    for (const label of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS"]) {
      expect(screen.getAllByText(label).length).toBeGreaterThan(0);
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
  });

  it("has Agents selected and enabled", () => {
    renderSidebar();
    const agents = screen.getByRole("button", { name: "Agents" });
    expect(agents).toHaveAttribute("aria-current", "page");
    expect(agents).not.toHaveAttribute("aria-disabled");
  });

  it("enables Processes and navigates to it, marking the current screen", async () => {
    const onNavigate = renderSidebar();
    const processes = screen.getByRole("button", { name: "Processes" });
    expect(processes).not.toHaveAttribute("aria-disabled");
    expect(processes).not.toHaveAttribute("title");
    expect(processes).not.toHaveAttribute("aria-current");

    await userEvent.click(processes);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("processes");
  });

  it("marks Processes, not Agents, as the current screen when it is open", async () => {
    const onNavigate = renderSidebar("processes");
    expect(screen.getByRole("button", { name: "Processes" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");

    await userEvent.click(screen.getByRole("button", { name: "Agents" }));
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("agents");
  });

  it.each(["Tasks", "Context", "Resources", "Events", "MCP", "Tools", "Skills", "Hooks", "Behaviours"])(
    "keeps %s inert and labeled as unavailable",
    async (name) => {
      const onNavigate = renderSidebar();
      const item = screen.getByRole("button", { name });
      expect(item).toHaveAttribute("aria-disabled", "true");
      expect(item).toHaveAttribute("title", "Not available yet");
      expect(item).not.toHaveAttribute("aria-current");

      await userEvent.click(item);
      expect(onNavigate).not.toHaveBeenCalled();
      expect(screen.getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
      expect(item).not.toHaveAttribute("aria-current");
    },
  );

  it("shows the real Core phase and version on the WORKSPACE row", () => {
    renderSidebar();
    const status = screen.getByRole("group", { name: "Core status" });
    expect(within(status).getByText("ready")).toBeInTheDocument();
    expect(within(status).getByText("v0.1.0")).toBeInTheDocument();
    expect(screen.getByText("WORKSPACE")).toBeInTheDocument();
  });

  it("shows a dash as the phase when the Core has none", () => {
    render(<Sidebar core={{ ...READY, phase: null }} screen="agents" onNavigate={vi.fn()} />);
    expect(within(screen.getByRole("group", { name: "Core status" })).getByText("—")).toBeInTheDocument();
  });

  describe("WORKSPACE", () => {
    it("is the data directory of the Core, abbreviated, with the full path as its title", () => {
      renderSidebar();
      const path = screen.getByText(READY.data_dir_display!);
      expect(path).toHaveAttribute("title", READY.data_dir);
      // The sample workspace of the design never reaches the product.
      expect(screen.queryByText("~/cortex/default")).toBeNull();
    });

    it("is a dash, without a title, when the Core reports none", () => {
      render(
        <Sidebar
          core={{ ...READY, data_dir: null, data_dir_display: null }}
          screen="agents"
          onNavigate={vi.fn()}
        />,
      );
      const workspace = screen.getByText("WORKSPACE").parentElement!.parentElement!;
      const path = within(workspace).getAllByText("—").find((element) => !element.closest("[role=group]"))!;
      expect(path).not.toHaveAttribute("title");
    });
  });

  describe("account menu", () => {
    const trigger = () => screen.getByRole("button", { name: "Account menu" });
    const items = () => {
      const menu = screen.queryByRole("group", { name: "Account" });
      return menu ? within(menu).getAllByRole("button") : [];
    };

    it("shows placeholders only: nothing of the design's sample account", () => {
      renderSidebar();
      expect(within(trigger()).getAllByText("—")).toHaveLength(3);
      expect(screen.queryByText("operator")).toBeNull();
      expect(screen.queryByText("local / admin")).toBeNull();
      expect(trigger()).toHaveAttribute("aria-expanded", "false");
      expect(items()).toEqual([]);
    });

    it("opens on click with three disabled items and closes on a second click", async () => {
      renderSidebar();
      await userEvent.click(trigger());

      expect(trigger()).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByRole("group", { name: "Account" })).toBeInTheDocument();
      expect(items().map((item) => item.textContent)).toEqual(["Account settings", "Switch account", "Sign out"]);
      for (const item of items()) {
        expect(item).toHaveAttribute("aria-disabled", "true");
        expect(item).toHaveAttribute("title", "Not available yet");
      }
      // An item does nothing, not even close the menu.
      await userEvent.click(items()[2]);
      expect(items()).toHaveLength(3);

      await userEvent.click(trigger());
      expect(items()).toEqual([]);
    });

    it("stays open when its own padding is clicked", async () => {
      renderSidebar();
      await userEvent.click(trigger());

      await userEvent.click(screen.getByRole("group", { name: "Account" }));

      expect(items()).toHaveLength(3);
    });

    it("closes on a click outside of it", async () => {
      renderSidebar();
      await userEvent.click(trigger());
      expect(items()).toHaveLength(3);

      await userEvent.click(document.body);
      expect(items()).toEqual([]);
      expect(trigger()).toHaveAttribute("aria-expanded", "false");
    });

    it("closes on Escape and hands the focus back to the account row", async () => {
      renderSidebar();
      await userEvent.click(trigger());
      items()[0].focus();

      await userEvent.keyboard("{Escape}");
      expect(items()).toEqual([]);
      expect(trigger()).toHaveFocus();
    });

    it("opens from the keyboard", async () => {
      renderSidebar();
      trigger().focus();
      await userEvent.keyboard("{Enter}");
      expect(items()).toHaveLength(3);
      await userEvent.tab();
      expect(items()[0]).toHaveFocus();
    });

    it("closes when the focus leaves it", async () => {
      renderSidebar();
      await userEvent.click(trigger());
      items()[2].focus();

      await userEvent.tab();
      expect(items()).toEqual([]);
    });
  });
});
