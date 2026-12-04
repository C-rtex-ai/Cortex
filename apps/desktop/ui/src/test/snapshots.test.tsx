import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { SnapshotDto } from "../api/types";
import { FakeCore, makeAgent } from "./fakeCore";
import { renderApp } from "./renderApp";

const snapshot = (overrides: Partial<SnapshotDto> = {}): SnapshotDto => ({
  project_id: "p1",
  project_name: "cortex",
  snapshot_id: "1000-session",
  taken_at: "2026-11-18T12:00:00Z",
  reason: "session",
  files: 42,
  bytes: 1000,
  ...overrides,
});

describe("Restore snapshot", () => {
  it("sits in the sidebar footer, below every group", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core);

    const nav = within(screen.getByRole("navigation", { name: "Primary" }));
    const restore = nav.getByRole("button", { name: "Restore snapshot" });
    const settings = nav.getByRole("button", { name: /^Settings/ });
    expect(settings.compareDocumentPosition(restore) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(restore.closest("div[class*='footer']")).not.toBeNull();
  });

  it("says there is nothing to restore before any snapshot, and offers no Restore", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Restore snapshot" }));

    const dialog = await screen.findByRole("alertdialog", { name: "Restore the previous workspace?" });
    expect(await within(dialog).findByText(/No snapshot yet/)).toBeInTheDocument();
    expect(within(dialog).getByRole("button", { name: "Restore" })).toBeDisabled();
  });

  it("asks first, lists the projects, and Cancel restores nothing", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.snapshots = [snapshot()];
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Restore snapshot" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Restore the previous workspace?" });
    expect(await within(dialog).findByText("cortex")).toBeInTheDocument();
    expect(within(dialog).getByText(/42 files/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.callsTo("restoreSnapshots")).toEqual([]);
  });

  it("restores on Restore, shows what came back, and a second press offers the undo", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.snapshots = [snapshot()];
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Restore snapshot" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Restore the previous workspace?" });
    await within(dialog).findByText("cortex");
    await user.click(within(dialog).getByRole("button", { name: "Restore" }));

    const done = await screen.findByRole("alertdialog", { name: "Workspace restored" });
    expect(within(done).getByText(/42 restored, 1 removed/)).toBeInTheDocument();
    expect(within(done).getByText(/Press Restore again to undo/)).toBeInTheDocument();
    expect(core.callsTo("restoreSnapshots")).toHaveLength(1);
    await user.click(within(done).getByRole("button", { name: "Close" }));
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());

    // The state it replaced is now the latest snapshot.
    await user.click(screen.getByRole("button", { name: "Restore snapshot" }));
    const again = await screen.findByRole("alertdialog", { name: "Restore the previous workspace?" });
    expect(await within(again).findByText(/before a restore/)).toBeInTheDocument();
  });

  it("shows the Core's refusal, such as running agents, instead of closing silently", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.snapshots = [snapshot()];
    core.restoreSnapshots = async () => {
      throw Object.assign(new Error("x"), {
        code: "snapshot.agents_running",
        category: "user",
        message: "Agents are running in these projects: alpha",
        remediation: "Stop them first.",
        causes: [],
        correlation_id: "c",
      });
    };
    const { user } = await renderApp(core);

    await user.click(screen.getByRole("button", { name: "Restore snapshot" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Restore the previous workspace?" });
    await within(dialog).findByText("cortex");
    await user.click(within(dialog).getByRole("button", { name: "Restore" }));

    const failed = await screen.findByRole("alertdialog", { name: "Could not restore" });
    expect(within(failed).getByText(/Agents are running in these projects: alpha/)).toBeInTheDocument();
  });
});
