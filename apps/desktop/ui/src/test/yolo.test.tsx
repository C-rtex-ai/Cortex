import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent } from "./fakeCore";
import { openConfig, renderApp } from "./renderApp";

describe("YOLO mode", () => {
  async function openYolo(core: FakeCore) {
    const { user } = await renderApp(core);
    await openConfig(user, "General");
    const box = await screen.findByRole("checkbox", { name: "Allow every command without asking" });
    return { user, box };
  }

  it("starts off, with no banner, and says what it does before it is turned on", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { box } = await openYolo(core);

    expect(box).not.toBeChecked();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.getByText(/It turns itself off when Cortex restarts/)).toBeInTheDocument();
  });

  it("asks first: Cancel changes nothing", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user, box } = await openYolo(core);

    await user.click(box);
    const dialog = await screen.findByRole("alertdialog", { name: "Turn on YOLO mode?" });
    expect(within(dialog).getByText(/nothing will ask you first/)).toBeInTheDocument();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(box).not.toBeChecked();
    expect(core.callsTo("setYolo")).toEqual([]);
  });

  it("turns on after the confirmation: the banner shows, what waited is allowed, and the banner turns it off", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.askApproval({ state: "pending" });
    const { user, box } = await openYolo(core);

    await user.click(box);
    const dialog = await screen.findByRole("alertdialog", { name: "Turn on YOLO mode?" });
    await user.click(within(dialog).getByRole("button", { name: "Turn on YOLO" }));

    const banner = await screen.findByRole("alert");
    expect(banner).toHaveTextContent("YOLO mode is on");
    expect(core.callsTo("setYolo")).toEqual([[true]]);
    expect(core.approvals.every((approval) => approval.state === "allowed")).toBe(true);
    expect(box).toBeChecked();

    await user.click(within(banner).getByRole("button", { name: "Turn off" }));

    await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
    expect(core.callsTo("setYolo")).toEqual([[true], [false]]);
    expect(box).not.toBeChecked();
  });
});
