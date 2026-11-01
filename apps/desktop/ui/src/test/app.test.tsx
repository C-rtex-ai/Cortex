import { render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import type { CoreStatusDto } from "../api/types";
import { FakeCore, errorDto, makeAgent } from "./fakeCore";

describe("Core startup", () => {
  it("replaces the loader bar with the operational message when the Core failed to start", async () => {
    const core = new FakeCore();
    core.status = {
      version: "0.1.0",
      phase: null,
      data_dir: null,
      data_dir_display: null,
      mcp: null,
      startup_error: errorDto("core.startup_failed", "The Agent registry could not be opened", {
        category: "internal",
        remediation: "Check the data directory permissions.",
        causes: ["agents.json: access denied"],
        correlation_id: "corr-boot",
      }),
    };
    render(<App client={core} />);

    const notice = await screen.findByRole("alert");
    expect(screen.getByText("Cortex Core could not start")).toBeInTheDocument();
    expect(notice).toHaveTextContent("The Agent registry could not be opened");
    expect(notice).toHaveTextContent("Check the data directory permissions.");
    expect(notice).not.toHaveTextContent("core.startup_failed");
    expect(notice).not.toHaveTextContent("corr-boot");
    // The only control is the one that opens the details, and it starts closed.
    expect(screen.getAllByRole("button").map((button) => button.textContent)).toEqual(["Show details"]);
    screen.getByRole("button", { name: "Show details" }).click();
    expect(await screen.findByText("core.startup_failed")).toBeInTheDocument();
    expect(notice).toHaveTextContent("corr-boot");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(core.callsTo("listAgents")).toEqual([]);
  });

  it("offers Reset configuration for an invalid config.json and opens Cortex after it", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.status = {
      ...core.status,
      phase: null,
      startup_error: errorDto("config.invalid", "Invalid configuration in C:\\data\\config.json: it is not valid", {
        remediation: "Correct the file, or choose Reset configuration.",
      }),
    };
    render(<App client={core} />);

    const reset = await screen.findByRole("button", { name: "Reset configuration" });
    reset.click();

    expect(await screen.findByRole("heading", { name: "Agents" }, { timeout: 3000 })).toBeInTheDocument();
    expect(core.callsTo("resetConfiguration")).toEqual([[]]);
  });

  it("reports a failure to even reach the Core as an ipc.failed communication error", async () => {
    const core = new FakeCore();
    core.coreStatus = () => Promise.reject("ipc is not available");
    render(<App client={core} />);

    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("ipc is not available");
    expect(notice).not.toHaveTextContent("ipc.failed");
    screen.getByRole("button", { name: "Show details" }).click();
    expect(await screen.findByText("ipc.failed")).toBeInTheDocument();
  });

  it("waits for the Core to be READY before loading anything", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const answers = [
      { ...core.status, phase: "STARTING" },
      { ...core.status, phase: "READY" },
    ] satisfies CoreStatusDto[];
    let statusCalls = 0;
    core.coreStatus = async () => answers[Math.min(statusCalls++, 1)];
    render(<App client={core} />);

    expect(await screen.findByText("Core is starting")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(core.callsTo("listAgents")).toEqual([]);
    expect(await screen.findByRole("heading", { name: "Agents" }, { timeout: 3000 })).toBeInTheDocument();
    expect(await screen.findByRole("group", { name: "alpha" })).toBeInTheDocument();
  });

  it("fades the loader out once the Core is ready", async () => {
    const core = new FakeCore();
    render(<App client={core} />);
    await screen.findByRole("heading", { name: "Agents" });

    const overlay = screen.getByAltText("Cortex").parentElement;
    await waitFor(() => expect(overlay).toHaveAttribute("aria-hidden", "true"), { timeout: 2000 });
  });

  it("shows the Core phase and version in the sidebar", async () => {
    const core = new FakeCore();
    render(<App client={core} />);
    await screen.findByRole("heading", { name: "Agents" });
    // The Orchestrator tab says "ready" as well: the sidebar group is the Core.
    const status = screen.getByRole("group", { name: "Core status" });
    expect(within(status).getByText("ready")).toBeInTheDocument();
    expect(within(status).getByText("v0.1.0")).toBeInTheDocument();
  });

  it("shows the data directory the Core reports as the workspace, with the full path as its title", async () => {
    const core = new FakeCore();
    render(<App client={core} />);
    await screen.findByRole("heading", { name: "Agents" });

    expect(screen.getByText(core.status.data_dir_display!)).toHaveAttribute("title", core.status.data_dir);
  });
});
