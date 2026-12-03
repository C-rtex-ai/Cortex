import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import {
  AREAS,
  HOME,
  LEGACY_SCREEN,
  PAGE_LABELS,
  ROUTE_KEY,
  areaOf,
  pageOf,
  parseRoute,
  storedRoute,
  type PageId,
  type Screen,
} from "../navigation";
import { FakeCore, errorDto, makeAgent, makeApproval, makePending, makeSetupItem } from "./fakeCore";
import { inConsole, openChat, openPage, renderApp } from "./renderApp";

const AREA_LABELS = ["Workspace", "Chats", "Activity", "Control", "Extensions", "Settings"];
const primary = () => within(screen.getByRole("navigation", { name: "Primary" }));
const pagesOf = (area: string) => within(screen.getByRole("group", { name: `${area} pages` }));
const title = () => screen.getByRole("heading", { level: 1 });

/** Every page of the window, as a person reaches it. */
const ALL_PAGES = Object.keys(PAGE_LABELS) as PageId[];

describe("The navigation contract (ADR 0044, ADR 0054)", () => {
  it("puts each of the twenty pages in exactly one of the six areas", () => {
    expect(AREAS.map((area) => area.label)).toEqual(AREA_LABELS);
    const listed = AREAS.flatMap((area) => [...area.pages]);
    expect([...listed].sort()).toEqual([...ALL_PAGES].sort());
    expect(new Set(listed).size).toBe(20);
    for (const area of AREAS) {
      for (const page of area.pages) expect(areaOf(page)).toBe(area.id);
    }
  });

  it("sends every old screen id to a real page, so no caller is left without a destination", () => {
    const screens: Screen[] = [
      "agents", "tasks", "approvals", "processes", "runtimes", "apps",
      "mcp", "skills", "hooks", "behaviours", "projects", "settings",
    ];
    expect(Object.keys(LEGACY_SCREEN).sort()).toEqual([...screens].sort());
    for (const screenId of screens) expect(ALL_PAGES).toContain(pageOf(screenId));
    expect(pageOf("settings")).toBe("settings/general");
    expect(pageOf("runtimes")).toBe("settings/runtimes");
    expect(pageOf("control/permissions")).toBe("control/permissions");
  });

  it("reads back only a route it wrote: another version, an unknown page or garbage is ignored", () => {
    expect(parseRoute(storedRoute("extensions/hooks"))).toBe("extensions/hooks");
    for (const stored of [null, "", "extensions/hooks", "v0:extensions/hooks", "v1:", "v1:context", "v1:constructor", "v1:workspace/../x"]) {
      expect(parseRoute(stored)).toBeNull();
    }
  });
});

describe("Navigation", () => {
  it("holds the six groups in one sidebar, with no second one, and only the current group open", async () => {
    await renderApp(new FakeCore());

    const names = primary()
      .getAllByRole("button")
      // What is hidden from assistive technology (the "New" tag of Chats, WIT-48) is no part of the name.
      .map((button) =>
        [...button.childNodes]
          .filter((node) => !(node instanceof Element && node.getAttribute("aria-hidden") === "true"))
          .map((node) => node.textContent ?? "")
          .join("")
          .trim(),
      )
      .filter((text) => AREA_LABELS.includes(text));
    expect(names).toEqual(AREA_LABELS);
    // The pages of a closed group are out of sight, and what was never real stays out.
    for (const gone of ["Approvals", "Processes", "Runtimes", "Apps", "MCP", "Skills", "Configuration", "Context", "Resources", "Tools"]) {
      expect(primary().queryByRole("button", { name: gone })).toBeNull();
    }
    expect(primary().getAllByRole("group", { name: /pages$/ })).toHaveLength(1);
    expect(screen.getAllByRole("navigation")).toHaveLength(1);
  });

  it("opens and closes a group without leaving the page, and keeps the open groups across a start", async () => {
    const { user, unmount } = await renderApp(new FakeCore());
    const extensions = () => primary().getByRole("button", { name: "Extensions" });

    await user.click(extensions());
    expect(extensions()).toHaveAttribute("aria-expanded", "true");
    expect(pagesOf("Extensions").getByRole("button", { name: "Hooks" })).toBeInTheDocument();
    // Looking inside a group goes nowhere, and the group of the page stays open beside it.
    expect(title()).toHaveTextContent("Agents");
    expect(pagesOf("Workspace").getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
    unmount();
    sessionStorage.clear();

    const again = await renderApp(new FakeCore());
    expect(extensions()).toHaveAttribute("aria-expanded", "true");
    await again.user.click(extensions());
    expect(primary().queryByRole("group", { name: "Extensions pages" })).toBeNull();
    expect(localStorage.getItem("cortex.nav.groups")).toBe("workspace");
  });

  it("opens on Workspace › Agents and says where the person is", async () => {
    await renderApp(new FakeCore());
    expect(primary().getByRole("button", { name: "Workspace" })).toHaveAttribute("aria-current", "true");
    expect(pagesOf("Workspace").getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
    expect(title()).toHaveTextContent("Agents");
  });

  it.each(ALL_PAGES.map((page) => [PAGE_LABELS[page], page] as const))(
    "reaches %s in its area, marked as the current area and page",
    async (label, page) => {
      const { user } = await renderApp(new FakeCore());
      await openPage(user, label);

      expect(await screen.findByRole("heading", { level: 1, name: label })).toBeInTheDocument();
      const area = AREAS.find((spec) => spec.id === areaOf(page))!;
      expect(primary().getByRole("button", { name: new RegExp(`^${area.label}`) })).toHaveAttribute(
        "aria-current",
        area.pages.length > 1 ? "true" : "page",
      );
      // The header says where the person is: the group, then the title (a group of one page says it once).
      expect(within(screen.getByRole("banner")).queryByText(area.label, { selector: "span" }) !== null).toBe(
        area.pages.length > 1,
      );
      for (const other of AREA_LABELS.filter((name) => name !== area.label)) {
        expect(primary().getByRole("button", { name: new RegExp(`^${other}`) })).not.toHaveAttribute("aria-current");
      }
      if (area.pages.length > 1) {
        expect(pagesOf(area.label).getByRole("button", { name: new RegExp(`^${label}`) })).toHaveAttribute("aria-current", "page");
      } else {
        expect(screen.queryByRole("group", { name: `${area.label} pages` })).toBeNull();
        expect(primary().getByRole("button", { name: new RegExp(`^${area.label}`) })).not.toHaveAttribute("aria-expanded");
      }
    },
  );

  it("reaches a page of an open group in one click, and moves the focus to the page's title", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Hooks");
    await user.click(pagesOf("Workspace").getByRole("button", { name: "Tasks" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Tasks" })).toHaveFocus();

    await user.click(pagesOf("Extensions").getByRole("button", { name: "Hooks" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Hooks" })).toHaveFocus();
  });

  it("keeps the page across a reload of the window", async () => {
    const { user, unmount } = await renderApp(new FakeCore());
    await openPage(user, "Behaviours");
    expect(sessionStorage.getItem(ROUTE_KEY)).toBe("v1:extensions/behaviours");
    unmount();

    render(<App client={new FakeCore()} />);
    expect(await screen.findByRole("heading", { level: 1, name: "Behaviours" })).toBeInTheDocument();
  });

  it("opens the Agents when the remembered route is not one it knows", async () => {
    sessionStorage.setItem(ROUTE_KEY, "v9:somewhere/else");
    await renderApp(new FakeCore());
    expect(title()).toHaveTextContent("Agents");
    expect(HOME).toBe("workspace/agents");
  });

  it("still opens on Runtimes at the first launch, over a remembered page", async () => {
    sessionStorage.setItem(ROUTE_KEY, storedRoute("extensions/skills"));
    const first = new FakeCore();
    first.setup = { first_run: true, installing: false, runtimes: [makeSetupItem({ runtime_id: "claude-code" })] };
    render(<App client={first} />);
    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(primary().getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "true");
    expect(pagesOf("Settings").getByRole("button", { name: "Runtimes" })).toHaveAttribute("aria-current", "page");
  });

  it("counts what waits for the person on Control and Extensions, and opening them decides nothing", async () => {
    const core = new FakeCore();
    core.approvals.push(makeApproval({ state: "pending" }), makeApproval({ state: "pending" }));
    core.pending = [makePending()];
    const { user } = await renderApp(core);

    expect(await primary().findByRole("button", { name: "Control 2 pending approval requests" })).toBeInTheDocument();
    expect(primary().getByRole("button", { name: "Extensions 1 pending authorization request" })).toBeInTheDocument();

    await openPage(user, "Approvals");
    await openPage(user, "Permissions");
    await openPage(user, "MCP");
    await openPage(user, "Agents");
    expect(core.callsTo("decideApproval")).toEqual([]);
    expect(core.callsTo("decideAuthorization")).toEqual([]);
    // An open group leaves the count on its page; closed, it counts for it again.
    expect(primary().getByRole("button", { name: "Approvals 2 pending approval requests" })).toBeInTheDocument();
    await user.click(primary().getByRole("button", { name: "Control" }));
    expect(primary().getByRole("button", { name: "Control 2 pending approval requests" })).toBeInTheDocument();
  });

  it("has no console panel beside the pages: Chats took its place (WIT-47)", async () => {
    await renderApp(new FakeCore());
    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.queryByRole("button", { name: /console/i })).toBeNull();
  });
});

describe("One-click fixes in an error", () => {
  it("opens Settings › Runtimes from a failed start that needs an agent CLI", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    core.startAgent = async () => {
      throw errorDto("runtime.not_installed", "Claude Code (claude.exe) was not found in PATH", {
        category: "integration",
        remediation: "Set `runtimes.claude-code.executable` in config.json",
      });
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("The agent CLI is not installed.");
    await user.click(within(notice).getByRole("button", { name: "Set up agent CLIs" }));

    expect(await screen.findByRole("heading", { name: "Runtimes" })).toBeInTheDocument();
    expect(pagesOf("Settings").getByRole("button", { name: "Runtimes" })).toHaveAttribute("aria-current", "page");
  });

  it("opens Activity › Processes from a start refused for too many running agents", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    core.startAgent = async () => {
      throw errorDto("resource.limit_reached", "6 of 6 process slots are in use", {
        remediation: "Raise resources.max_active_processes in config.json.",
      });
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    const notice = await screen.findByRole("alert");
    await user.click(within(notice).getByRole("button", { name: "See what is running" }));

    expect(await screen.findByRole("heading", { name: "Processes" })).toBeInTheDocument();
    expect(primary().getByRole("button", { name: "Activity" })).toHaveAttribute("aria-current", "true");
  });
});
