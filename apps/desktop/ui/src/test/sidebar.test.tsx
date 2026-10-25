import { cleanup, render, screen, within } from "@testing-library/react";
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
  mcp: null,
};

function renderSidebar(screen: Screen = "agents", onNavigate = vi.fn(), pendingAuthorizations?: number) {
  render(
    <Sidebar core={READY} screen={screen} onNavigate={onNavigate} pendingAuthorizations={pendingAuthorizations} />,
  );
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

  it("enables Tasks and navigates to it, marking it as the current screen when it is open", async () => {
    const onNavigate = renderSidebar();
    const tasks = screen.getByRole("button", { name: "Tasks" });
    expect(tasks).not.toHaveAttribute("aria-disabled");
    expect(tasks).not.toHaveAttribute("title");
    expect(tasks).not.toHaveAttribute("aria-current");

    await userEvent.click(tasks);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("tasks");

    cleanup();
    renderSidebar("tasks");
    expect(screen.getByRole("button", { name: "Tasks" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it("enables MCP and navigates to it, marking it as the current screen when it is open", async () => {
    const onNavigate = renderSidebar();
    const mcp = screen.getByRole("button", { name: "MCP" });
    expect(mcp).not.toHaveAttribute("aria-disabled");
    expect(mcp).not.toHaveAttribute("title");
    expect(mcp).not.toHaveAttribute("aria-current");

    await userEvent.click(mcp);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("mcp");

    cleanup();
    renderSidebar("mcp");
    expect(screen.getByRole("button", { name: "MCP" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it("enables Skills and navigates to it, marking it as the current screen when it is open", async () => {
    const onNavigate = renderSidebar();
    const skills = screen.getByRole("button", { name: "Skills" });
    expect(skills).not.toHaveAttribute("aria-disabled");
    expect(skills).not.toHaveAttribute("title");
    expect(skills).not.toHaveAttribute("aria-current");

    await userEvent.click(skills);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("skills");

    cleanup();
    renderSidebar("skills");
    expect(screen.getByRole("button", { name: "Skills" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it.each([
    ["Hooks", "hooks"],
    ["Behaviours", "behaviours"],
] as const)("enables %s and navigates to it, marking it as the current screen when it is open", async (name, target) => {
    const onNavigate = renderSidebar();
    const item = screen.getByRole("button", { name });
    expect(item).not.toHaveAttribute("aria-disabled");
    expect(item).not.toHaveAttribute("title");

    await userEvent.click(item);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith(target);

    cleanup();
    renderSidebar(target);
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it("enables Runtimes right after Processes in SYSTEM and navigates to it, marking it when it is open", async () => {
    const onNavigate = renderSidebar();
    const system = screen.getByText("SYSTEM").parentElement!;
    // The category label is a button too; the items are the ones without aria-expanded.
    expect(
      within(system)
        .getAllByRole("button")
        .filter((item) => !item.hasAttribute("aria-expanded"))
        .map((item) => item.textContent),
    ).toEqual([
      "Processes",
      "Runtimes",
      "Resources",
      "Events",
    ]);
    const runtimes = screen.getByRole("button", { name: "Runtimes" });
    expect(runtimes).not.toHaveAttribute("aria-disabled");
    expect(runtimes).not.toHaveAttribute("title");
    expect(runtimes).not.toHaveAttribute("aria-current");
    expect(runtimes.querySelector("svg path")).toHaveAttribute("d");

    await userEvent.click(runtimes);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("runtimes");

    cleanup();
    renderSidebar("runtimes");
    expect(screen.getByRole("button", { name: "Runtimes" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it("opens and closes a category from its label, hiding its items when closed", async () => {
    renderSidebar();
    const core = screen.getByRole("button", { name: "CORE" });
    expect(core).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Agents" })).toBeInTheDocument();

    await userEvent.click(core);
    expect(core).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("button", { name: "Agents" })).toBeNull();

    await userEvent.click(core);
    expect(core).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "Agents" })).toBeInTheDocument();
  });

  describe("pending authorizations badge", () => {
    it("shows nothing while no request is pending", () => {
      renderSidebar();
      expect(screen.queryByRole("img")).toBeNull();
      cleanup();
      renderSidebar("agents", vi.fn(), 0);
      expect(screen.queryByRole("img")).toBeNull();
    });

    it("counts the pending requests on the MCP item, with a name that says what it counts", () => {
      renderSidebar("agents", vi.fn(), 2);
      const mcp = screen.getByRole("button", { name: "MCP 2 pending authorization requests" });
      expect(within(mcp).getByRole("img", { name: "2 pending authorization requests" })).toHaveTextContent("2");
      // No other item carries a badge.
      expect(screen.getAllByRole("img")).toHaveLength(1);
    });

    it("says request in the singular for one", () => {
      renderSidebar("agents", vi.fn(), 1);
      expect(screen.getByRole("img", { name: "1 pending authorization request" })).toBeInTheDocument();
    });

    it("stays on the MCP item while another screen is open", () => {
      renderSidebar("processes", vi.fn(), 3);
      expect(screen.getByRole("img", { name: "3 pending authorization requests" })).toBeInTheDocument();
    });
  });

  it.each(["Context", "Resources", "Events", "Tools"])(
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
