import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto, RuntimeDto } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp, showDetails } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

/** Runtimes the Core may list besides Claude Code: Codex and OpenCode declare an interactive terminal too; OpenCode is not installed here. */
const CODEX: RuntimeDto = {
  runtime_id: "codex",
  display_name: "Codex",
  model_hint: "Model passed to Codex as --model",
  capabilities: ["interactive_terminal", "streaming", "turn_completion"],
  health: "available",
};
const OPENCODE: RuntimeDto = {
  runtime_id: "opencode",
  display_name: "OpenCode",
  model_hint: "provider/model, as listed by opencode models",
  capabilities: ["interactive_terminal", "streaming"],
  health: "unavailable",
};
/** A runtime that declares no interactive terminal, which the dialog must not offer Terminal mode for. */
const PLAIN: RuntimeDto = {
  runtime_id: "plain",
  display_name: "Plain CLI",
  model_hint: null,
  capabilities: ["streaming", "turn_completion"],
  health: "available",
};

async function openDialog(user: User) {
  await user.click(screen.getAllByRole("button", { name: "New agent" })[0]);
  return screen.getByRole("dialog", { name: "Add agent" });
}

/** Interaction and Model are under "Advanced options", closed until someone opens them. */
async function openAdvanced(user: User, dialog: HTMLElement) {
  const toggle = within(dialog).getByRole("button", { name: "Advanced options" });
  if (toggle.getAttribute("aria-expanded") === "false") await user.click(toggle);
}

/** The Model choice is usable once the runtime's names have arrived; then the one given is picked. */
async function chooseModel(user: User, dialog: HTMLElement, name: string) {
  await openAdvanced(user, dialog);
  const model = within(dialog).getByRole("combobox", { name: "Model" });
  await waitFor(() => expect(model).toBeEnabled());
  await user.selectOptions(model, name);
}

function methods(core: FakeCore) {
  return core.calls.map((call) => call.method).filter((method) => method.startsWith("create") || method === "startAgent");
}

describe("Add agent dialog", () => {
  it("opens on the name, with the runtime and interaction choices and an optional model", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    expect(dialog).toHaveAttribute("aria-modal", "true");
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    const runtime = within(dialog).getByRole("combobox", { name: "Runtime" });
    expect(runtime).toHaveValue("claude-code");
    expect(within(runtime).getAllByRole("option").map((option) => option.textContent)).toEqual(["Claude Code"]);
    // A first agent needs a name, a folder and a runtime: Interaction and Model wait behind Advanced options.
    expect(within(dialog).getByRole("button", { name: "Advanced options" })).toHaveAttribute("aria-expanded", "false");
    expect(within(dialog).queryByRole("combobox", { name: "Interaction" })).toBeNull();
    expect(within(dialog).queryByRole("combobox", { name: "Model" })).toBeNull();
    expect(within(dialog).getAllByRole("combobox")).toHaveLength(1);
    await openAdvanced(user, dialog);
    // Claude Code's aliases are the model choices, each shown with the model it runs now; Default leaves the choice to
    // the CLI, and Other… takes a name typed by hand.
    const model = within(dialog).getByRole("combobox", { name: "Model" });
    await waitFor(() => expect(model).toBeEnabled());
    expect(within(model).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Default",
      "sonnet → Sonnet 5.5",
      "opus → Opus 5.5",
      "haiku → Haiku 5.5",
      "fable → Fable 5.2",
      "Other…",
    ]);
    expect(model).toHaveValue("");
    expect(within(dialog).getByText("Model name or alias passed to Claude Code, e.g. sonnet")).toBeInTheDocument();
    // With no Project yet there is no Project select: the runtime and the interaction are the choices.
    const interaction = within(dialog).getByRole("combobox", { name: "Interaction" });
    expect(interaction).toHaveValue("terminal");
    expect(within(interaction).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Structured",
      "Terminal",
    ]);
    expect(within(dialog).getByText(/^The runtime's own terminal in the agent's card/)).toBeInTheDocument();
    expect(within(dialog).getAllByRole("combobox")).toHaveLength(3);
  });

  it("says what the closed Advanced options are set to, and keeps what was chosen in them when they are closed", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    expect(within(dialog).getByText("Terminal · default model")).toBeInTheDocument();
    await chooseModel(user, dialog, "opus");
    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Interaction" }), "Structured");
    // Open: the fields speak for themselves, so the summary is not repeated.
    expect(within(dialog).queryByText("Structured · opus")).toBeNull();

    await user.click(within(dialog).getByRole("button", { name: "Advanced options" }));
    expect(within(dialog).getByRole("button", { name: "Advanced options" })).toHaveAttribute("aria-expanded", "false");
    expect(within(dialog).getByText("Structured · opus")).toBeInTheDocument();
    expect(within(dialog).queryByRole("combobox", { name: "Model" })).toBeNull();

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "kept");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "kept", project_id: "p1", runtime_id: "claude-code", config: { model: "opus" }, interaction: "structured" }],
    ]);
  });

  it("creates a first agent without ever opening Advanced options, with the defaults it names", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    expect(within(dialog).getByRole("button", { name: "Advanced options" })).toHaveAttribute("aria-expanded", "false");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "first");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "first", project_id: "p1", runtime_id: "claude-code", config: {}, interaction: "terminal" }],
    ]);
  });

  it("lists every runtime the Core reports and creates the Agent on the one chosen", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    core.runtimes = [...core.runtimes, CODEX, OPENCODE];
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    const runtime = within(dialog).getByRole("combobox", { name: "Runtime" });
    expect(within(runtime).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode (unavailable)",
    ]);
    await user.selectOptions(runtime, "codex");
    await openAdvanced(user, dialog);
    // Codex lists no models here (the fake's list is empty): only the default and a typed name are offered, and the
    // dialog says so.
    await waitFor(() =>
      expect(within(dialog).getByText("This runtime offers no model list here: its default is used.")).toBeInTheDocument(),
    );
    expect(within(within(dialog).getByRole("combobox", { name: "Model" })).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "Default",
      "Other…",
    ]);
    // Codex declares an interactive terminal, so the Terminal mode is offered for it.
    expect(within(dialog).getByRole("option", { name: "Terminal" })).toBeEnabled();

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "reviewer");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "reviewer", project_id: "p1", runtime_id: "codex", config: {}, interaction: "terminal" }],
    ]);
  });

  it("says that an unavailable runtime makes an Agent that will not start yet", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    core.runtimes = [...core.runtimes, OPENCODE];
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Runtime" }), "opencode");

    expect(
      within(dialog).getByText("Not available now: the agent is created, but starting it fails with the reason on its card."),
    ).toBeInTheDocument();
  });

  it("drops Terminal mode when the runtime chosen has no interactive terminal", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    core.runtimes = [...core.runtimes, PLAIN];
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);
    await openAdvanced(user, dialog);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Interaction" }), "Terminal");
    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Runtime" }), "plain");

    expect(within(dialog).getByRole("combobox", { name: "Interaction" })).toHaveValue("structured");
    expect(within(dialog).getByRole("option", { name: "Terminal" })).toBeDisabled();
  });

  it("keeps Terminal mode when the runtime chosen has an interactive terminal too", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    core.runtimes = [...core.runtimes, CODEX, OPENCODE];
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);
    await openAdvanced(user, dialog);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Interaction" }), "Terminal");
    for (const runtime of ["codex", "opencode"]) {
      await user.selectOptions(within(dialog).getByRole("combobox", { name: "Runtime" }), runtime);
      expect(within(dialog).getByRole("combobox", { name: "Interaction" })).toHaveValue("terminal");
    }
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "tui");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "tui", project_id: "p1", runtime_id: "opencode", config: {}, interaction: "terminal" }],
    ]);
  });

  it("creates a terminal-mode Agent when Terminal is chosen, and says what that means", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);
    await openAdvanced(user, dialog);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Interaction" }), "Terminal");
    expect(within(dialog).getByText(/^The runtime's own terminal in the agent's card/)).toBeInTheDocument();
    expect(within(dialog).queryByText(/^A console in the right panel/)).toBeNull();
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "shell");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "shell", project_id: "p1", runtime_id: "claude-code", config: {}, interaction: "terminal" }],
    ]);
    expect(core.agents[0].interaction).toBe("terminal");
  });

  it("asks for the required fields instead of calling the Core", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));
    expect(within(dialog).getByText("Name is required.")).toBeInTheDocument();
    expect(within(dialog).getByText("Project name is required.")).toBeInTheDocument();
    expect(within(dialog).getByText("Folder path is required.")).toBeInTheDocument();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveAttribute("aria-invalid", "true");
    expect(methods(core)).toEqual([]);
  });

  // QA-007: the Core's 64-character limit holds while typing, with a count.
  it("keeps the name within 64 characters and counts them", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);
    const name = within(dialog).getByRole("textbox", { name: "Name" });

    expect(within(dialog).getByText("0/64 characters")).toBeInTheDocument();
    await user.type(name, "A".repeat(70));

    expect(name).toHaveValue("A".repeat(64));
    expect(within(dialog).getByText("64/64 characters")).toBeInTheDocument();
  });

  it("creates the Project, then the Agent, selects it as CREATED and starts nothing", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), " planner ");
    await user.type(within(dialog).getByRole("textbox", { name: "Project name" }), "Cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Folder path" }), "C:\\work\\cortex");
    await chooseModel(user, dialog, "sonnet");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(methods(core)).toEqual(["createProject", "createAgent"]);
    expect(core.callsTo("createProject")).toEqual([[{ name: "Cortex", root_path: "C:\\work\\cortex" }]]);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "planner", project_id: "project-new-1", runtime_id: "claude-code", config: { model: "sonnet" }, interaction: "terminal" }],
    ]);
    expect(within(card("planner")).getByRole("img", { name: "CREATED" })).toBeInTheDocument();
    expect(card("planner")).toHaveAttribute("aria-current", "true");
    // The console is the selected Agent's.
    expect(
      within(screen.getByRole("complementary", { name: "Agent console" })).getByRole("heading", { name: "planner" }),
    ).toBeInTheDocument();
    expect(screen.getByText("1 agent")).toBeInTheDocument();
  });

  it("uses an existing Project and sends an empty config when no model is given", async () => {
    const core = new FakeCore({
      projects: [makeProject({ project_id: "p1", name: "cortex", root_path: "C:\\work\\cortex" })],
      agents: [],
    });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    const project = within(dialog).getByRole("combobox", { name: "Project" });
    expect(within(project).getByRole("option", { name: "cortex — C:\\work\\cortex" })).toBeInTheDocument();
    expect(within(project).getByRole("option", { name: "New project…" })).toBeInTheDocument();
    expect(within(dialog).queryByRole("textbox", { name: "Project name" })).toBeNull();

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "planner");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(methods(core)).toEqual(["createAgent"]);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "planner", project_id: "p1", runtime_id: "claude-code", config: {}, interaction: "terminal" }],
    ]);
  });

  it("reveals the new-Project fields on New project…", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Project" }), "New project…");
    expect(within(dialog).getByRole("textbox", { name: "Project name" })).toBeInTheDocument();
    expect(within(dialog).getByText("Absolute path of the folder the agent works in.")).toBeInTheDocument();
  });

  it("shows the Core error inline, keeps the fields, and reuses the Project it created on retry", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    const createAgent = core.createAgent.bind(core);
    let attempts = 0;
    core.createAgent = async (request) => {
      attempts += 1;
      if (attempts === 1) {
        throw errorDto("agent.invalid", "The name is not allowed", {
          remediation: "Use letters and digits.",
          correlation_id: "corr-9",
        });
      }
      return createAgent(request);
    };
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "bad name!");
    await user.type(within(dialog).getByRole("textbox", { name: "Project name" }), "Cortex");
    await user.type(within(dialog).getByRole("textbox", { name: "Folder path" }), "C:\\work\\cortex");
    await chooseModel(user, dialog, "opus");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    const notice = await within(dialog).findByRole("alert");
    expect(notice).toHaveTextContent("The name is not allowed");
    expect(notice).toHaveTextContent("Use letters and digits.");
    expect(notice).not.toHaveTextContent("agent.invalid");
    expect(notice).not.toHaveTextContent("corr-9");
    await showDetails(user, notice);
    expect(notice).toHaveTextContent("agent.invalid");
    expect(notice).toHaveTextContent("corr-9");
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveValue("bad name!");
    expect(within(dialog).getByRole("combobox", { name: "Model" })).toHaveValue("opus");
    expect(within(dialog).getByRole("combobox", { name: "Project" })).toHaveValue("project-new-1");
    expect(within(dialog).getByRole("button", { name: "Create agent" })).toBeEnabled();

    await user.clear(within(dialog).getByRole("textbox", { name: "Name" }));
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "good");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createProject")).toHaveLength(1);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "good", project_id: "project-new-1", runtime_id: "claude-code", config: { model: "opus" }, interaction: "terminal" }],
    ]);
  });

  it("closes on Escape and on Cancel, handing focus back to the New agent button", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const trigger = screen.getAllByRole("button", { name: "New agent" })[0];

    await openDialog(user);
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(trigger).toHaveFocus();

    const dialog = await openDialog(user);
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(methods(core)).toEqual([]);
  });

  it("does not close while the Agent is being created", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const finish = deferred<AgentDto>();
    core.createAgent = () => finish.promise;
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "planner");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    expect(within(dialog).getByRole("button", { name: "Creating…" })).toBeDisabled();
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toBeDisabled();
    await user.keyboard("{Escape}");
    expect(screen.getByRole("dialog")).toBeInTheDocument();

    await act(async () => finish.resolve(makeAgent({ display_name: "planner" })));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  });

  it("offers the models the runtime's own CLI lists, and creates the Agent with the one chosen", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    core.runtimes = [...core.runtimes, OPENCODE];
    core.modelLists.opencode = ["opencode/beam-free", "opencode/big-pickle"];
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await user.selectOptions(within(dialog).getByRole("combobox", { name: "Runtime" }), "opencode");
    await chooseModel(user, dialog, "opencode/big-pickle");
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "reviewer");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("listRuntimeModels")).toContainEqual(["opencode"]);
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "reviewer", project_id: "p1", runtime_id: "opencode", config: { model: "opencode/big-pickle" }, interaction: "terminal" }],
    ]);
  });

  it("says why a runtime's models cannot be listed, and keeps Default", async () => {
    const core = new FakeCore({ projects: [], agents: [] });
    core.listRuntimeModels = async () => {
      throw errorDto("runtime.models_unavailable", "Could not list the models of Claude Code: its command failed");
    };
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await openAdvanced(user, dialog);
    expect(
      await within(dialog).findByText("Could not list the models of Claude Code: its command failed"),
    ).toBeInTheDocument();
    const model = within(dialog).getByRole("combobox", { name: "Model" });
    expect(within(model).getAllByRole("option").map((option) => option.textContent)).toEqual(["Default", "Other…"]);
    expect(model).toHaveValue("");
  });

  it("takes a model typed under Other, and creates the Agent with the name it is corrected to", async () => {
    const core = new FakeCore({ projects: [makeProject({ project_id: "p1" })], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    await chooseModel(user, dialog, "Other…");
    await user.type(within(dialog).getByRole("textbox", { name: "Model name" }), "fale 5 1");
    expect(within(dialog).getByText("Used as claude-fable-5-1")).toBeInTheDocument();
    await user.type(within(dialog).getByRole("textbox", { name: "Name" }), "writer");
    await user.click(within(dialog).getByRole("button", { name: "Create agent" }));

    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("createAgent")).toEqual([
      [{ display_name: "writer", project_id: "p1", runtime_id: "claude-code", config: { model: "claude-fable-5-1" }, interaction: "terminal" }],
    ]);
  });

  it("keeps Tab inside the dialog", async () => {
    const core = new FakeCore({ projects: [makeProject()], agents: [] });
    const { user } = await renderApp(core);
    const dialog = await openDialog(user);

    within(dialog).getByRole("button", { name: "Create agent" }).focus();
    await user.tab();
    expect(within(dialog).getByRole("textbox", { name: "Name" })).toHaveFocus();
    await user.tab({ shift: true });
    expect(within(dialog).getByRole("button", { name: "Create agent" })).toHaveFocus();
  });
});
