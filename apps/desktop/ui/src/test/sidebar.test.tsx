import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState, type ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { CoreStatusDto } from "../api/types";
import { Sidebar } from "../components/Sidebar";
import { AREAS, type PageId } from "../navigation";

const READY: CoreStatusDto = {
  version: "0.1.0",
  phase: "READY",
  startup_error: null,
  data_dir: "C:\\Users\\tester\\AppData\\Local\\Cortex",
  data_dir_display: "~\\AppData\\Local\\Cortex",
  mcp: null,
};

type Props = Partial<ComponentProps<typeof Sidebar>>;

function renderSidebar({ page = "workspace/agents", onNavigate = vi.fn(), ...props }: Props = {}) {
  const view = render(<Sidebar core={READY} page={page} onNavigate={onNavigate} {...props} />);
  return { onNavigate, ...view };
}

/** The sidebar with the Shell's part: it keeps whether the sidebar is collapsed. */
function Collapsible({ onNavigate = () => {} }: { onNavigate?: (page: PageId) => void }) {
  const [collapsed, setCollapsed] = useState(false);
  return (
    <Sidebar
      core={READY}
      page="workspace/agents"
      onNavigate={onNavigate}
      collapsed={collapsed}
      onToggleCollapsed={() => setCollapsed((held) => !held)}
    />
  );
}

const nav = () => within(screen.getByRole("navigation", { name: "Primary" }));
const section = (name: string) => within(nav().getByRole("group", { name }));
const item = (name: string) => nav().getByRole("button", { name: new RegExp(`^${name}`) });

const WIDE = window.innerWidth;

afterEach(() => {
  window.innerWidth = WIDE;
});

describe("Sidebar pages (WIT-61)", () => {
  it("lists every page in two sections, Settings at the foot, and nothing of the design's sample sections", () => {
    renderSidebar();
    for (const area of AREAS.filter((spec) => spec.id !== "settings")) {
      expect(section(area.label).getAllByRole("button").map((button) => button.getAttribute("data-tour"))).toEqual([
        ...area.pages,
      ]);
    }
    expect(item("Settings")).toHaveAttribute("data-tour", "area-settings");
    for (const label of ["CORE", "SYSTEM", "GLOBALS", "Configuration"]) {
      expect(screen.queryByText(label)).toBeNull();
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
  });

  it.each(["workspace/agents", "chats/main", "control/approvals", "extensions/hooks"] as const)(
    "marks %s and no other page",
    (page) => {
      renderSidebar({ page });
      const marked = nav()
        .getAllByRole("button")
        .filter((button) => button.getAttribute("aria-current") === "page");
      expect(marked.map((button) => button.getAttribute("data-tour"))).toEqual([page]);
    },
  );

  it("opens a page with one click, and Settings on its General section", async () => {
    const onNavigate = vi.fn();
    renderSidebar({ onNavigate });
    await userEvent.click(item("Hooks"));
    await userEvent.click(item("Settings"));
    expect(onNavigate.mock.calls).toEqual([["extensions/hooks"], ["settings/general"]]);
  });

  it("gives every page an icon", () => {
    renderSidebar();
    for (const button of nav().getAllByRole("button").filter((button) => button.hasAttribute("data-nav-item"))) {
      expect(button.querySelector("svg")).not.toBeNull();
    }
  });

  describe("badges", () => {
    it("show nothing while nothing waits", () => {
      renderSidebar();
      expect(screen.queryByRole("img")).toBeNull();
      expect(item("Control")).not.toHaveTextContent(/\d/);
    });

    it("count on Control, from any page", () => {
      renderSidebar({ page: "extensions/skills", pendingApprovals: 3 });
      expect(nav().getByRole("button", { name: "Control 3 pending approval requests" })).toHaveTextContent("3");
    });

    it("say request in the singular for one", () => {
      renderSidebar({ pendingApprovals: 1 });
      expect(screen.getByRole("img", { name: "1 pending approval request" })).toBeInTheDocument();
    });
  });
});

describe("Sidebar keyboard", () => {
  it("walks the pages with the arrows, Home and End, going nowhere", async () => {
    const { onNavigate } = renderSidebar();
    item("Agents").focus();

    await userEvent.keyboard("{ArrowDown}");
    expect(item("Chats")).toHaveFocus();
    await userEvent.keyboard("{ArrowUp}");
    expect(item("Agents")).toHaveFocus();
    await userEvent.keyboard("{End}");
    expect(item("Behaviours")).toHaveFocus();
    await userEvent.keyboard("{Home}");
    expect(item("Agents")).toHaveFocus();
    expect(onNavigate).not.toHaveBeenCalled();
  });

  it("collapses and expands with Ctrl+B, but leaves it to fields and terminals", () => {
    render(
      <>
        <Collapsible />
        <input aria-label="field" />
        <div className="xterm">
          <span data-testid="screen" />
        </div>
      </>,
    );
    const toggle = (target: Element | Window = window) => fireEvent.keyDown(target, { key: "b", ctrlKey: true });
    const primary = screen.getByRole("navigation", { name: "Primary" });

    toggle(screen.getByRole("textbox", { name: "field" }));
    toggle(screen.getByTestId("screen"));
    expect(primary).not.toHaveAttribute("data-rail");
    toggle();
    expect(primary).toHaveAttribute("data-rail");
    toggle();
    expect(primary).not.toHaveAttribute("data-rail");
  });
});

describe("Sidebar rail", () => {
  it("shows only the icons, each page named by its tooltip", async () => {
    const onNavigate = vi.fn();
    render(<Collapsible onNavigate={onNavigate} />);
    await userEvent.click(nav().getByRole("button", { name: "Collapse sidebar" }));

    expect(screen.getByRole("navigation", { name: "Primary" })).toHaveAttribute("data-rail");
    expect(item("Hooks")).toHaveAttribute("title", "Hooks");
    await userEvent.click(item("Hooks"));
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("extensions/hooks");
  });

  it("is what a narrow window shows, whatever was chosen, with no button to widen it", () => {
    window.innerWidth = 899;
    renderSidebar({ onToggleCollapsed: vi.fn() });
    expect(screen.getByRole("navigation", { name: "Primary" })).toHaveAttribute("data-rail");
    expect(screen.queryByRole("button", { name: /sidebar$/ })).toBeNull();

    window.innerWidth = 900;
    fireEvent(window, new Event("resize"));
    expect(screen.getByRole("navigation", { name: "Primary" })).not.toHaveAttribute("data-rail");
    expect(screen.getByRole("button", { name: "Collapse sidebar" })).toBeInTheDocument();
  });
});

describe("Sidebar footer", () => {
  it("keeps the window's actions above the divider, with WORKSPACE and the account below it", () => {
    renderSidebar({ onSendFeedback: vi.fn(), onRestoreSnapshot: vi.fn(), onSwitchWorkspace: vi.fn(), accountName: "Tester" });
    const feedback = screen.getByRole("button", { name: "Send feedback" });
    const restore = screen.getByRole("button", { name: "Restore snapshot" });
    const workspace = screen.getByText("WORKSPACE");
    const account = screen.getByText("Tester");
    const following = Node.DOCUMENT_POSITION_FOLLOWING;

    expect(item("Settings").compareDocumentPosition(feedback) & following).toBeTruthy();
    expect(restore.compareDocumentPosition(workspace) & following).toBeTruthy();
    expect(workspace.compareDocumentPosition(account) & following).toBeTruthy();
    const actions = feedback.parentElement!;
    expect(actions).toBe(restore.parentElement);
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
    renderSidebar({ core: { ...READY, phase: null } });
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
      renderSidebar({ core: { ...READY, data_dir: null, data_dir_display: null } });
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
      renderSidebar({ accountName: "Artur Daros" });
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
