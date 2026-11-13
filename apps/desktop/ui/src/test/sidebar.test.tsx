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

const MAIN = ["Agents", "Tasks", "Approvals", "Processes", "Runtimes"] as const;
const MAIN_SCREENS: Record<(typeof MAIN)[number], Screen> = {
  Agents: "agents",
  Tasks: "tasks",
  Approvals: "approvals",
  Processes: "processes",
  Runtimes: "runtimes",
};

describe("Sidebar", () => {
  it("lists exactly the five sections of the core loop, in order, with no group headers", () => {
    renderSidebar();
    const nav = within(screen.getByRole("navigation", { name: "Primary" }));
    const items = nav.getAllByRole("button").filter((button) => MAIN.includes(button.textContent as never));
    expect(items.map((item) => item.textContent)).toEqual([...MAIN]);
    for (const label of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS"]) {
      expect(screen.queryByText(label)).toBeNull();
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
  });

  it.each(["MCP", "Skills", "Hooks", "Behaviours", "Projects", "Context", "Resources", "Events", "Tools"])(
    "does not list %s: it is in Settings, or it was never available",
    (name) => {
      renderSidebar();
      expect(screen.queryByRole("button", { name })).toBeNull();
    },
  );

  it("has Agents selected and enabled", () => {
    renderSidebar();
    const agents = screen.getByRole("button", { name: "Agents" });
    expect(agents).toHaveAttribute("aria-current", "page");
    expect(agents).toBeEnabled();
  });

  it.each(MAIN)("opens %s and marks it as the current screen when it is open", async (name) => {
    const target = MAIN_SCREENS[name];
    const onNavigate = renderSidebar();
    const item = screen.getByRole("button", { name });
    expect(item).toBeEnabled();
    expect(item).not.toHaveAttribute("title");
    if (name !== "Agents") expect(item).not.toHaveAttribute("aria-current");

    await userEvent.click(item);
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith(target);

    cleanup();
    renderSidebar(target);
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-current", "page");
    if (name !== "Agents") expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
  });

  it("gives Runtimes an icon, like the other items", () => {
    renderSidebar();
    expect(screen.getByRole("button", { name: "Runtimes" }).querySelector("svg path")).toHaveAttribute("d");
  });

  describe("Settings gear", () => {
    it("opens Settings", async () => {
      const onNavigate = renderSidebar();
      await userEvent.click(screen.getByRole("button", { name: "Settings" }));
      expect(onNavigate).toHaveBeenCalledExactlyOnceWith("settings");
    });

    it.each(["settings", "mcp", "skills", "hooks", "behaviours"] as const)(
      "is the current place while the %s screen of Settings is open",
      (target) => {
        renderSidebar(target);
        expect(screen.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");
        expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
      },
    );

    it("is not the current place on a core-loop screen", () => {
      renderSidebar("tasks");
      expect(screen.getByRole("button", { name: "Settings" })).not.toHaveAttribute("aria-current");
    });
  });

  describe("pending authorizations badge", () => {
    it("shows nothing while no request is pending", () => {
      renderSidebar();
      expect(screen.queryByRole("img")).toBeNull();
      expect(screen.getByRole("button", { name: "Settings" })).toBeInTheDocument();
      cleanup();
      renderSidebar("agents", vi.fn(), 0);
      expect(screen.getByRole("button", { name: "Settings" })).not.toHaveTextContent(/\d/);
    });

    it("counts the pending requests on the Settings gear, with a name that says what it counts", () => {
      renderSidebar("agents", vi.fn(), 2);
      const gear = screen.getByRole("button", { name: "Settings 2 pending authorization requests" });
      expect(gear).toHaveTextContent("2");
    });

    it("says request in the singular for one", () => {
      renderSidebar("agents", vi.fn(), 1);
      expect(screen.getByRole("button", { name: "Settings 1 pending authorization request" })).toBeInTheDocument();
    });

    it("stays on the gear while another screen is open", () => {
      renderSidebar("processes", vi.fn(), 3);
      expect(screen.getByRole("button", { name: "Settings 3 pending authorization requests" })).toBeInTheDocument();
    });
  });

  it("keeps Settings and Send feedback above the divider, with WORKSPACE and the account below it", () => {
    render(
      <Sidebar
        core={READY}
        screen="agents"
        onNavigate={vi.fn()}
        onSendFeedback={vi.fn()}
        onSwitchWorkspace={vi.fn()}
        accountName="Tester"
      />,
    );
    const settings = screen.getByRole("button", { name: "Settings" });
    const feedback = screen.getByRole("button", { name: "Send feedback" });
    const workspace = screen.getByText("WORKSPACE");
    const account = screen.getByText("Tester");
    const following = Node.DOCUMENT_POSITION_FOLLOWING;

    // Above the divider: the actions, in their own block, before the block that holds the workspace and the account.
    expect(settings.compareDocumentPosition(feedback) & following).toBeTruthy();
    expect(feedback.compareDocumentPosition(workspace) & following).toBeTruthy();
    expect(workspace.compareDocumentPosition(account) & following).toBeTruthy();
    const actions = settings.parentElement!;
    expect(actions).toBe(feedback.parentElement);
    expect(actions.contains(workspace)).toBe(false);
    expect(workspace.closest("div[class*='footerBase']")).not.toBeNull();
    expect(account.closest("div[class*='footerBase']")).not.toBeNull();
  });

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

    it("shows the beta participant's name, with its initial, when it is given", () => {
      render(<Sidebar core={READY} screen="agents" onNavigate={vi.fn()} accountName="Artur Daros" />);
      expect(within(trigger()).getByText("Artur Daros")).toBeInTheDocument();
      expect(within(trigger()).getByText("A")).toBeInTheDocument();
    });

    it("shows placeholders only: nothing of the design's sample account", () => {
      renderSidebar();
      expect(within(trigger()).getAllByText("—")).toHaveLength(3);
      expect(screen.queryByText("operator")).toBeNull();
      expect(screen.queryByText("local / admin")).toBeNull();
      expect(trigger()).toHaveAttribute("aria-expanded", "false");
      expect(items()).toEqual([]);
    });

    it("opens on click with Sign in and Manage account while no one is signed in, and closes on a second click", async () => {
      renderSidebar();
      await userEvent.click(trigger());

      expect(trigger()).toHaveAttribute("aria-expanded", "true");
      expect(screen.getByRole("group", { name: "Account" })).toBeInTheDocument();
      expect(items().map((item) => item.textContent)).toEqual(["Sign in", "Manage account"]);
      // Without the account (the sidebar alone) Sign in cannot run: it stays in place, inert, and nothing is "not available".
      expect(items()[0]).toHaveAttribute("aria-disabled", "true");
      expect(items()[1]).not.toHaveAttribute("aria-disabled");
      expect(screen.queryByTitle("Not available yet")).toBeNull();
      // An inert item does nothing, not even close the menu.
      await userEvent.click(items()[0]);
      expect(items()).toHaveLength(2);

      await userEvent.click(trigger());
      expect(items()).toEqual([]);
    });

    it("opens Settings from Manage account and closes", async () => {
      const onNavigate = renderSidebar();
      await userEvent.click(trigger());

      await userEvent.click(items()[1]);
      expect(onNavigate).toHaveBeenCalledExactlyOnceWith("settings");
      expect(items()).toEqual([]);
    });

    it("stays open when its own padding is clicked", async () => {
      renderSidebar();
      await userEvent.click(trigger());

      await userEvent.click(screen.getByRole("group", { name: "Account" }));

      expect(items()).toHaveLength(2);
    });

    it("closes on a click outside of it", async () => {
      renderSidebar();
      await userEvent.click(trigger());
      expect(items()).toHaveLength(2);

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
      expect(items()).toHaveLength(2);
      await userEvent.tab();
      expect(items()[0]).toHaveFocus();
    });

    it("closes when the focus leaves it", async () => {
      renderSidebar();
      await userEvent.click(trigger());
      items()[1].focus();

      await userEvent.tab();
      expect(items()).toEqual([]);
    });
  });
});
