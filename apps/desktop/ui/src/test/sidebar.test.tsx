import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { Sidebar } from "../components/Sidebar";

const READY = { version: "0.1.0", phase: "READY", startup_error: null } as const;

describe("Sidebar", () => {
  it("lists the sections of the approved layout", () => {
    render(<Sidebar core={READY} />);
    for (const label of ["CORE", "SYSTEM", "EXTENSIONS", "GLOBALS"]) {
      expect(screen.getAllByText(label).length).toBeGreaterThan(0);
    }
    expect(screen.getByText("CORTEX")).toBeInTheDocument();
  });

  it("has Agents selected and enabled", () => {
    render(<Sidebar core={READY} />);
    const agents = screen.getByRole("button", { name: "Agents" });
    expect(agents).toHaveAttribute("aria-current", "page");
    expect(agents).not.toHaveAttribute("aria-disabled");
  });

  it.each(["Tasks", "Context", "Processes", "Resources", "Events", "MCP", "Tools", "Skills", "Hooks", "Behaviours"])(
    "keeps %s inert and labeled as unavailable",
    async (name) => {
      render(<Sidebar core={READY} />);
      const item = screen.getByRole("button", { name });
      expect(item).toHaveAttribute("aria-disabled", "true");
      expect(item).toHaveAttribute("title", "Not available yet");
      expect(item).not.toHaveAttribute("aria-current");

      await userEvent.click(item);
      expect(screen.getByRole("button", { name: "Agents" })).toHaveAttribute("aria-current", "page");
      expect(item).not.toHaveAttribute("aria-current");
    },
  );

  it("shows the real Core phase and version in the footer", () => {
    render(<Sidebar core={READY} />);
    expect(screen.getByText("ready")).toBeInTheDocument();
    expect(screen.getByText("v0.1.0")).toBeInTheDocument();
  });

  it("shows a dash when the Core has no phase", () => {
    render(<Sidebar core={{ version: "0.1.0", phase: null, startup_error: null }} />);
    expect(screen.getByText("—")).toBeInTheDocument();
  });
});
