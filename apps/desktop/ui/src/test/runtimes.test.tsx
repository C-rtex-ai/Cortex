import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";

import { App } from "../App";

import type { RuntimeSetupItemDto } from "../api/types";
import { FakeCore, errorDto, makeInstallTask, makeSetupItem } from "./fakeCore";
import { renderApp } from "./renderApp";

/** Polled reads come every second: give them room. */
const POLLED = { timeout: 4000 };

function seed(items: RuntimeSetupItemDto[], firstRun = false) {
  const core = new FakeCore();
  core.setup = { first_run: firstRun, installing: false, runtimes: items };
  return core;
}

/** All three CLIs missing, as on a fresh machine. */
const fresh = () =>
  [makeSetupItem({ runtime_id: "claude-code" }), makeSetupItem({ runtime_id: "codex" }), makeSetupItem({ runtime_id: "opencode" })];

async function openRuntimes(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Runtimes" }));
  await screen.findByRole("heading", { name: "Runtimes" });
  return rendered;
}

/** The app on its own, without waiting for the Agents screen: a first run may open elsewhere. */
function renderFresh(core: FakeCore) {
  const user = userEvent.setup();
  render(<App client={core} />);
  return { user };
}

function rowOf(name: string): HTMLElement {
  const list = screen.getByRole("list", { name: "Agent CLIs" });
  return within(list).getByRole("listitem", { name });
}

/** Install selected, then yes in the consent dialog. */
async function installSelected(user: ReturnType<typeof userEvent.setup>) {
  await user.click(screen.getByRole("button", { name: "Install selected" }));
  const dialog = await screen.findByRole("alertdialog");
  await user.click(within(dialog).getByRole("button", { name: "Install" }));
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe("Runtimes screen", () => {
  it("checks every missing CLI by default and installs only the ones left checked, in order", async () => {
    const core = seed(fresh());
    const { user } = await openRuntimes(core);

    for (const name of ["Claude Code", "Codex", "OpenCode"]) {
      expect(within(rowOf(name)).getByRole("checkbox", { name: `Install ${name}` })).toBeChecked();
    }
    expect(screen.getByText("3 selected")).toBeInTheDocument();

    await user.click(screen.getByRole("checkbox", { name: "Install Codex" }));
    expect(screen.getByText("2 selected")).toBeInTheDocument();
    await installSelected(user);

    await waitFor(() => expect(core.callsTo("installRuntimes")).toEqual([[["claude-code", "opencode"]]]));
    // Outside the first run nothing is recorded.
    expect(core.callsTo("finishRuntimeSetup")).toEqual([]);
  });

  it("asks before installing, shows what will run, and a no installs nothing", async () => {
    const core = seed([makeSetupItem({ runtime_id: "claude-code" }), makeSetupItem({ runtime_id: "opencode" })]);
    const { user } = await openRuntimes(core);

    await user.click(screen.getByRole("button", { name: "Install selected" }));
    const dialog = await screen.findByRole("alertdialog", { name: "Install 2 agent CLIs?" });
    const runs = within(dialog).getByRole("list", { name: "What will run" });
    expect(within(runs).getByText("winget install --id Anthropic.ClaudeCode -e")).toBeInTheDocument();
    expect(within(runs).getByText("npm install -g opencode-ai")).toBeInTheDocument();
    expect(within(dialog).getByText(/without administrator rights/)).toBeInTheDocument();

    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(core.callsTo("installRuntimes")).toEqual([]);
  });

  it("shows live progress, then each result with its reason, and offers a failed one again", async () => {
    const core = seed([makeSetupItem({ runtime_id: "claude-code" }), makeSetupItem({ runtime_id: "opencode" })]);
    const { user } = await openRuntimes(core);
    await installSelected(user);
    await waitFor(() => expect(core.callsTo("installRuntimes")).toHaveLength(1));

    core.updateSetupItem("claude-code", {
      task: makeInstallTask("installing", { message: "Downloading 120 MB / 270 MB" }),
    });
    expect(await screen.findByText("Downloading 120 MB / 270 MB", {}, POLLED)).toBeInTheDocument();
    expect(within(rowOf("Claude Code")).getByText("Installing…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Install selected" })).toBeDisabled();
    expect(screen.getByRole("button", { name: "Check again" })).toBeDisabled();

    core.endInstall({
      "claude-code": {
        status: "sign_in_required",
        version: "2.1.296",
        executable: "C:\\Users\\me\\AppData\\Local\\Microsoft\\WinGet\\Links\\claude.exe",
        message: "Claude Code is installed but not signed in.",
        remediation: "Run `claude auth login` in a terminal, then check again.",
        task: makeInstallTask("installed", { message: "Claude Code 2.1.296 is installed." }),
      },
      opencode: {
        status: "not_installed",
        task: makeInstallTask("failed", {
          message: "Node.js (node.exe) was not found. Cortex could not install OpenCode.",
          remediation: "Install Node.js LTS from https://nodejs.org, then try again. Or install it by hand: npm install -g opencode-ai",
        }),
      },
    });

    expect(await screen.findByText("Claude Code 2.1.296 is installed.", {}, POLLED)).toBeInTheDocument();
    const claude = rowOf("Claude Code");
    expect(within(claude).getByText("Sign-in required")).toBeInTheDocument();
    expect(within(claude).queryByText("Ready")).toBeNull();
    expect(within(claude).getByText("claude auth login")).toBeInTheDocument();
    expect(within(claude).queryByRole("checkbox")).toBeNull();

    const opencode = rowOf("OpenCode");
    expect(within(opencode).getByText("Failed")).toBeInTheDocument();
    // What to do is in sight; the installer's own line is for a report, behind Show details.
    expect(within(opencode).getByText(/Install Node\.js LTS from https:\/\/nodejs\.org/)).toBeInTheDocument();
    expect(within(opencode).queryByText(/Node\.js \(node\.exe\) was not found/)).toBeNull();
    await user.click(within(opencode).getByRole("button", { name: "Show details" }));
    expect(within(opencode).getByText(/Node\.js \(node\.exe\) was not found/)).toBeInTheDocument();
    expect(within(opencode).getByText("npm install -g opencode-ai")).toBeInTheDocument();
    expect(within(opencode).getByRole("checkbox", { name: "Install OpenCode" })).toBeChecked();
    expect(screen.getByRole("button", { name: "Install selected" })).toBeEnabled();
  });

  it("names each state honestly and never calls an unverified sign-in ready", async () => {
    const core = seed([
      makeSetupItem({ runtime_id: "claude-code", status: "ready", can_install: false, version: "2.1.301", message: null }),
      makeSetupItem({
        runtime_id: "codex",
        status: "installed",
        can_install: false,
        message: "Cortex could not tell whether Codex is signed in.",
      }),
      makeSetupItem({
        runtime_id: "opencode",
        status: "limited",
        can_install: false,
        message: "OpenCode has no provider signed in: only its free models work.",
      }),
    ]);
    await openRuntimes(core);

    expect(within(rowOf("Claude Code")).getByText("Ready")).toBeInTheDocument();
    expect(within(rowOf("Claude Code")).getByText("2.1.301")).toBeInTheDocument();
    // A ready CLI needs no sign-in step.
    expect(within(rowOf("Claude Code")).queryByText("claude auth login")).toBeNull();
    expect(within(rowOf("Codex")).getByText("codex login")).toBeInTheDocument();
    expect(within(rowOf("Codex")).getByText("Installed — sign-in not verified")).toBeInTheDocument();
    expect(within(rowOf("Codex")).queryByText("Ready")).toBeNull();
    expect(within(rowOf("OpenCode")).getByText("Free models only")).toBeInTheDocument();
    expect(within(rowOf("OpenCode")).getByText("opencode auth login")).toBeInTheDocument();
    expect(screen.getByText("Nothing to install")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Install selected" })).toBeDisabled();
  });

  it("cancels a running install and shows a refusal from the Core", async () => {
    const core = seed(fresh());
    const { user } = await openRuntimes(core);
    await installSelected(user);
    const cancel = await screen.findByRole("button", { name: "Cancel" });
    await user.click(cancel);
    await waitFor(() => expect(core.callsTo("cancelRuntimeInstall")).toHaveLength(1));

    // A second install while the job runs is refused by the Core.
    core.setup.installing = false;
    for (const item of core.setup.runtimes) item.can_install = true;
    vi.spyOn(core, "installRuntimes").mockRejectedValueOnce(
      errorDto("setup.busy", "An install is already running", { remediation: "Wait for it to finish, or cancel it first." }),
    );
    await waitFor(() => expect(screen.getByRole("button", { name: "Install selected" })).toBeEnabled(), POLLED);
    await installSelected(user);
    expect(await screen.findByText("An install is already running")).toBeInTheDocument();
  });

  it("checks again on request and copies the manual command", async () => {
    const core = seed([makeSetupItem({ runtime_id: "codex" })]);
    const { user } = await openRuntimes(core);
    // After user-event's setup, which installs a clipboard of its own.
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });

    await user.click(screen.getByRole("button", { name: "Check again" }));
    await waitFor(() => expect(core.callsTo("checkRuntimeSetup")).toHaveLength(1));
    expect(await screen.findByText("checking again…", {}, POLLED)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Copy install command for Codex" }));
    expect(writeText).toHaveBeenCalledWith("irm https://example.test/codex/install.ps1 | iex");
    expect(await screen.findByText("Copied")).toBeInTheDocument();
  });

  // QUAL-012: a window that comes back reads a running check at once, not at its throttled timer.
  it("reads a running check again as soon as the window is focused", async () => {
    const core = seed([makeSetupItem({ runtime_id: "codex", checking: true })]);
    await openRuntimes(core);
    const before = core.callsTo("runtimeSetup").length;

    window.dispatchEvent(new Event("focus"));

    await waitFor(() => expect(core.callsTo("runtimeSetup").length).toBeGreaterThan(before), { timeout: 500 });
  });

  it("selects the text when no clipboard is available", async () => {
    const core = seed([makeSetupItem({ runtime_id: "opencode" })]);
    const { user } = await openRuntimes(core);
    Object.defineProperty(navigator, "clipboard", { value: undefined, configurable: true });
    Object.defineProperty(document, "execCommand", { value: () => false, configurable: true });

    await user.click(screen.getByRole("button", { name: "Copy install command for OpenCode" }));
    expect(await screen.findByText("Selected: press Ctrl+C")).toBeInTheDocument();
  });
});

describe("first run", () => {
  it("opens on the setup and Skip for now records it and goes to the Agents", async () => {
    const core = seed(fresh(), true);
    const { user } = renderFresh(core);

    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { name: "Runtimes" })).toBeInTheDocument();
    expect(screen.getByText(/Claude Code, Codex and OpenCode are optional/)).toBeInTheDocument();
    expect(screen.getByText(/gives no account, subscription or credits/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Skip for now" }));
    await waitFor(() => expect(core.callsTo("finishRuntimeSetup")).toHaveLength(1));
    expect(await screen.findByRole("heading", { name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Set up agent CLIs" })).toBeNull();
  });

  it("records the first run once an install starts, then Continue leads to the Agents", async () => {
    const core = seed(fresh(), true);
    const { user } = renderFresh(core);
    await screen.findByRole("heading", { name: "Set up agent CLIs" });

    await installSelected(user);
    await waitFor(() => expect(core.callsTo("finishRuntimeSetup")).toHaveLength(1));

    core.endInstall({
      "claude-code": { status: "ready", task: makeInstallTask("installed", { message: "Claude Code 2.1.296 is installed." }) },
      codex: { status: "ready", task: makeInstallTask("already_installed", { message: "kept" }) },
      opencode: { status: "ready", task: makeInstallTask("installed") },
    });
    const listsBefore = core.callsTo("listRuntimes").length;
    const next = await screen.findByRole("button", { name: "Continue" }, POLLED);
    // The New agent dialog sees the new CLIs: the runtimes are read again once the job ends.
    await waitFor(() => expect(core.callsTo("listRuntimes").length).toBeGreaterThan(listsBefore));

    await user.click(next);
    expect(await screen.findByRole("heading", { name: "Agents" })).toBeInTheDocument();
  });

  it("offers the collaboration skill for the project, off until the person agrees", async () => {
    const core = seed(fresh(), true);
    const { user } = renderFresh(core);
    await screen.findByRole("heading", { name: "Set up agent CLIs" });

    const toggle = await screen.findByRole("switch", { name: "Collaboration skill" });
    await waitFor(() => expect(toggle).toHaveAttribute("aria-checked", "false"));
    await user.click(toggle);
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Turn on" }));

    expect(core.callsTo("setCollaboration")).toEqual([["project-1", true]]);
    await waitFor(() => expect(toggle).toHaveAttribute("aria-checked", "true"));
    // Turning the skill on is not finishing the setup of the CLIs.
    expect(core.callsTo("finishRuntimeSetup")).toEqual([]);
  });

  it("without a project yet, says where the collaboration skill is turned on later", async () => {
    const core = seed(fresh(), true);
    core.projects = [];
    renderFresh(core);
    await screen.findByRole("heading", { name: "Set up agent CLIs" });

    expect(await screen.findByText(/turn it on here or in Settings › Skills/)).toBeInTheDocument();
    expect(screen.queryByRole("switch", { name: "Collaboration skill" })).toBeNull();
  });

  it("does not open the setup when the Core says the first run is over", async () => {
    const core = seed(fresh(), false);
    await renderApp(core);
    await waitFor(() => expect(core.callsTo("runtimeSetup").length).toBeGreaterThan(0));
    expect(screen.getByRole("heading", { name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Set up agent CLIs" })).toBeNull();
  });

  it("opens on the Agents when the setup cannot be read", async () => {
    const core = seed(fresh(), true);
    const read = vi.spyOn(core, "runtimeSetup").mockRejectedValue(errorDto("core.not_ready", "Not ready"));
    await renderApp(core);
    await waitFor(() => expect(read).toHaveBeenCalled());
    expect(screen.getByRole("heading", { name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Set up agent CLIs" })).toBeNull();
  });
});
