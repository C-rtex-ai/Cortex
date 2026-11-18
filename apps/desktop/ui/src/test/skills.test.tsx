import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { EffectiveSkillStatus, SkillDto } from "../api/types";
import { FakeCore, errorDto, makeAgent, makeEffectiveSkill, makeSkill } from "./fakeCore";
import { openConfig, renderApp } from "./renderApp";

async function openSkills(core: FakeCore) {
  const rendered = await renderApp(core);
  await openConfig(rendered.user, "Skills");
  await screen.findByRole("heading", { name: "Skills" });
  return rendered;
}

/** The row of the table `table` that holds `text`. */
function rowOf(table: string, text: string): HTMLElement {
  const found = within(screen.getByRole("table", { name: table }))
    .getAllByRole("row")
    .find((candidate) => within(candidate).queryByText(text) !== null);
  if (!found) throw new Error(`no row with ${text} in ${table}`);
  return found;
}

const cellsOf = (row: HTMLElement) => within(row).getAllByRole("cell").map((cell) => cell.textContent);

const OTHER_AGENT_ID = "0192a000-0000-7000-8000-0000000000aa";

/** One skill per state, scope and origin the table has to tell apart. */
function seed() {
  const alpha = makeAgent({ display_name: "alpha" });
  const core = new FakeCore({ agents: [alpha] });
  core.skills = [
    makeSkill({ skill_id: "global/review", name: "review", description: "Reviews a diff", version: "1.2.0", state: "enabled" }),
    makeSkill({
      skill_id: "global/style",
      name: "style",
      description: "House style",
      scope: { kind: "agent", target: OTHER_AGENT_ID },
    }),
    makeSkill({
      skill_id: "global/release",
      name: "release",
      description: "Release notes",
      version: "1.1.0",
      scope: { kind: "runtime", target: "claude-code" },
      state: "changed",
      approved_version: "1.0.0",
    }),
    makeSkill({
      skill_id: "project-1/lint",
      name: "lint",
      description: "Lint rules",
      origin: { kind: "project", project_id: "project-1" },
      scope: { kind: "project", target: OTHER_AGENT_ID },
    }),
    makeSkill({
      skill_id: "project-gone/orphan",
      name: "orphan",
      description: "Project no longer known",
      origin: { kind: "project", project_id: "project-gone" },
    }),
  ];
  return { core, alpha };
}

describe("Skills screen", () => {
  it("opens from the Configuration sidebar, replacing the other screens, and lists the skills of the Core", async () => {
    const { core } = seed();
    await openSkills(core);

    expect(screen.getByRole("button", { name: "Skills" })).toHaveAttribute("aria-current", "page");
    expect(screen.getByRole("button", { name: "Agents" })).not.toHaveAttribute("aria-current");
    expect(screen.queryByRole("heading", { name: "Agents" })).toBeNull();
    expect(screen.getByRole("button", { name: "Rescan" })).toBeInTheDocument();
    expect(await screen.findByText("5 skills")).toBeInTheDocument();
    // Nothing is read before the screen is opened, and no Agent is named for the table.
    expect(core.callsTo("listSkills")).toEqual([[null]]);
  });

  it("shows name, scope, version, origin and the three states, each with its action", async () => {
    const { core } = seed();
    await openSkills(core);
    await screen.findByText("5 skills");

    expect(screen.getAllByRole("columnheader").map((header) => header.textContent)).toEqual(
      expect.arrayContaining(["Name", "Scope", "Version", "Origin", "State"]),
    );
    expect(cellsOf(rowOf("Skills", "review"))).toEqual([
      "reviewReviews a diff",
      "global",
      "1.2.0",
      "global",
      "enabled",
      "Disable",
    ]);
    expect(cellsOf(rowOf("Skills", "style"))).toEqual([
      "styleHouse style",
      "agent 000000aa",
      "1.0.0",
      "global",
      "disabled",
      "Enable",
    ]);
    // A changed skill says which version was approved; it can be approved as it is now, or disabled without that.
    expect(cellsOf(rowOf("Skills", "release"))).toEqual([
      "releaseRelease notes",
      "runtime claude-code",
      "1.1.0",
      "global",
      "changed, approved 1.0.0",
      "ApproveDisable",
    ]);
    // The origin is the name of the Project the app holds, or its id when it holds none.
    expect(cellsOf(rowOf("Skills", "lint"))[3]).toBe("cortex");
    expect(cellsOf(rowOf("Skills", "orphan"))[3]).toBe("project-gone");
    // The full target stays in the tooltip.
    expect(within(rowOf("Skills", "style")).getByText("agent 000000aa")).toHaveAttribute("title", OTHER_AGENT_ID);
  });

  it("enables and disables a skill by its id, then lists again", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);
    await screen.findByText("5 skills");

    let reads = core.callsTo("listSkills").length;
    await user.click(screen.getByRole("button", { name: "Enable global/style" }));
    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/style", true]]));
    await waitFor(() => expect(core.callsTo("listSkills").length).toBeGreaterThan(reads));
    expect(await within(rowOf("Skills", "style")).findByText("enabled")).toBeInTheDocument();

    reads = core.callsTo("listSkills").length;
    await user.click(screen.getByRole("button", { name: "Disable global/style" }));
    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/style", true], ["global/style", false]]));
    await waitFor(() => expect(core.callsTo("listSkills").length).toBeGreaterThan(reads));
    expect(await within(rowOf("Skills", "style")).findByText("disabled")).toBeInTheDocument();
  });

  it("approves the new content of a changed skill", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);
    await screen.findByText("5 skills");

    await user.click(screen.getByRole("button", { name: "Approve global/release" }));

    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/release", true]]));
    const row = rowOf("Skills", "release");
    expect(await within(row).findByText("enabled")).toBeInTheDocument();
    expect(within(row).queryByText(/changed/)).toBeNull();
    expect(within(row).getByRole("button", { name: "Disable global/release" })).toBeInTheDocument();
  });

  it("disables a changed skill without approving its new content", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);
    await screen.findByText("5 skills");

    await user.click(screen.getByRole("button", { name: "Disable global/release" }));

    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/release", false]]));
    const row = rowOf("Skills", "release");
    expect(await within(row).findByText("disabled")).toBeInTheDocument();
    expect(within(row).getByRole("button", { name: "Enable global/release" })).toBeInTheDocument();
  });

  it("is refused by the Core when the folder changed after the listing, and shows the new state", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);
    await screen.findByText("5 skills");
    // Someone edits the skill after the screen listed it.
    const style = core.skills.find((skill) => skill.name === "style")!;
    style.fingerprint = "edited";
    style.version = "1.1.0";

    await user.click(screen.getByRole("button", { name: "Enable global/style" }));

    expect(await screen.findByText(/changed on disk since it was listed/)).toBeInTheDocument();
    expect(await within(rowOf("Skills", "style")).findByText("1.1.0")).toBeInTheDocument();
    expect(within(rowOf("Skills", "style")).getByText("disabled")).toBeInTheDocument();
  });

  it("shows the error of the Core when a change is refused, and keeps the state", async () => {
    const { core } = seed();
    core.setSkillEnabled = async () => {
      throw errorDto("skill.invalid_manifest", "The skill global/style is not valid", {
        remediation: "Fix its skill.json.",
      });
    };
    const { user } = await openSkills(core);
    await screen.findByText("5 skills");

    await user.click(screen.getByRole("button", { name: "Enable global/style" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The skill global/style is not valid");
    expect(alert).toHaveTextContent("Fix the skill's manifest file, then rescan.");
    expect(alert).not.toHaveTextContent("skill.json");
    expect(alert).not.toHaveTextContent("skill.invalid_manifest");
    await user.click(within(alert).getByRole("button", { name: "Show details" }));
    expect(alert).toHaveTextContent("Fix its skill.json.");
    expect(alert).toHaveTextContent("skill.invalid_manifest");
    expect(within(rowOf("Skills", "style")).getByText("disabled")).toBeInTheDocument();
    // The button is back for another try.
    expect(screen.getByRole("button", { name: "Enable global/style" })).toBeEnabled();

    await user.click(within(alert).getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("shows the error of the Core when the skills cannot be read", async () => {
    const core = new FakeCore();
    core.listSkills = async () => {
      throw errorDto("skill.scan_failed", "The skills folder cannot be read");
    };
    await openSkills(core);

    expect(await screen.findByRole("alert")).toHaveTextContent("The skills folder cannot be read");
    expect(screen.queryByText("Loading skills…")).toBeNull();
  });

  it("lists again on Rescan and shows what the Core finds now", async () => {
    const core = new FakeCore();
    const { user } = await openSkills(core);
    expect(await screen.findByText("0 skills")).toBeInTheDocument();

    core.skills = [makeSkill({ skill_id: "global/new", name: "new" })];
    await user.click(screen.getByRole("button", { name: "Rescan" }));

    expect(await screen.findByText("1 skill")).toBeInTheDocument();
    expect(cellsOf(rowOf("Skills", "new"))[0]).toContain("new");
    expect(core.callsTo("listSkills")).toEqual([[null], [null]]);
  });

  describe("not valid", () => {
    it("lists each folder with its problem, only when there is one", async () => {
      const { core } = seed();
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");
      expect(screen.queryByRole("heading", { name: "Not valid" })).toBeNull();

      core.invalidSkills = [
        {
          skill_id: "global/broken",
          origin: { kind: "global", project_id: null },
          folder: "C:/Users/tester/skills/broken",
          problem: "skill.json is missing",
        },
      ];
      await user.click(screen.getByRole("button", { name: "Rescan" }));

      expect(await screen.findByRole("heading", { name: "Not valid" })).toBeInTheDocument();
      expect(cellsOf(rowOf("Folders that are not valid skills", "C:/Users/tester/skills/broken"))).toEqual([
        "C:/Users/tester/skills/broken",
        "skill.json is missing",
      ]);
    });

    it("does not say that nothing was found when the only folders are not valid", async () => {
      const core = new FakeCore();
      core.invalidSkills = [
        {
          skill_id: "global/broken",
          origin: { kind: "global", project_id: null },
          folder: "C:/skills/broken",
          problem: "skill.json is missing",
        },
      ];
      await openSkills(core);

      expect(await screen.findByRole("heading", { name: "Not valid" })).toBeInTheDocument();
      expect(screen.getByText(/No valid skills/)).toBeInTheDocument();
      expect(screen.queryByText(/No skills found/)).toBeNull();
    });
  });

  describe("conflicts", () => {
    it("says what each kind means and names the skills and the affected agents", async () => {
      const { core, alpha } = seed();
      core.skillConflicts = [
        {
          name: "review",
          kind: "override",
          skill_ids: ["global/review", "project-1/review"],
          agent_ids: [alpha.agent_id],
        },
        { name: "style", kind: "ambiguous", skill_ids: ["global/style", "project-1/style"], agent_ids: [OTHER_AGENT_ID] },
      ];
      await openSkills(core);

      expect(await screen.findByRole("heading", { name: "Conflicts" })).toBeInTheDocument();
      const table = "Name conflicts";
      expect(cellsOf(rowOf(table, "review"))).toEqual([
        "review",
        "Override: the most specific scope is used",
        "global/review, project-1/review",
        "alpha",
      ]);
      // An Agent the app does not hold is named by its short id.
      expect(cellsOf(rowOf(table, "style"))).toEqual([
        "style",
        "Ambiguous: none is delivered until one is disabled",
        "global/style, project-1/style",
        "000000aa",
      ]);
    });

    it("is absent when there is no conflict", async () => {
      const { core } = seed();
      await openSkills(core);
      await screen.findByText("5 skills");

      expect(screen.queryByRole("heading", { name: "Conflicts" })).toBeNull();
    });
  });

  describe("effective set", () => {
    const STATUSES: [EffectiveSkillStatus, string[], string][] = [
      ["delivered", [], "Delivered"],
      ["disabled", [], "Disabled"],
      ["changed", [], "Changed since enabled"],
      ["incompatible_runtime", [], "Not written for this runtime"],
      ["overridden", ["project-1/x"], "Overridden by project-1/x"],
      ["ambiguous", ["a/x", "b/x"], "Ambiguous with a/x, b/x"],
      ["over_limit", [], "Over the limit of 32"],
      ["runtime_unsupported", [], "The runtime does not take skills"],
    ];

    function entry(status: EffectiveSkillStatus, related: string[]) {
      const skill: SkillDto = makeSkill({ skill_id: `global/${status}`, name: status });
      return makeEffectiveSkill(skill, { status, related_skill_ids: related });
    }

    it("asks for an agent first, then reads and lists the set of the chosen one", async () => {
      const { core, alpha } = seed();
      core.effectiveSkills.set(alpha.agent_id, {
        agent_id: alpha.agent_id,
        runtime_takes_skills: true,
        skills: STATUSES.map(([status, related]) => entry(status, related)),
      });
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");

      expect(screen.getByRole("heading", { name: "Effective set" })).toBeInTheDocument();
      expect(screen.getByText("Choose an agent to see which skills it receives.")).toBeInTheDocument();
      expect(screen.queryByRole("table", { name: "Effective set" })).toBeNull();

      await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

      await screen.findByRole("table", { name: "Effective set" });
      expect(core.callsTo("listSkills").at(-1)).toEqual([alpha.agent_id]);
      for (const [status, , words] of STATUSES) {
        expect(cellsOf(rowOf("Effective set", status))[3]).toBe(words);
      }
      expect(cellsOf(rowOf("Effective set", "delivered"))).toEqual(["delivered", "global", "1.0.0", "Delivered"]);
      expect(screen.queryByText(/The runtime of this agent/)).toBeNull();
    });

    it("says once, above the list, that the runtime takes no skills", async () => {
      const { core, alpha } = seed();
      core.effectiveSkills.set(alpha.agent_id, {
        agent_id: alpha.agent_id,
        runtime_takes_skills: false,
        skills: [entry("runtime_unsupported", []), entry("runtime_unsupported", [])].map((one, index) => ({
          ...one,
          skill_id: `global/${index}`,
          name: `skill-${index}`,
        })),
      });
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");
      await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

      const notice = await screen.findByText("The runtime of this agent does not take skills: none is delivered.");
      expect(screen.getAllByText(/The runtime of this agent/)).toHaveLength(1);
      const list = screen.getByRole("table", { name: "Effective set" });
      expect(notice.compareDocumentPosition(list) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
      expect(cellsOf(rowOf("Effective set", "skill-0"))[3]).toBe("The runtime does not take skills");
    });

    it("says so when no skill applies to the chosen agent", async () => {
      const { core, alpha } = seed();
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");

      await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

      expect(await screen.findByText("No skills apply to this agent.")).toBeInTheDocument();
      expect(screen.queryByRole("table", { name: "Effective set" })).toBeNull();
    });

    it("shows the error of the Core when the set cannot be read", async () => {
      const { core, alpha } = seed();
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");
      const list = core.listSkills.bind(core);
      core.listSkills = async (agentId) => {
        if (agentId !== null) throw errorDto("skill.agent_unreadable", "The effective set cannot be computed");
        return list(agentId);
      };

      await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), alpha.agent_id);

      expect(await screen.findByRole("alert")).toHaveTextContent("The effective set cannot be computed");
      expect(screen.queryByText("Loading the effective set…")).toBeNull();
    });

    it("goes back to no agent when the chosen one is removed", async () => {
      const { core, alpha } = seed();
      const { user } = await openSkills(core);
      await screen.findByText("5 skills");
      await user.selectOptions(screen.getByRole("combobox", { name: "Agent" }), alpha.agent_id);
      await screen.findByText("No skills apply to this agent.");

      core.agents = [];
      core.emit("agent.removed", { agent_id: alpha.agent_id });

      expect(await screen.findByText("No agents yet.")).toBeInTheDocument();
      expect(screen.getByRole("combobox", { name: "Agent" })).toHaveValue("");
      await waitFor(() => expect(core.callsTo("listSkills").at(-1)).toEqual([null]));
    });
  });

  describe("empty", () => {
    it("says that nothing was found and where to put a skill, with no invented rows", async () => {
      const core = new FakeCore();
      await openSkills(core);

      expect(
        await screen.findByText(
          "No skills found. Add a folder with a SKILL.md to the global skills folder (~\\AppData\\Local\\Cortex\\skills), to <project>/.claude/skills or to ~/.claude/skills.",
        ),
      ).toBeInTheDocument();
      expect(within(screen.getByRole("table", { name: "Skills" })).getAllByRole("row")).toHaveLength(1);
      expect(screen.queryByRole("heading", { name: "Not valid" })).toBeNull();
      expect(screen.queryByRole("heading", { name: "Conflicts" })).toBeNull();
    });
  });
});
