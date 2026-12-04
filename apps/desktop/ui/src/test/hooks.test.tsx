import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { CliHookDto } from "../api/types";
import { FakeCore } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// Hooks (WIT-61): the agent CLIs' own hooks, global and per project, each with a preview and a switch.

function hook(overrides: Partial<CliHookDto> = {}): CliHookDto {
  return {
    id: "h1",
    runtime: "claude-code",
    project: null,
    file: "C:\\Users\\tester\\.claude\\settings.json",
    event: "PreToolUse",
    matcher: "Bash",
    commands: ["node guard.js"],
    enabled: true,
    preview: '{\n  "matcher": "Bash"\n}',
    ...overrides,
  };
}

function seeded() {
  const core = new FakeCore();
  core.cliHooks = {
    hooks: [
      hook(),
      hook({ id: "h2", runtime: "codex", project: "cortex", file: "C:\\work\\cortex\\.codex\\hooks.json", event: "Stop", matcher: null, commands: ["say done"], enabled: false }),
    ],
    problems: [{ file: "C:\\Users\\tester\\.cursor\\hooks.json", problem: "not JSON" }],
  };
  return core;
}

async function openHooks(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Hooks");
  await screen.findByRole("heading", { level: 1, name: "Hooks" });
  return rendered;
}

const rows = () => within(screen.getByRole("list", { name: "CLI hooks" })).getAllByRole("listitem");

describe("Hooks page", () => {
  it("reads the CLIs' hooks when it opens, each with its event, command, scope and switch", async () => {
    const core = seeded();
    await openHooks(core);

    await waitFor(() => expect(rows()).toHaveLength(2));
    expect(core.callsTo("listCliHooks")).toHaveLength(1);
    const [guard, stop] = rows().map((row) => within(row));
    expect(guard.getByText("PreToolUse")).toBeInTheDocument();
    expect(guard.getByText("node guard.js")).toBeInTheDocument();
    expect(guard.getByText("Global")).toBeInTheDocument();
    expect(guard.getByRole("switch", { name: "Hook PreToolUse of Claude Code" })).toBeChecked();
    expect(stop.getByText("cortex")).toBeInTheDocument();
    expect(stop.getByRole("switch", { name: "Hook Stop of Codex" })).not.toBeChecked();
    expect(screen.getByRole("list", { name: "Files that cannot be read" })).toHaveTextContent("not JSON");
  });

  it("shows the file and the entry only when a row is opened", async () => {
    const { user } = await openHooks(seeded());

    const open = await screen.findByRole("button", { name: "Show PreToolUse of Claude Code" });
    expect(screen.queryByText(/"matcher": "Bash"/)).toBeNull();
    await user.click(open);
    expect(open).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText(/"matcher": "Bash"/)).toBeInTheDocument();
    expect(screen.getByText("C:\\Users\\tester\\.claude\\settings.json")).toBeInTheDocument();
  });

  it("narrows the list to one CLI", async () => {
    const { user } = await openHooks(seeded());
    await waitFor(() => expect(rows()).toHaveLength(2));

    await user.click(screen.getByRole("tab", { name: "Codex" }));
    expect(rows()).toHaveLength(1);
    expect(within(rows()[0]).getByText("Stop")).toBeInTheDocument();
  });

  it("turns a hook off and on through the Core", async () => {
    const core = seeded();
    const { user } = await openHooks(core);

    await user.click(await screen.findByRole("switch", { name: "Hook PreToolUse of Claude Code" }));
    await waitFor(() => expect(core.callsTo("setCliHookEnabled")).toEqual([["h1", false]]));
    expect(screen.getByRole("switch", { name: "Hook PreToolUse of Claude Code" })).not.toBeChecked();
  });

  it("removes a hook from its right-click menu only after the person confirms", async () => {
    const core = seeded();
    const { user } = await openHooks(core);
    await waitFor(() => expect(rows()).toHaveLength(2));

    fireEvent.contextMenu(rows()[0]);
    await user.click(await screen.findByRole("menuitem", { name: "Remove" }));
    expect(core.callsTo("removeCliHook")).toEqual([]);
    const dialog = within(await screen.findByRole("alertdialog", { name: "Remove hook?" }));
    await user.click(dialog.getByRole("button", { name: "Remove" }));

    await waitFor(() => expect(core.callsTo("removeCliHook")).toEqual([["h1"]]));
    await waitFor(() => expect(rows()).toHaveLength(1));
  });

  it("says so when no CLI has a hook", async () => {
    await openHooks(new FakeCore());
    expect(await screen.findByText(/^No hooks in Claude Code, Codex, Cursor or Gemini/)).toBeInTheDocument();
  });
});
