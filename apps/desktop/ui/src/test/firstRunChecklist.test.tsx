import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { RuntimeSetupDto } from "../api/types";
import { cliStep } from "../components/FirstRunChecklist";
import { FakeCore, errorDto, makeAgent, makeInstallTask, makeSetupItem } from "./fakeCore";
import { renderApp } from "./renderApp";

const READY = { status: "ready", can_install: false, version: "2.1.4", message: null } as const;

function coreWith(runtimes: ReturnType<typeof makeSetupItem>[]) {
  const core = new FakeCore({ agents: [] });
  core.setup = { first_run: false, installing: false, runtimes };
  return core;
}

function checklist() {
  return within(screen.getByRole("region", { name: "No agents yet." }));
}

describe("cliStep", () => {
  const setup = (runtimes: RuntimeSetupDto["runtimes"], installing = false): RuntimeSetupDto => ({
    first_run: false,
    installing,
    runtimes,
  });

  it("is checking until the Core has answered", () => {
    expect(cliStep(null, false)).toEqual({ kind: "checking" });
  });

  it("is ready as soon as one CLI is ready, whatever the others are", () => {
    const step = cliStep(
      setup([makeSetupItem({ runtime_id: "codex" }), makeSetupItem({ runtime_id: "claude-code", ...READY })]),
      false,
    );
    expect(step).toEqual({ kind: "ready", names: ["Claude Code"] });
  });

  it("is installing while a job runs, and names what runs", () => {
    const step = cliStep(
      setup(
        [
          makeSetupItem({ runtime_id: "claude-code", task: makeInstallTask("installing") }),
          makeSetupItem({ runtime_id: "codex" }),
        ],
        true,
      ),
      true,
    );
    expect(step).toEqual({ kind: "installing", names: ["Claude Code"] });
  });

  it("asks for the sign-in of a CLI that is installed and not signed in", () => {
    const item = makeSetupItem({ runtime_id: "claude-code", status: "sign_in_required", can_install: false });
    expect(cliStep(setup([item]), false)).toEqual({ kind: "sign_in", item });
  });

  it("offers to install the default CLI first", () => {
    const codex = makeSetupItem({ runtime_id: "codex" });
    const claude = makeSetupItem({ runtime_id: "claude-code" });
    expect(cliStep(setup([codex, claude]), false)).toEqual({ kind: "installable", item: claude });
  });

  it("is checking while a re-check runs and nothing is ready", () => {
    expect(cliStep(setup([makeSetupItem({ runtime_id: "claude-code", checking: true })]), false)).toEqual({
      kind: "checking",
    });
  });

  it("has nothing to offer when no CLI can be installed from here", () => {
    const stuck = makeSetupItem({ runtime_id: "claude-code", status: "unavailable", can_install: false });
    expect(cliStep(setup([stuck]), false)).toEqual({ kind: "none" });
    expect(cliStep(setup([]), false)).toEqual({ kind: "none" });
  });
});

describe("First-run checklist on the empty Agents screen", () => {
  it("lists the three steps in order, under the same heading the empty screen always had", async () => {
    await renderApp(coreWith([makeSetupItem({ runtime_id: "claude-code" })]));

    expect(screen.getByRole("heading", { name: "No agents yet." })).toBeInTheDocument();
    const steps = checklist().getAllByRole("listitem");
    expect(steps.map((step) => step.querySelector("span")?.textContent)).toEqual([
      "Install and sign in to an agent CLI",
      "Add your first agent",
      "Start it and give it a task",
    ]);
  });

  it("is not shown once an agent exists", async () => {
    const core = coreWith([makeSetupItem({ runtime_id: "claude-code" })]);
    core.agents = [makeAgent({ display_name: "alpha" })];
    await renderApp(core);

    expect(screen.queryByRole("region", { name: "No agents yet." })).toBeNull();
    expect(screen.queryByText("No agents yet.")).toBeNull();
  });

  describe("when no agent CLI is installed", () => {
    it("offers to install the default one in a click, and says what that runs", async () => {
      const core = coreWith([makeSetupItem({ runtime_id: "codex" }), makeSetupItem({ runtime_id: "claude-code" })]);
      const { user } = await renderApp(core);

      const button = await checklist().findByRole("button", { name: "Install Claude Code" });
      // The same consent the Runtimes screen gives, next to the button that installs.
      expect(checklist().getByText(/official installer/)).toHaveTextContent(/without administrator rights/);
      expect(checklist().getByText(/official installer/)).toHaveTextContent(/license terms/);
      expect(checklist().getByText(/official installer/)).toHaveTextContent(/gives no account or credits/);
      expect(within(checklist().getAllByRole("listitem")[0]).getByText("To do")).toBeInTheDocument();

      await user.click(button);

      expect(core.callsTo("installRuntimes")).toEqual([[["claude-code"]]]);
      expect(await checklist().findByText("Installing Claude Code…")).toBeInTheDocument();
      expect(checklist().queryByRole("button", { name: /^Install / })).toBeNull();
    });

    it("installs nothing until the button is pressed", async () => {
      const core = coreWith([makeSetupItem({ runtime_id: "claude-code" })]);
      await renderApp(core);
      await checklist().findByRole("button", { name: "Install Claude Code" });

      expect(core.callsTo("installRuntimes")).toEqual([]);
    });

    it("says in words when the install could not start, and where to look", async () => {
      const core = coreWith([makeSetupItem({ runtime_id: "claude-code" })]);
      core.installRuntimes = async () => {
        throw errorDto("setup.tool_missing", "winget was not found");
      };
      const { user } = await renderApp(core);

      await user.click(await checklist().findByRole("button", { name: "Install Claude Code" }));

      expect(await checklist().findByText("The install could not start. Open Runtimes to see why.")).toBeInTheDocument();
    });
  });

  describe("when a CLI is installed and not signed in", () => {
    it("gives the command to copy, and checks again on request", async () => {
      const core = coreWith([
        makeSetupItem({
          runtime_id: "claude-code",
          status: "sign_in_required",
          can_install: false,
          sign_in_command: "claude auth login",
        }),
      ]);
      const { user } = await renderApp(core);

      expect(await checklist().findByText(/Claude Code is installed but not signed in/)).toBeInTheDocument();
      expect(checklist().getByText("claude auth login")).toBeInTheDocument();
      expect(checklist().getByRole("button", { name: "Copy sign-in command for Claude Code" })).toBeInTheDocument();

      await user.click(checklist().getByRole("button", { name: "Check again" }));
      expect(core.callsTo("checkRuntimeSetup")).toHaveLength(1);
    });
  });

  describe("when an agent CLI is ready", () => {
    it("says so, marks the step done and makes New agent the next action", async () => {
      const core = coreWith([makeSetupItem({ runtime_id: "claude-code", ...READY })]);
      const { user } = await renderApp(core);

      expect(await checklist().findByText("Claude Code is ready.")).toBeInTheDocument();
      expect(checklist().getByText("Done")).toBeInTheDocument();
      expect(checklist().queryByRole("button", { name: /^Install / })).toBeNull();

      await user.click(checklist().getByRole("button", { name: "New agent" }));
      expect(screen.getByRole("dialog", { name: "Add agent" })).toBeInTheDocument();
    });
  });

  describe("when nothing can be fixed from here", () => {
    it("sends the person to Runtimes in one click", async () => {
      const core = coreWith([makeSetupItem({ runtime_id: "claude-code", status: "unavailable", can_install: false })]);
      const { user } = await renderApp(core);

      await user.click(await checklist().findByRole("button", { name: "Set up agent CLIs" }));

      expect(await screen.findByRole("heading", { name: "Runtimes" })).toBeInTheDocument();
    });
  });

  it("lets a person add an agent before the CLI is ready: the step is not a gate", async () => {
    const core = coreWith([makeSetupItem({ runtime_id: "claude-code" })]);
    const { user } = await renderApp(core);

    const add = checklist().getByRole("button", { name: "New agent" });
    expect(add).toBeEnabled();
    await user.click(add);
    expect(await screen.findByRole("dialog", { name: "Add agent" })).toBeInTheDocument();
    await waitFor(() => expect(core.callsTo("listRuntimeModels").length).toBeGreaterThan(0));
  });
});
