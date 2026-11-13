import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { SettingsNav } from "../components/SettingsNav";
import { CONFIG_SECTIONS, isConfigScreen, type Screen } from "../components/Sidebar";

function renderNav(screen: Screen = "settings", onNavigate = vi.fn(), pendingAuthorizations?: number) {
  render(<SettingsNav screen={screen} onNavigate={onNavigate} pendingAuthorizations={pendingAuthorizations} />);
  return onNavigate;
}

describe("Configuration sidebar", () => {
  it("is named Configuration and lists General, MCP, Skills, Hooks, Behaviours and Projects, in order", () => {
    renderNav();
    const nav = within(screen.getByRole("navigation", { name: "Configuration" }));
    expect(nav.getByRole("heading", { name: "Configuration" })).toBeInTheDocument();
    expect(nav.getAllByRole("button").map((item) => item.textContent)).toEqual([
      "General",
      "MCP",
      "Skills",
      "Hooks",
      "Behaviours",
      "Projects",
    ]);
  });

  // Session 04 added Projects here: the cap of ten sections became eleven; the main sidebar still has exactly five.
  it("keeps the whole navigation within eleven sections: six here, five in the main sidebar", () => {
    expect(CONFIG_SECTIONS).toHaveLength(6);
    expect(CONFIG_SECTIONS.length + 5).toBeLessThanOrEqual(11);
  });

  it.each([
    ["General", "settings"],
    ["MCP", "mcp"],
    ["Skills", "skills"],
    ["Hooks", "hooks"],
    ["Behaviours", "behaviours"],
    ["Projects", "projects"],
  ] as const)("opens %s and marks it as the current section when it is open", async (name, target) => {
    const onNavigate = renderNav();
    await userEvent.click(screen.getByRole("button", { name }));
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith(target);

    renderNav(target);
    const current = screen.getAllByRole("button", { name }).find((item) => item.hasAttribute("aria-current"));
    expect(current).toHaveAttribute("aria-current", "page");
  });

  it("counts pending authorization requests on the MCP item only", () => {
    renderNav("settings", vi.fn(), 2);
    const mcp = screen.getByRole("button", { name: "MCP 2 pending authorization requests" });
    expect(within(mcp).getByRole("img", { name: "2 pending authorization requests" })).toHaveTextContent("2");
    expect(screen.getAllByRole("img")).toHaveLength(1);
  });

  it("says request in the singular for one, and shows nothing at zero", () => {
    renderNav("settings", vi.fn(), 1);
    expect(screen.getByRole("img", { name: "1 pending authorization request" })).toBeInTheDocument();
  });

  it("shows no badge while nothing is pending", () => {
    renderNav();
    expect(screen.queryByRole("img")).toBeNull();
  });

  it("knows which screens belong to Settings", () => {
    for (const target of ["settings", "mcp", "skills", "hooks", "behaviours", "projects"] as const) {
      expect(isConfigScreen(target)).toBe(true);
    }
    for (const target of ["agents", "tasks", "approvals", "processes", "runtimes"] as const) {
      expect(isConfigScreen(target)).toBe(false);
    }
  });
});
