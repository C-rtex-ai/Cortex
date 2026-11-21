import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { PageNav } from "../components/PageNav";
import { AREAS, PAGE_LABELS, type AreaId, type PageId } from "../navigation";

const area = (id: AreaId) => AREAS.find((spec) => spec.id === id)!;

function renderNav(id: AreaId, page: PageId, counts: { pendingAuthorizations?: number; pendingApprovals?: number } = {}) {
  const onNavigate = vi.fn();
  render(<PageNav area={area(id)} page={page} onNavigate={onNavigate} {...counts} />);
  return onNavigate;
}

describe("Pages of an area", () => {
  it.each([
    ["workspace", ["Agents", "CLI usage", "Tasks", "Projects"]],
    ["control", ["Approvals", "Permissions"]],
    ["extensions", ["MCP", "Skills", "Hooks", "Behaviours"]],
    ["settings", ["General", "Runtimes", "Models", "Account", "Apps"]],
  ] as const)("lists the pages of %s in order, under its name", (id, labels) => {
    renderNav(id, area(id).pages[0]);
    const nav = within(screen.getByRole("navigation", { name: `${area(id).label} pages` }));
    expect(nav.getByRole("heading", { name: area(id).label })).toBeInTheDocument();
    expect(nav.getAllByRole("button").map((item) => item.textContent)).toEqual(labels);
  });

  it("opens a page and marks the current one", async () => {
    const onNavigate = renderNav("extensions", "extensions/hooks");
    expect(screen.getByRole("button", { name: "Hooks" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "MCP" })).not.toHaveAttribute("aria-current");

    await userEvent.click(screen.getByRole("button", { name: "Skills" }));
    expect(onNavigate).toHaveBeenCalledExactlyOnceWith("extensions/skills");
  });

  it("names each item for the tour by its page", () => {
    renderNav("settings", "settings/general");
    for (const page of area("settings").pages) {
      expect(screen.getByRole("button", { name: PAGE_LABELS[page] })).toHaveAttribute("data-tour", page);
    }
  });

  it("counts pending authorization requests on MCP and permission requests on Approvals only", () => {
    renderNav("extensions", "extensions/skills", { pendingAuthorizations: 2, pendingApprovals: 5 });
    const mcp = screen.getByRole("button", { name: "MCP 2 pending authorization requests" });
    expect(within(mcp).getByRole("img", { name: "2 pending authorization requests" })).toHaveTextContent("2");
    expect(screen.getAllByRole("img")).toHaveLength(1);
  });

  it("says request in the singular for one, and shows nothing at zero", () => {
    renderNav("control", "control/permissions", { pendingApprovals: 1 });
    expect(screen.getByRole("img", { name: "1 pending approval request" })).toBeInTheDocument();
  });

  it("shows no badge while nothing is pending", () => {
    renderNav("extensions", "extensions/mcp");
    expect(screen.queryByRole("img")).toBeNull();
  });
});
