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
import { FakeCore, errorDto, makeAgent, makeApproval, makeSetupItem } from "./fakeCore";
import { inConsole, openChat, openPage, renderApp } from "./renderApp";

const AREA_LABELS = ["Workspace", "Extensions", "Settings"];
const primary = () => within(screen.getByRole("navigation", { name: "Primary" }));
/** A section of the sidebar (WIT-61): its pages, always in sight. */
const section = (area: string) => within(primary().getByRole("group", { name: area }));
const settingsSections = () => within(screen.getByRole("navigation", { name: "Settings sections" }));
const title = () => screen.getByRole("heading", { level: 1 });

/** Every page of the window, as a person reaches it. */
const ALL_PAGES = Object.keys(PAGE_LABELS) as PageId[];

describe("The navigation contract (ADR 0044, ADR 0054)", () => {
  it("puts each of the fourteen pages in exactly one of the three areas", () => {
    expect(AREAS.map((area) => area.label)).toEqual(AREA_LABELS);
    const listed = AREAS.flatMap((area) => [...area.pages]);
    expect([...listed].sort()).toEqual([...ALL_PAGES].sort());
    expect(new Set(listed).size).toBe(14);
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
    expect(pageOf("control/approvals")).toBe("control/approvals");
    // The pages that went (WIT-61) land where their content is now.
    expect(pageOf("processes")).toBe("workspace/agents");
    expect(pageOf("mcp")).toBe("settings/runtimes");
  });

  it("reads back only a route it wrote: another version, an unknown page or garbage is ignored", () => {
    expect(parseRoute(storedRoute("extensions/hooks"))).toBe("extensions/hooks");
    for (const stored of [null, "", "extensions/hooks", "v0:extensions/hooks", "v1:", "v1:context", "v1:constructor", "v1:workspace/../x"]) {
      expect(parseRoute(stored)).toBeNull();
    }
  });
});

describe("Navigation", () => {
  it("holds every page in one sidebar, in two sections, with Settings at its foot", async () => {
    await renderApp(new FakeCore());

    for (const area of AREAS.filter((spec) => spec.id !== "settings")) {
      const pages = section(area.label)
        .getAllByRole("button")
        .map((button) => button.getAttribute("data-tour"));
      expect(pages).toEqual([...area.pages]);
    }
    expect(primary().getByRole("button", { name: "Settings" })).toBeInTheDocument();
    // What went in the redesign stays out.
    for (const gone of ["Approvals", "Permissions", "Events", "Processes", "Runtimes", "Apps", "MCP", "Browser", "Ponytail"]) {
      expect(primary().queryByRole("button", { name: gone })).toBeNull();
    }
    expect(screen.getAllByRole("navigation")).toHaveLength(1);
  });

  it("opens on Agents and says where the person is", async () => {
    await renderApp(new FakeCore());
    expect(section("Workspace").getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
    expect(title()).toHaveTextContent("Agents");
  });

  it.each(ALL_PAGES.map((page) => [PAGE_LABELS[page], page] as const))(
    "reaches %s in one place, marked as the current page",
    async (label, page) => {
      const { user } = await renderApp(new FakeCore());
      await openPage(user, label);

      expect(await screen.findByRole("heading", { level: 1, name: label })).toBeInTheDocument();
      if (areaOf(page) === "settings") {
        // Settings opens over the page as its own window, which marks the section.
        expect(settingsSections().getByRole("button", { name: new RegExp(`^${label}`) })).toHaveAttribute("aria-current", "page");
        return;
      }
      const marked = primary()
        .getAllByRole("button")
        .filter((button) => button.getAttribute("aria-current") === "page");
      expect(marked.map((button) => button.getAttribute("data-tour"))).toEqual([page]);
    },
  );

  it("reaches a page in one click, and moves the focus to the page's title", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Hooks");
    await user.click(section("Workspace").getByRole("button", { name: "Tasks" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Tasks" })).toHaveFocus();

    await user.click(section("Extensions").getByRole("button", { name: "Hooks" }));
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
    expect(settingsSections().getByRole("button", { name: /^Runtimes/ })).toHaveAttribute("aria-current", "page");
  });

  it("counts what waits for the person on Control, and opening it decides nothing", async () => {
    const core = new FakeCore();
    core.approvals.push(makeApproval({ state: "pending" }), makeApproval({ state: "pending" }));
    const { user } = await renderApp(core);

    expect(await primary().findByRole("button", { name: "Control 2 pending approval requests" })).toBeInTheDocument();
    await openPage(user, "Control");
    await openPage(user, "Agents");
    expect(core.callsTo("decideApproval")).toEqual([]);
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
    expect(settingsSections().getByRole("button", { name: /^Runtimes/ })).toHaveAttribute("aria-current", "page");
  });

  it("opens the Agents, whose cards show their processes, from a start refused for too many running agents", async () => {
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

    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(section("Workspace").getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
  });
});
