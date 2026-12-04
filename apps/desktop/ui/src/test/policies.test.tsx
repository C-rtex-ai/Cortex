import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeInsights, makeInstruction, makeProject } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// Behaviours (WIT-61): the project's instruction files and the behaviours of behaviors.json, each with a switch.
// The Hooks page shows the agent CLIs' own hooks now; it has tests of its own in hooks.test.tsx.

const PROJECT = makeProject({ project_id: "project-1", name: "Cortex" });

async function openBehaviours(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Behaviours");
  await screen.findByRole("heading", { level: 1, name: "Behaviours" });
  return rendered;
}

const fileRow = (path: string) => screen.getByText(path, { selector: "span" }).closest("li")!;

describe("Behaviours page: instruction files", () => {
  function seeded(instructions = [makeInstruction()]) {
    const core = new FakeCore({ projects: [PROJECT] });
    core.insights.set(PROJECT.project_id, makeInsights(PROJECT, { instructions }));
    return core;
  }

  it("lists the files of the project, each with a switch that gives it to the agents", async () => {
    const agents = makeInstruction({ path: "AGENTS.md" });
    const claude = makeInstruction({ path: "CLAUDE.md", format: "claude_md", format_label: "CLAUDE.md", state: "included" });
    const core = seeded([agents, claude]);
    const { user } = await openBehaviours(core);

    const list = await screen.findByRole("list", { name: "Instruction files" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByRole("switch", { name: "Give CLAUDE.md to agents" })).toBeChecked();
    const off = screen.getByRole("switch", { name: "Give AGENTS.md to agents" });
    expect(off).not.toBeChecked();

    await user.click(off);
    await waitFor(() =>
      expect(core.callsTo("setProjectInstruction")).toEqual([["project-1", "AGENTS.md", true, agents.fingerprint]]),
    );
  });

  it("shows the file's text as text, never as markup, only when asked", async () => {
    const core = seeded([makeInstruction({ preview: "<b>bold</b> & <script>x</script>" })]);
    const { user } = await openBehaviours(core);

    const preview = await screen.findByRole("button", { name: "Preview AGENTS.md" });
    expect(preview).toHaveAttribute("aria-expanded", "false");
    await user.click(preview);
    expect(within(fileRow("AGENTS.md")).getByText("<b>bold</b> & <script>x</script>")).toBeInTheDocument();
    expect(document.querySelector("b")).toBeNull();
  });

  it("marks a changed file, a masked secret and hidden characters, and cannot give an unavailable file", async () => {
    const core = seeded([
      makeInstruction({ path: "AGENTS.md", state: "changed", secret_like: true, hidden_characters: true }),
      makeInstruction({ path: "legacy/AGENTS.md", folder: "legacy", state: "unavailable", problem_text: "Too large", preview: null }),
    ]);
    await openBehaviours(core);

    const changed = await screen.findByRole("switch", { name: "Give AGENTS.md to agents" });
    const row = within(fileRow("AGENTS.md"));
    expect(row.getByText("Changed: switch on again to approve")).toBeInTheDocument();
    expect(row.getByText("Secret masked")).toBeInTheDocument();
    expect(row.getByText("Hidden characters")).toBeInTheDocument();
    expect(changed).not.toBeChecked();

    expect(screen.getByRole("switch", { name: "Give legacy/AGENTS.md to agents" })).toBeDisabled();
    expect(within(fileRow("legacy/AGENTS.md")).getByText("Too large")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Preview legacy/AGENTS.md" })).toBeDisabled();
  });

  it("says so when the project holds no instruction file", async () => {
    await openBehaviours(seeded([]));
    expect(await screen.findByText("No CLAUDE.md or AGENTS.md in this project.")).toBeInTheDocument();
  });

  it("asks for a project when none is connected", async () => {
    await openBehaviours(new FakeCore({ projects: [] }));
    expect(await screen.findByText("Connect a project to see its CLAUDE.md and AGENTS.md files.")).toBeInTheDocument();
  });
});

describe("Behaviours page: behaviours", () => {
  function seeded() {
    const alpha = makeAgent({ display_name: "alpha", project_id: PROJECT.project_id });
    const core = new FakeCore({ projects: [PROJECT], agents: [alpha] });
    core.behaviours = {
      behaviors: [
        {
          name: "patient",
          scope: { kind: "global", target: null },
          enabled: true,
          settings: [{ field: "retry.max_retries", value: "3" }],
        },
        {
          name: "reviewed",
          scope: { kind: "project", target: PROJECT.project_id },
          enabled: false,
          settings: [{ field: "review.required", value: "yes" }],
        },
      ],
      invalid: [{ index: 2, name: "typo", problem: "unknown field `retyr`" }],
      ignored_permissions: [],
      conflicts: [{ field: "retry.backoff_ms", level: "project", behaviors: ["a", "b"] }],
    };
    return core;
  }

  it("lists the behaviours with their settings and a switch, the invalid entries and the conflicts", async () => {
    const core = seeded();
    await openBehaviours(core);

    const list = await screen.findByRole("list", { name: "Behaviours" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
    expect(screen.getByRole("switch", { name: "Behaviour patient" })).toBeChecked();
    expect(screen.getByRole("switch", { name: "Behaviour reviewed" })).not.toBeChecked();
    expect(screen.getByText("2 behaviours")).toBeInTheDocument();
    expect(screen.getByRole("table", { name: "Behaviours that are not valid" })).toHaveTextContent("unknown field `retyr`");
    expect(screen.getByRole("status")).toHaveTextContent("Conflicting values for retry.backoff_ms: neither applies.");
    // No effective set any more: what applies to an agent is not listed here.
    expect(screen.queryByRole("table", { name: "Effective values" })).toBeNull();
  });

  it("turns a behaviour on through the Core", async () => {
    const core = seeded();
    const { user } = await openBehaviours(core);

    await user.click(await screen.findByRole("switch", { name: "Behaviour reviewed" }));
    await waitFor(() => expect(core.callsTo("setBehaviourEnabled")).toEqual([["reviewed", true]]));
  });

  it("says Cortex uses its defaults when there is no behaviour", async () => {
    await openBehaviours(new FakeCore());
    expect(await screen.findByText("No behaviours yet. Cortex uses its defaults.")).toBeInTheDocument();
  });
});
