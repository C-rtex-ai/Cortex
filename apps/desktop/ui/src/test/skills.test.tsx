import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, errorDto, makeAgent, makeSkill } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// Skills (WIT-61): every skill found is on until the person turns it off; cards to search and switch.

async function openSkills(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Skills");
  await screen.findByRole("heading", { level: 1, name: "Skills" });
  return rendered;
}

const cardOf = (name: string) => within(screen.getByRole("list", { name: "Skills" })).getByRole("listitem", { name });

function seed() {
  const alpha = makeAgent({ display_name: "alpha" });
  const core = new FakeCore({ agents: [alpha] });
  core.skills = [
    makeSkill({ skill_id: "global/review", name: "review", description: "Reviews a diff", state: "enabled" }),
    makeSkill({ skill_id: "global/style", name: "style", description: "House style", state: "disabled" }),
    makeSkill({
      skill_id: "global/release",
      name: "release",
      description: "Release notes",
      version: "1.1.0",
      state: "changed",
      approved_version: "1.0.0",
    }),
  ];
  return { core, alpha };
}

describe("Skills page", () => {
  it("reads the skills when it opens and shows each as a card with its switch", async () => {
    const { core } = seed();
    await openSkills(core);

    expect(await screen.findByText("1 of 3 on")).toBeInTheDocument();
    expect(within(cardOf("review")).getByRole("switch", { name: "Skill review" })).toBeChecked();
    expect(within(cardOf("style")).getByRole("switch", { name: "Skill style" })).not.toBeChecked();
    expect(within(cardOf("review")).getByText("Reviews a diff")).toBeInTheDocument();
    expect(within(cardOf("review")).getByText("Global")).toBeInTheDocument();
    // No Agent is named: the page lists the skills, not what one agent is given.
    expect(core.callsTo("listSkills")).toEqual([[null]]);
  });

  it("turns a skill off and on through the Core", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);

    await user.click(await screen.findByRole("switch", { name: "Skill review" }));
    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/review", false]]));
    await user.click(screen.getByRole("switch", { name: "Skill style" }));
    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/review", false], ["global/style", true]]));
  });

  it("says when a skill changed after it was turned on, and Use it approves the new content", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);

    const release = within(await screen.findByRole("listitem", { name: "release" }));
    expect(release.getByText("Changed since you turned it on")).toBeInTheDocument();
    expect(release.getByRole("switch", { name: "Skill release" })).not.toBeChecked();
    await user.click(release.getByRole("button", { name: "Approve global/release" }));
    await waitFor(() => expect(core.callsTo("setSkillEnabled")).toEqual([["global/release", true]]));
  });

  it("finds a skill by its name or description", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);

    await user.type(await screen.findByRole("searchbox", { name: "Search skills" }), "house");
    expect(within(screen.getByRole("list", { name: "Skills" })).getAllByRole("listitem").map((card) => card.getAttribute("aria-label"))).toEqual([
      "style",
    ]);
    await user.clear(screen.getByRole("searchbox", { name: "Search skills" }));
    await user.type(screen.getByRole("searchbox", { name: "Search skills" }), "nothing");
    expect(screen.getByText("No skill matches “nothing”.")).toBeInTheDocument();
  });

  it("shows the error of the Core when a change is refused, and keeps the card", async () => {
    const { core } = seed();
    core.setSkillEnabled = async () => {
      throw errorDto("skill.changed_since_listed", "The skill changed after it was listed", { remediation: "Rescan." });
    };
    const { user } = await openSkills(core);

    await user.click(await screen.findByRole("switch", { name: "Skill style" }));
    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(cardOf("style")).toBeInTheDocument();
  });

  it("lists again on Rescan and shows the folders that are not skills", async () => {
    const { core } = seed();
    const { user } = await openSkills(core);
    await screen.findByText("1 of 3 on");

    core.invalidSkills = [
      {
        skill_id: "global/broken",
        origin: { kind: "global", project_id: null },
        folder: "C:/Users/tester/skills/broken",
        problem: "skill.json is missing",
      },
    ];
    await user.click(screen.getByRole("button", { name: "Rescan" }));

    const invalid = within(await screen.findByRole("region", { name: "Folders that are not valid skills" }));
    expect(invalid.getByText("C:/Users/tester/skills/broken")).toBeInTheDocument();
    expect(invalid.getByText(/skill\.json is missing/)).toBeInTheDocument();
  });

  it("names the clashes of a name, and the agents they touch", async () => {
    const { core, alpha } = seed();
    core.skillConflicts = [
      { name: "review", kind: "override", skill_ids: ["global/review", "project-1/review"], agent_ids: [alpha.agent_id] },
    ];
    await openSkills(core);

    const conflicts = await screen.findByRole("region", { name: "Name conflicts" });
    expect(conflicts).toHaveTextContent("review: the most specific one is used (alpha)");
  });

  it("says where to put a skill when there is none", async () => {
    await openSkills(new FakeCore());
    expect(await screen.findByText(/^No skills yet\. Add a folder with a SKILL\.md to /)).toBeInTheDocument();
  });

  it("does not say that nothing was found when the only folders are not valid", async () => {
    const core = new FakeCore();
    core.invalidSkills = [
      { skill_id: "global/broken", origin: { kind: "global", project_id: null }, folder: "C:/skills/broken", problem: "skill.json is missing" },
    ];
    await openSkills(core);
    expect(await screen.findByText("No valid skills. The folders below are not skills.")).toBeInTheDocument();
    expect(screen.queryByText(/No skills yet/)).toBeNull();
  });
});
