import { render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import { FakeCore, errorDto, makeAgent, makePending, makeSetupItem } from "./fakeCore";
import { openConfig, renderApp, inConsole } from "./renderApp";

const MAIN = ["Agents", "Tasks", "Approvals", "Processes", "Runtimes"];
const CONFIG = ["General", "MCP", "Skills", "Hooks", "Behaviours", "Projects"];

/** The destinations of a sidebar: its buttons that open a screen. */
function destinations(nav: HTMLElement, names: string[]): string[] {
  return within(nav)
    .getAllByRole("button")
    .map((button) => button.textContent ?? "")
    .filter((text) => names.includes(text));
}

describe("Navigation", () => {
  it("shows exactly the five core-loop sections in the main sidebar, and no Configuration sidebar", async () => {
    await renderApp(new FakeCore());

    const primary = screen.getByRole("navigation", { name: "Primary" });
    expect(destinations(primary, MAIN)).toEqual(MAIN);
    // Nothing else is a destination there: no group header, no placeholder, nothing from Settings.
    for (const gone of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS", "Context", "Resources", "Events", "Tools", "MCP", "Skills", "Hooks", "Behaviours", "Projects"]) {
      expect(within(primary).queryByText(gone)).toBeNull();
    }
    expect(screen.queryByRole("navigation", { name: "Configuration" })).toBeNull();
  });

  it("opens the Configuration sidebar from the gear, with exactly the six configuration sections", async () => {
    const { user } = await renderApp(new FakeCore());

    await user.click(screen.getByRole("button", { name: "Settings" }));

    const nav = screen.getByRole("navigation", { name: "Configuration" });
    expect(destinations(nav, CONFIG)).toEqual(CONFIG);
    expect(within(nav).getByRole("button", { name: "General" })).toHaveAttribute("aria-current", "page");
    expect(await screen.findByRole("heading", { name: "Settings" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");
  });

  // Session 04 added Projects to the Configuration sidebar: the cap of ten sections became eleven.
  it("keeps the whole application within eleven sections across both sidebars", async () => {
    const { user } = await renderApp(new FakeCore());
    const main = destinations(screen.getByRole("navigation", { name: "Primary" }), MAIN);
    await user.click(screen.getByRole("button", { name: "Settings" }));
    const config = destinations(screen.getByRole("navigation", { name: "Configuration" }), CONFIG);

    expect(main).toHaveLength(5);
    expect(config.length).toBeLessThanOrEqual(6);
    expect(main.length + config.length).toBeLessThanOrEqual(11);
  });

  it.each([
    ["General", "Settings"],
    ["MCP", "MCP"],
    ["Skills", "Skills"],
    ["Hooks", "Hooks"],
    ["Behaviours", "Behaviours"],
    ["Projects", "Projects"],
  ] as const)("reaches %s through Settings, with the Configuration sidebar beside it", async (section, heading) => {
    const { user } = await renderApp(new FakeCore());

    await openConfig(user, section);

    expect(await screen.findByRole("heading", { name: heading })).toBeInTheDocument();
    const nav = screen.getByRole("navigation", { name: "Configuration" });
    expect(within(nav).getByRole("button", { name: new RegExp(`^${section}`) })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Settings" })).toHaveAttribute("aria-current", "page");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
  });

  it("moves between configuration sections without leaving Settings, and back to the core loop", async () => {
    const { user } = await renderApp(new FakeCore());
    await openConfig(user, "Skills");
    await screen.findByRole("heading", { name: "Skills" });

    await user.click(within(screen.getByRole("navigation", { name: "Configuration" })).getByRole("button", { name: "Hooks" }));
    expect(await screen.findByRole("heading", { name: "Hooks" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Skills" })).toBeNull();

    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Tasks" }));
    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
    expect(screen.queryByRole("navigation", { name: "Configuration" })).toBeNull();
    expect(screen.getByRole("button", { name: "Settings" })).not.toHaveAttribute("aria-current");
  });

  it("keeps every core-loop screen reachable", async () => {
    const { user } = await renderApp(new FakeCore());
    for (const name of ["Tasks", "Approvals", "Processes", "Runtimes", "Agents"]) {
      await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name }));
      expect(await screen.findByRole("heading", { name })).toBeInTheDocument();
    }
  });

  it("keeps a waiting authorization request visible from every screen, on the gear, and on MCP once in Settings", async () => {
    const core = new FakeCore();
    core.pending = [makePending(), makePending()];
    const { user } = await renderApp(core);

    const gear = await screen.findByRole("button", { name: "Settings 2 pending authorization requests" });
    expect(gear).toBeInTheDocument();
    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Processes" }));
    expect(await screen.findByRole("button", { name: "Settings 2 pending authorization requests" })).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^Settings/ }));
    const config = screen.getByRole("navigation", { name: "Configuration" });
    expect(await within(config).findByRole("img", { name: "2 pending authorization requests" })).toBeInTheDocument();
  });

  it("still opens on Runtimes at the first launch", async () => {
    const first = new FakeCore();
    first.setup = {
      first_run: true,
      installing: false,
      runtimes: [makeSetupItem({ runtime_id: "claude-code" })],
    };
    render(<App client={first} />);
    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Runtimes" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });
});

describe("One-click fixes in an error", () => {
  it("opens Runtimes from a failed start that needs an agent CLI", async () => {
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
    expect(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Runtimes" })).toHaveAttribute(
      "aria-current",
      "page",
    );
  });

  it("opens Processes from a start refused for too many running agents", async () => {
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
  });
});
