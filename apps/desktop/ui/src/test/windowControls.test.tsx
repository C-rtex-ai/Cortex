import { render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { DesktopWindow } from "../api/client";
import type { CoreStatusDto } from "../api/types";
import { App } from "../App";
import { FakeCore, makeAgent } from "./fakeCore";
import { renderApp } from "./renderApp";

/** The host window as the controls see it: records the calls and fires a resize after each toggle. */
class FakeWindow implements DesktopWindow {
  calls: string[] = [];
  maximized = false;
  private readonly listeners = new Set<() => void>();

  constructor(private readonly frameless = true) {}

  isFrameless = async () => this.frameless;
  isMaximized = async () => this.maximized;
  minimize = async () => {
    this.calls.push("minimize");
  };
  toggleMaximize = async () => {
    this.calls.push("toggleMaximize");
    this.maximized = !this.maximized;
    this.listeners.forEach((listener) => listener());
  };
  close = async () => {
    this.calls.push("close");
  };
  onResized = async (handler: () => void) => {
    this.listeners.add(handler);
    return () => {
      this.listeners.delete(handler);
    };
  };

  get subscribers(): number {
    return this.listeners.size;
  }
}

const panel = () => screen.getByRole("complementary", { name: "Orchestrator" });
const header = () => screen.getByRole("heading", { name: "Agents" }).closest("header") as HTMLElement;
const controlsIn = (zone: HTMLElement) => within(zone).queryByRole("group", { name: "Window" });

describe("Frameless window: the title bar", () => {
  it("ends the right panel's header while the panel is open, and the screen's once it is hidden", async () => {
    const host = new FakeWindow();
    const { user } = await renderApp(new FakeCore({ agents: [makeAgent()] }), { desktopWindow: host });

    expect(await within(panel()).findByRole("group", { name: "Window" })).toBeInTheDocument();
    expect(controlsIn(header())).toBeNull();

    await user.click(screen.getByRole("button", { name: "Hide orchestrator" }));
    expect(controlsIn(header())).not.toBeNull();
    expect(screen.queryByRole("complementary")).toBeNull();
  });

  it("minimizes, maximizes, restores and closes through the host window", async () => {
    const host = new FakeWindow();
    const { user } = await renderApp(new FakeCore(), { desktopWindow: host });
    const controls = within(await within(panel()).findByRole("group", { name: "Window" }));

    await user.click(controls.getByRole("button", { name: "Minimize" }));
    await user.click(controls.getByRole("button", { name: "Maximize" }));
    // The label follows the window's state, read back after the resize the host reports.
    await user.click(await controls.findByRole("button", { name: "Restore" }));
    expect(await controls.findByRole("button", { name: "Maximize" })).toHaveAttribute("title", "Maximize");
    await user.click(controls.getByRole("button", { name: "Close" }));

    expect(host.calls).toEqual(["minimize", "toggleMaximize", "toggleMaximize", "close"]);
  });

  it("starts as Restore when the window opens maximized, and keeps one resize subscription", async () => {
    const host = new FakeWindow();
    host.maximized = true;
    const { user } = await renderApp(new FakeCore(), { desktopWindow: host });

    expect(await within(panel()).findByRole("button", { name: "Restore" })).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Hide orchestrator" }));
    expect(within(header()).getByRole("button", { name: "Restore" })).toBeInTheDocument();
    expect(host.subscribers).toBe(1);
  });

  it("marks the sidebar brand, the screen header and the panel header as drag regions", async () => {
    await renderApp(new FakeCore(), { desktopWindow: new FakeWindow() });

    const brand = screen.getByRole("navigation", { name: "Primary" }).firstElementChild;
    expect(brand).toHaveTextContent("CORTEX");
    for (const zone of [brand, header(), panel().firstElementChild]) {
      expect(zone).toHaveAttribute("data-tauri-drag-region", "deep");
    }
    // The controls are buttons, which the host's drag script never turns into a drag region.
    for (const control of within(panel()).getAllByRole("button", { name: /Minimize|Maximize|Close/ })) {
      expect(control.tagName).toBe("BUTTON");
      expect(control).not.toHaveAttribute("data-tauri-drag-region");
    }
  });

  it("keeps the window draggable through the backdrop of a dialog", async () => {
    const { user } = await renderApp(new FakeCore(), { desktopWindow: new FakeWindow() });
    await user.click(screen.getAllByRole("button", { name: "New agent" })[0]);

    const dialog = await screen.findByRole("dialog");
    const strip = dialog.parentElement?.querySelector(":scope > [data-tauri-drag-region]");
    // React writes the bare attribute as "true", which the host reads as "this element only".
    expect(strip).toHaveAttribute("data-tauri-drag-region", "true");
    expect(strip).toHaveAttribute("aria-hidden", "true");
  });

  it("gives the splash its own controls while the Core is starting", async () => {
    const core = new FakeCore();
    core.coreStatus = async () => ({ ...core.status, phase: "STARTING" }) satisfies CoreStatusDto;
    render(<App client={core} desktopWindow={new FakeWindow()} />);

    expect(await screen.findByText("Core is starting")).toBeInTheDocument();
    const splash = screen.getByAltText("Cortex").parentElement as HTMLElement;
    expect(await within(splash).findByRole("button", { name: "Close" })).toBeInTheDocument();
    expect(splash.querySelector("[data-tauri-drag-region='deep']")).not.toBeNull();
  });

  it("draws nothing while the window keeps its native frame", async () => {
    const host = new FakeWindow(false);
    const { user } = await renderApp(new FakeCore(), { desktopWindow: host });

    await waitFor(() => expect(screen.getByAltText("Cortex").parentElement).toHaveAttribute("aria-hidden", "true"), {
      timeout: 2000,
    });
    expect(screen.queryByRole("group", { name: "Window" })).toBeNull();
    await user.click(screen.getByRole("button", { name: "Hide orchestrator" }));
    expect(screen.queryByRole("group", { name: "Window" })).toBeNull();
    expect(host.subscribers).toBe(0);
  });
});
