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
import { inConsole, openPage, renderApp } from "./renderApp";

const AREA_LABELS = ["Workspace", "Activity", "Control", "Extensions", "Settings"];
const primary = () => within(screen.getByRole("navigation", { name: "Primary" }));
const pagesOf = (area: string) => within(screen.getByRole("navigation", { name: `${area} pages` }));
const title = () => screen.getByRole("heading", { level: 1 });

/** Every page of the window, as a person reaches it. */
const ALL_PAGES = Object.keys(PAGE_LABELS) as PageId[];

describe("The navigation contract (ADR 0044)", () => {
  it("puts each of the seventeen pages in exactly one of the five areas", () => {
    expect(AREAS.map((area) => area.label)).toEqual(AREA_LABELS);
    const listed = AREAS.flatMap((area) => [...area.pages]);
    expect([...listed].sort()).toEqual([...ALL_PAGES].sort());
    expect(new Set(listed).size).toBe(17);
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
  it("shows the five areas and nothing else as a destination of the main sidebar", async () => {
    await renderApp(new FakeCore());

    const names = primary()
      .getAllByRole("button")
      .map((button) => button.textContent ?? "")
      .filter((text) => AREA_LABELS.includes(text));
    expect(names).toEqual(AREA_LABELS);
    // The pages are inside their areas, and what was never real stays out.
    for (const gone of ["Agents", "Tasks", "Approvals", "Processes", "Runtimes", "Apps", "MCP", "Skills", "Projects", "Configuration", "Context", "Resources", "Events", "Tools"]) {
      expect(primary().queryByRole("button", { name: gone })).toBeNull();
    }
  });

  it("opens on Workspace › Agents and says where the person is", async () => {
    await renderApp(new FakeCore());
    expect(primary().getByRole("button", { name: "Workspace" })).toHaveAttribute("aria-current", "page");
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
      expect(primary().getByRole("button", { name: new RegExp(`^${area.label}`) })).toHaveAttribute("aria-current", "page");
      for (const other of AREA_LABELS.filter((name) => name !== area.label)) {
        expect(primary().getByRole("button", { name: new RegExp(`^${other}`) })).not.toHaveAttribute("aria-current");
      }
      if (area.pages.length > 1) {
        expect(pagesOf(area.label).getByRole("button", { name: new RegExp(`^${label}`) })).toHaveAttribute("aria-current", "page");
      } else {
        expect(screen.queryByRole("navigation", { name: `${area.label} pages` })).toBeNull();
      }
    },
  );

  it("comes back to the last page of an area, and moves the focus to the page's title", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Hooks");
    await openPage(user, "Tasks");
    expect(await screen.findByRole("heading", { level: 1, name: "Tasks" })).toHaveFocus();

    await user.click(primary().getByRole("button", { name: "Extensions" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Hooks" })).toHaveFocus();
    await user.click(primary().getByRole("button", { name: "Workspace" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Tasks" })).toBeInTheDocument();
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
    expect(primary().getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");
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
    expect(primary().getByRole("button", { name: "Control 2 pending approval requests" })).toBeInTheDocument();
  });

  it("starts with the Console closed in a window narrower than 1280 pixels", async () => {
    window.innerWidth = 1100;
    try {
      await renderApp(new FakeCore());
      expect(screen.queryByRole("complementary", { name: "Agent console" })).toBeNull();
      expect(screen.getByRole("button", { name: "Show console" })).toBeInTheDocument();
    } finally {
      window.innerWidth = 1280;
    }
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
    await user.click(screen.getByRole("group", { name: "alpha" }));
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
    await user.click(screen.getByRole("group", { name: "alpha" }));
    await user.click(inConsole("Start"));

    const notice = await screen.findByRole("alert");
    await user.click(within(notice).getByRole("button", { name: "See what is running" }));

    expect(await screen.findByRole("heading", { name: "Processes" })).toBeInTheDocument();
    expect(primary().getByRole("button", { name: "Activity" })).toHaveAttribute("aria-current", "page");
  });
});
