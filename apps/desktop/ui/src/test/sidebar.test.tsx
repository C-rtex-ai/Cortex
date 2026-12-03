import { fireEvent, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState, type ComponentProps } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

import type { CoreStatusDto } from "../api/types";
import { OPEN_GROUPS_KEY, Sidebar } from "../components/Sidebar";
import type { PageId } from "../navigation";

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
const header = (name: string) => nav().getByRole("button", { name: new RegExp(`^${name}`) });
const pagesOf = (name: string) => within(nav().getByRole("group", { name: `${name} pages` }));
const names = (buttons: HTMLElement[]) => buttons.map((button) => button.textContent);

const GROUPS = ["Workspace", "Chats", "Activity", "Control", "Extensions", "Settings"];
const WIDE = window.innerWidth;

afterEach(() => {
  window.innerWidth = WIDE;
});

describe("Sidebar groups", () => {
  it("lists the six groups in order, Settings last, and nothing of the design's sample sections", () => {
    renderSidebar();
    const headers = [...document.querySelectorAll("[data-group] > button")];
    expect(headers.map((item) => item.querySelector("span")?.textContent)).toEqual(GROUPS);
    for (const label of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS", "Configuration"]) {
      expect(screen.queryByText(label)).toBeNull();
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
  });

  it.each([
    ["workspace/agents", "Workspace", ["Agents", "CLI usage", "Tasks", "Projects"]],
    ["activity/events", "Activity", ["Processes", "Events"]],
    ["control/approvals", "Control", ["Approvals", "Permissions"]],
    ["extensions/hooks", "Extensions", ["MCP", "Skills", "Hooks", "Behaviours", "Ponytail", "Browser"]],
    ["settings/general", "Settings", ["General", "Runtimes", "Models", "Account", "Apps"]],
  ] as const)("on %s opens only that group, marks it and the page, and lists its pages in order", (page, group, pages) => {
    renderSidebar({ page });
    expect(names(pagesOf(group).getAllByRole("button"))).toEqual(pages);
    expect(nav().getAllByRole("group", { name: /pages$/ })).toHaveLength(1);
    expect(header(group)).toHaveAttribute("aria-expanded", "true");
    expect(header(group)).toHaveAttribute("aria-current", "true");
    expect(document.querySelectorAll('[aria-current="page"]')).toHaveLength(1);
    expect(document.querySelector('[aria-current="page"]')).toHaveAttribute("data-tour", page);
    for (const other of GROUPS.filter((name) => name !== group)) expect(header(other)).not.toHaveAttribute("aria-current");
  });

  it("opens and closes a group without going anywhere, and keeps what was left open", async () => {
    const { onNavigate, unmount } = renderSidebar();

    await userEvent.click(header("Control"));
    expect(header("Control")).toHaveAttribute("aria-expanded", "true");
    expect(header("Control")).toHaveAttribute("aria-controls", nav().getByRole("group", { name: "Control pages" }).id);
    // Opening one group does not close another: nothing under the pointer jumps away.
    expect(header("Workspace")).toHaveAttribute("aria-expanded", "true");
    await userEvent.click(header("Workspace"));
    expect(nav().queryByRole("group", { name: "Workspace pages" })).toBeNull();
    // Closed, the group of the page on screen still says it holds it.
    expect(header("Workspace")).toHaveAttribute("aria-current", "true");
    expect(onNavigate).not.toHaveBeenCalled();
    expect(localStorage.getItem(OPEN_GROUPS_KEY)).toBe("control");

    unmount();
    renderSidebar({ page: "chats/main" });
    expect(header("Control")).toHaveAttribute("aria-expanded", "true");
    expect(header("Workspace")).toHaveAttribute("aria-expanded", "false");
  });

  it("opens the group of a page reached from elsewhere", () => {
    const { rerender } = renderSidebar();
    rerender(<Sidebar core={READY} page="settings/runtimes" onNavigate={vi.fn()} />);
    expect(pagesOf("Settings").getByRole("button", { name: "Runtimes" })).toHaveAttribute("aria-current", "page");
  });

  it("opens a page with one click, and the group of one page is that page", async () => {
    const { onNavigate } = renderSidebar();
    await userEvent.click(pagesOf("Workspace").getByRole("button", { name: "Tasks" }));
    expect(onNavigate).toHaveBeenLastCalledWith("workspace/tasks");

    expect(header("Chats")).not.toHaveAttribute("aria-expanded");
    await userEvent.click(header("Chats"));
    expect(onNavigate).toHaveBeenLastCalledWith("chats/main");
  });

  it("ignores kept groups it does not know", () => {
    localStorage.setItem(OPEN_GROUPS_KEY, "somewhere,constructor,control");
    renderSidebar();
    expect(nav().getAllByRole("group", { name: /pages$/ })).toHaveLength(2);
  });

  it("gives every group an icon and anchors the tour on groups and pages", () => {
    renderSidebar({ page: "settings/general" });
    for (const name of GROUPS) {
      expect(header(name).querySelector("svg path")).toHaveAttribute("d");
      expect(header(name)).toHaveAttribute("data-tour", `area-${name.toLowerCase()}`);
    }
    expect(pagesOf("Settings").getByRole("button", { name: "Runtimes" })).toHaveAttribute("data-tour", "settings/runtimes");
  });

  describe("badges", () => {
    it("show nothing while nothing waits", () => {
      renderSidebar();
      expect(screen.queryByRole("img")).toBeNull();
      expect(header("Control")).not.toHaveTextContent(/\d/);
      expect(header("Extensions")).not.toHaveTextContent(/\d/);
    });

    it("count on a closed group, from any page", () => {
      renderSidebar({ page: "activity/processes", pendingApprovals: 3, pendingAuthorizations: 2 });
      expect(nav().getByRole("button", { name: "Control 3 pending approval requests" })).toHaveTextContent("3");
      expect(nav().getByRole("button", { name: "Extensions 2 pending authorization requests" })).toHaveTextContent("2");
      expect(header("Settings")).not.toHaveTextContent(/\d/);
    });

    it("move to the page once its group is open, so each count shows once", async () => {
      renderSidebar({ pendingApprovals: 3 });
      await userEvent.click(header("Control"));
      expect(nav().getByRole("button", { name: "Approvals 3 pending approval requests" })).toBeInTheDocument();
      expect(screen.getAllByRole("img")).toHaveLength(1);
      expect(header("Control")).not.toHaveTextContent(/\d/);
    });

    it("say request in the singular for one", () => {
      renderSidebar({ pendingApprovals: 1, pendingAuthorizations: 1 });
      expect(screen.getByRole("img", { name: "1 pending approval request" })).toBeInTheDocument();
      expect(screen.getByRole("img", { name: "1 pending authorization request" })).toBeInTheDocument();
    });
  });
});

describe("Sidebar keyboard", () => {
  it("walks groups and pages with the arrows, opening and closing groups", async () => {
    const { onNavigate } = renderSidebar();
    header("Workspace").focus();

    await userEvent.keyboard("{ArrowDown}");
    expect(pagesOf("Workspace").getByRole("button", { name: "Agents" })).toHaveFocus();
    await userEvent.keyboard("{ArrowLeft}");
    expect(header("Workspace")).toHaveFocus();
    await userEvent.keyboard("{ArrowLeft}");
    expect(header("Workspace")).toHaveAttribute("aria-expanded", "false");
    await userEvent.keyboard("{ArrowDown}");
    expect(header("Chats")).toHaveFocus();
    await userEvent.keyboard("{ArrowUp}{ArrowRight}");
    expect(header("Workspace")).toHaveAttribute("aria-expanded", "true");
    await userEvent.keyboard("{ArrowRight}");
    expect(pagesOf("Workspace").getByRole("button", { name: "Agents" })).toHaveFocus();
    await userEvent.keyboard("{End}");
    expect(header("Settings")).toHaveFocus();
    await userEvent.keyboard("{Home}");
    expect(header("Workspace")).toHaveFocus();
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
  const trigger = () => nav().getByRole("button", { name: "Collapse sidebar" });

  it("opens a group's pages beside its icon, and goes to the one picked", async () => {
    const onNavigate = vi.fn();
    render(<Collapsible onNavigate={onNavigate} />);
    await userEvent.click(trigger());

    expect(nav().queryByRole("group", { name: /pages$/ })).toBeNull();
    expect(header("Extensions")).toHaveAttribute("title", "Extensions");
    await userEvent.click(header("Extensions"));
    expect(names(pagesOf("Extensions").getAllByRole("button"))).toEqual(["MCP", "Skills", "Hooks", "Behaviours", "Ponytail", "Browser"]);
    expect(pagesOf("Extensions").getByRole("button", { name: "MCP" })).toHaveFocus();

    await userEvent.click(pagesOf("Extensions").getByRole("button", { name: "Hooks" }));
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("extensions/hooks");
    expect(nav().queryByRole("group", { name: /pages$/ })).toBeNull();
  });

  it("puts the focus on the current page of the menu, wherever it is in the list", async () => {
    renderSidebar({ page: "workspace/tasks", collapsed: true });
    await userEvent.click(header("Workspace"));
    expect(pagesOf("Workspace").getByRole("button", { name: "Tasks" })).toHaveFocus();
  });

  it("closes on Escape, on a click outside and when the focus leaves", async () => {
    render(<Collapsible />);
    await userEvent.click(trigger());

    await userEvent.click(header("Workspace"));
    expect(pagesOf("Workspace").getByRole("button", { name: "Agents" })).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    expect(nav().queryByRole("group", { name: /pages$/ })).toBeNull();
    expect(header("Workspace")).toHaveFocus();

    await userEvent.keyboard("{ArrowRight}");
    expect(header("Workspace")).toHaveAttribute("aria-expanded", "true");
    await userEvent.click(document.body);
    expect(nav().queryByRole("group", { name: /pages$/ })).toBeNull();

    await userEvent.click(header("Workspace"));
    pagesOf("Workspace").getByRole("button", { name: "Projects" }).focus();
    await userEvent.tab();
    expect(header("Chats")).toHaveFocus();
    expect(nav().queryByRole("group", { name: /pages$/ })).toBeNull();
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

    expect(header("Settings").compareDocumentPosition(feedback) & following).toBeTruthy();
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
