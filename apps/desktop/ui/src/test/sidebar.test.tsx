import { cleanup, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import type { CoreStatusDto } from "../api/types";
import { Sidebar } from "../components/Sidebar";
import type { AreaId, PageId } from "../navigation";

const READY: CoreStatusDto = {
  version: "0.1.0",
  phase: "READY",
  startup_error: null,
  data_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex",
  data_dir_display: "~\\AppData\\Local\\Cortex",
  mcp: null,
};

function renderSidebar(
  page: PageId = "workspace/agents",
  { onOpenArea = vi.fn(), onNavigate = vi.fn(), pendingAuthorizations = 0, pendingApprovals = 0 } = {},
) {
  render(
    <Sidebar
      core={READY}
      page={page}
      onOpenArea={onOpenArea}
      onNavigate={onNavigate}
      pendingAuthorizations={pendingAuthorizations}
      pendingApprovals={pendingApprovals}
    />,
  );
  return { onOpenArea, onNavigate };
}

const MAIN = ["Workspace", "Activity", "Control", "Extensions"] as const;
const AREA_IDS: Record<(typeof MAIN)[number] | "Settings", AreaId> = {
  Workspace: "workspace",
  Activity: "activity",
  Control: "control",
  Extensions: "extensions",
  Settings: "settings",
};
/** A page of each area, to open the sidebar on. */
const A_PAGE: Record<AreaId, PageId> = {
  workspace: "workspace/projects",
  activity: "activity/processes",
  control: "control/permissions",
  extensions: "extensions/skills",
  settings: "settings/runtimes",
};

describe("Sidebar", () => {
  it("lists the four areas of the main list, in order, with no group headers, and Settings in the footer", () => {
    renderSidebar();
    const nav = within(screen.getByRole("navigation", { name: "Primary" }));
    const items = nav.getAllByRole("button").filter((button) => MAIN.includes(button.textContent as never));
    expect(items.map((item) => item.textContent)).toEqual([...MAIN]);
    for (const label of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS", "Configuration"]) {
      expect(screen.queryByText(label)).toBeNull();
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Settings" }).closest("div[class*='footer']")).not.toBeNull();
  });

  it.each(["Agents", "Tasks", "Approvals", "Processes", "Runtimes", "Apps", "MCP", "Skills", "Hooks", "Behaviours", "Projects", "Context", "Resources", "Events", "Tools"])(
    "does not list %s: it is a page inside an area, or it was never available",
    (name) => {
      renderSidebar();
      expect(screen.queryByRole("button", { name })).toBeNull();
    },
  );

  it.each([...MAIN, "Settings"] as const)("opens %s and marks it as the current area while one of its pages is open", async (name) => {
    const area = AREA_IDS[name];
    const { onOpenArea } = renderSidebar("workspace/agents");
    const item = screen.getByRole("button", { name });
    expect(item).toBeEnabled();
    if (name !== "Workspace") expect(item).not.toHaveAttribute("aria-current");

    await userEvent.click(item);
    expect(onOpenArea).toHaveBeenCalledExactlyOnceWith(area);

    cleanup();
    renderSidebar(A_PAGE[area]);
    expect(screen.getByRole("button", { name })).toHaveAttribute("aria-current", "page");
    for (const other of [...MAIN, "Settings"].filter((label) => label !== name)) {
      expect(screen.getByRole("button", { name: other })).not.toHaveAttribute("aria-current");
    }
  });

  it("gives every area an icon, and its name as a tooltip for the narrow rail", () => {
    renderSidebar();
    for (const name of MAIN) {
      const item = screen.getByRole("button", { name });
      expect(item.querySelector("svg path")).toHaveAttribute("d");
      expect(item).toHaveAttribute("title", name);
      expect(item).toHaveAttribute("data-tour", `area-${AREA_IDS[name]}`);
    }
  });

  describe("badges", () => {
    it("show nothing while nothing waits", () => {
      renderSidebar();
      expect(screen.queryByRole("img")).toBeNull();
      expect(screen.getByRole("button", { name: "Control" })).not.toHaveTextContent(/\d/);
      expect(screen.getByRole("button", { name: "Extensions" })).not.toHaveTextContent(/\d/);
    });

    it("count the permission requests on Control and the authorization requests on Extensions, from any page", () => {
      renderSidebar("activity/processes", { pendingApprovals: 3, pendingAuthorizations: 2 });
      expect(screen.getByRole("button", { name: "Control 3 pending approval requests" })).toHaveTextContent("3");
      expect(screen.getByRole("button", { name: "Extensions 2 pending authorization requests" })).toHaveTextContent("2");
      expect(screen.getByRole("button", { name: "Settings" })).not.toHaveTextContent(/\d/);
    });

    it("say request in the singular for one", () => {
      renderSidebar("workspace/agents", { pendingApprovals: 1, pendingAuthorizations: 1 });
      expect(screen.getByRole("img", { name: "1 pending approval request" })).toBeInTheDocument();
      expect(screen.getByRole("img", { name: "1 pending authorization request" })).toBeInTheDocument();
    });
  });

  it("keeps Settings and Send feedback above the divider, with WORKSPACE and the account below it", () => {
    render(
      <Sidebar
        core={READY}
        page="workspace/agents"
        onOpenArea={vi.fn()}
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
    render(<Sidebar core={{ ...READY, phase: null }} page="workspace/agents" onOpenArea={vi.fn()} onNavigate={vi.fn()} />);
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
          page="workspace/agents"
          onOpenArea={vi.fn()}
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
      render(
        <Sidebar core={READY} page="workspace/agents" onOpenArea={vi.fn()} onNavigate={vi.fn()} accountName="Artur Daros" />,
      );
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

    it("opens Settings › Account from Manage account and closes", async () => {
      const { onNavigate } = renderSidebar();
      await userEvent.click(trigger());

      await userEvent.click(items()[1]);
      expect(onNavigate).toHaveBeenCalledExactlyOnceWith("settings/account");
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
