import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { Sidebar } from "../components/Sidebar";
import { ROUTE_KEY } from "../navigation";
import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

const NEW_WORKSPACE = "D:\\Cortex\\client-a";

async function openSwitch(user: User) {
  await user.click(screen.getByRole("button", { name: /^Switch workspace:/ }));
  return within(await screen.findByRole("dialog", { name: "Switch workspace" }));
}

function sidebarShows(path: string): boolean {
  return within(screen.getByRole("navigation", { name: "Primary" })).queryByText(path) !== null;
}

describe("Workspace switch", () => {
  it("fills the folder with the one picked in the native dialog, and keeps it when the dialog is cancelled", async () => {
    const core = new FakeCore();
    core.pickedFolder = NEW_WORKSPACE;
    const { user } = await renderApp(core);

    const dialog = await openSwitch(user);
    await user.click(dialog.getByRole("button", { name: "Browse…" }));
    expect(core.callsTo("pickWorkspaceFolder")).toEqual([[]]);
    expect(dialog.getByRole("textbox", { name: "Folder" })).toHaveValue(NEW_WORKSPACE);
    // Picking only fills the field: the switch still waits for its button.
    expect(core.callsTo("switchWorkspace")).toEqual([]);

    core.pickedFolder = null;
    await user.click(dialog.getByRole("button", { name: "Browse…" }));
    expect(dialog.getByRole("textbox", { name: "Folder" })).toHaveValue(NEW_WORKSPACE);
  });

  it("moves the Core to another folder, and each workspace's agents come back with it", async () => {
    const reviewer = makeAgent({ display_name: "Reviewer", state: "READY" });
    const core = new FakeCore({ agents: [reviewer] });
    const { user } = await renderApp(core);

    let dialog = await openSwitch(user);
    expect(dialog.getByRole("status")).toHaveTextContent("1 running agent stops. They stay in this workspace.");
    expect(dialog.getByRole("button", { name: "Stop agents and switch" })).toBeDisabled();
    await user.type(dialog.getByRole("textbox", { name: "Folder" }), NEW_WORKSPACE);
    await user.click(dialog.getByRole("button", { name: "Stop agents and switch" }));

    await screen.findByText("0 agents");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(core.callsTo("switchWorkspace")).toEqual([[NEW_WORKSPACE]]);
    expect(sidebarShows(NEW_WORKSPACE)).toBe(true);

    // The previous workspace is a click away, with its agent stopped by the switch.
    dialog = await openSwitch(user);
    expect(dialog.queryByRole("status")).toBeNull();
    const previous = await dialog.findByRole("button", { name: "~\\AppData\\Local\\Cortex" });
    expect(previous).toHaveAttribute("title", "C:\\Users\\tester\\AppData\\Local\\Cortex");
    await user.click(previous);
    expect(previous).toHaveAttribute("aria-pressed", "true");
    expect(dialog.getByRole("textbox", { name: "Folder" })).toHaveValue("C:\\Users\\tester\\AppData\\Local\\Cortex");
    await user.click(dialog.getByRole("button", { name: "Switch" }));

    await screen.findByText("1 agent");
    expect(screen.getByRole("group", { name: "Reviewer" })).toBeInTheDocument();
    expect(core.agents[0]?.state).toBe("STOPPED");
  });

  // ADR 0044, section 5: the page the window remembered was about the old workspace.
  it("opens the new workspace on the Agents, not on the page the old one was at", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Hooks");
    expect(sessionStorage.getItem(ROUTE_KEY)).toBe("v1:extensions/hooks");

    const dialog = await openSwitch(user);
    await user.type(dialog.getByRole("textbox", { name: "Folder" }), NEW_WORKSPACE);
    await user.click(dialog.getByRole("button", { name: "Switch" }));

    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(core.callsTo("switchWorkspace")).toEqual([[NEW_WORKSPACE]]);
  });

  it("keeps the dialog and the views as they were when the Core refuses the folder", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "Reviewer", state: "READY" })] });
    core.switchWorkspace = vi.fn(() =>
      Promise.reject(
        errorDto("workspace.not_a_workspace", "D:\\Projects\\site is not empty and is not a Cortex workspace", {
          category: "user",
          remediation: "Choose an empty folder, or a folder Cortex already uses as a workspace.",
        }),
      ),
    );
    const { user } = await renderApp(core);
    const statusCalls = core.callsTo("coreStatus").length;

    const dialog = await openSwitch(user);
    await user.type(dialog.getByRole("textbox", { name: "Folder" }), "D:\\Projects\\site");
    await user.click(dialog.getByRole("button", { name: "Stop agents and switch" }));

    expect(await dialog.findByRole("alert")).toHaveTextContent("is not empty and is not a Cortex workspace");
    expect(dialog.getByRole("alert")).not.toHaveTextContent("workspace.not_a_workspace");
    await user.click(dialog.getByRole("button", { name: "Show details" }));
    expect(dialog.getByRole("alert")).toHaveTextContent("workspace.not_a_workspace");
    expect(dialog.getByRole("button", { name: "Stop agents and switch" })).toBeEnabled();
    expect(core.callsTo("coreStatus")).toHaveLength(statusCalls);
    expect(screen.getByRole("group", { name: "Reviewer" })).toBeInTheDocument();

    await user.click(dialog.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("shows that it is switching and cannot be closed meanwhile", async () => {
    const core = new FakeCore();
    const answer = deferred<void>();
    const realSwitch = core.switchWorkspace.bind(core);
    core.switchWorkspace = vi.fn(async (path: string) => {
      await answer.promise;
      return realSwitch(path);
    });
    const { user } = await renderApp(core);

    const dialog = await openSwitch(user);
    await user.type(dialog.getByRole("textbox", { name: "Folder" }), NEW_WORKSPACE);
    await user.click(dialog.getByRole("button", { name: "Switch" }));

    expect(dialog.getByRole("button", { name: "Switching…" })).toBeDisabled();
    expect(dialog.getByRole("button", { name: "Cancel" })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog", { name: "Switch workspace" })).toBeInTheDocument();

    answer.resolve();
    await waitFor(() => expect(sidebarShows(NEW_WORKSPACE)).toBe(true));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("reopens the dialog with why when the folder did not start and the previous workspace runs again", async () => {
    const core = new FakeCore();
    core.switchWorkspace = vi.fn(async () => ({
      status: core.status,
      error: errorDto("config.invalid", "Invalid configuration in D:\\Broken\\config.json: expected value"),
    }));
    const { user } = await renderApp(core);

    const dialog = await openSwitch(user);
    await user.type(dialog.getByRole("textbox", { name: "Folder" }), "D:\\Broken");
    await user.click(dialog.getByRole("button", { name: "Switch" }));

    // The views reloaded from the Core, then the dialog came back with the failure.
    await waitFor(() => expect(core.callsTo("listAgents").length).toBeGreaterThan(1));
    const reopened = within(await screen.findByRole("dialog", { name: "Switch workspace" }));
    expect(reopened.getByText(/Could not open/)).toHaveTextContent(
      "Could not open D:\\Broken. This workspace runs again.",
    );
    expect(reopened.getByRole("alert")).toHaveTextContent("Cortex's settings file has a mistake.");
    expect(reopened.getByRole("alert")).not.toHaveTextContent("config.invalid");
    await user.click(reopened.getByRole("button", { name: "Show details" }));
    expect(reopened.getByRole("alert")).toHaveTextContent("config.invalid");
    expect(sidebarShows("~\\AppData\\Local\\Cortex")).toBe(true);

    await user.click(reopened.getByRole("button", { name: "Cancel" }));
    const again = await openSwitch(user);
    expect(again.queryByText(/Could not open/)).toBeNull();
  });

  it("says when CORTEX_DATA_DIR pins the workspace for the next start", async () => {
    const core = new FakeCore();
    core.workspaces = { recent: [], remembered: false };
    const { user } = await renderApp(core);

    const dialog = await openSwitch(user);
    expect(await dialog.findByText("CORTEX_DATA_DIR is set: the next start opens that folder again.")).toBeVisible();
    expect(dialog.queryByText("Recent")).toBeNull();
  });

  it("has no switch button unless the shell wires one", async () => {
    const core = new FakeCore();
    const { unmount } = render(<Sidebar core={core.status} page="workspace/agents" onOpenArea={vi.fn()} onNavigate={vi.fn()} />);
    expect(screen.queryByRole("button", { name: /Switch workspace/ })).toBeNull();
    expect(screen.getByTitle("C:\\Users\\tester\\AppData\\Local\\Cortex")).toHaveTextContent("~\\AppData\\Local\\Cortex");
    unmount();

    const onSwitchWorkspace = vi.fn();
    render(<Sidebar core={core.status} page="workspace/agents" onOpenArea={vi.fn()} onNavigate={vi.fn()} onSwitchWorkspace={onSwitchWorkspace} />);
    // The path itself is the control, and its name says both what it does and the current workspace.
    const button = screen.getByRole("button", { name: "Switch workspace: ~\\AppData\\Local\\Cortex" });
    expect(within(button).getByTitle("C:\\Users\\tester\\AppData\\Local\\Cortex")).toHaveTextContent(
      "~\\AppData\\Local\\Cortex",
    );
    await userEvent.click(button);
    expect(onSwitchWorkspace).toHaveBeenCalledOnce();
  });
});
