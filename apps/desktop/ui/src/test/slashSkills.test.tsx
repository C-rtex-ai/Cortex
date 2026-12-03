import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { triggerToken } from "../chatReferences";
import { expandSkillCalls, matchCommands, slashCommands } from "../skillCommands";
import { FakeCore, makeAgent, makeProject, makeSkill } from "./fakeCore";
import { chatPane, openChat, renderApp } from "./renderApp";

describe("skill commands", () => {
  const commands = slashCommands(
    [
      makeSkill({ name: "graft", description: "Index", content_path: "C:/p/.claude/skills/graft/SKILL.md" }),
      makeSkill({ name: "think", description: "Deep" }),
      makeSkill({ name: "graft", description: "A second copy" }),
    ],
    () => "cortex",
  );

  it("lists each name once, in name order", () => {
    expect(commands.map((command) => command.name)).toEqual(["graft", "think"]);
    expect(commands[0].description).toBe("Index");
  });

  it("finds a / at the start of a word only, up to the caret", () => {
    expect(triggerToken("/gr", 3, ["/"])).toEqual({ trigger: "/", start: 0, query: "gr" });
    expect(triggerToken("use /th", 7, ["/"])).toEqual({ trigger: "/", start: 4, query: "th" });
    expect(triggerToken("a/b", 3, ["/"])).toBeNull();
    expect(triggerToken("/gr then", 8, ["/"])).toBeNull();
    expect(triggerToken("/", 1, ["/"])).toEqual({ trigger: "/", start: 0, query: "" });
  });

  it("matches names that start with the query before those that only contain it", () => {
    const names = (query: string) => matchCommands(commands, query).map((command) => command.name);
    expect(names("")).toEqual(["graft", "think"]);
    expect(names("t")).toEqual(["think", "graft"]);
    expect(names("zzz")).toEqual([]);
  });

  it("tells the agent which files to read for each known /name, and leaves other text alone", () => {
    expect(expandSkillCalls("/graft fix it", commands)).toBe(
      "Use these skills for this instruction:\n- graft: read C:/p/.claude/skills/graft/SKILL.md and follow it\n\n/graft fix it",
    );
    expect(expandSkillCalls("no skills here /unknown", commands)).toBe("no skills here /unknown");
  });
});

describe("the / menu of the instruction field", () => {
  async function open() {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ projects: [makeProject({ name: "cortex" })], agents: [alpha] });
    core.skills = [
      makeSkill({ name: "graft", description: "Index of the repo", content_path: "C:/s/graft/SKILL.md" }),
      makeSkill({ name: "think-fable", description: "Careful method" }),
    ];
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    const panel = within(chatPane());
    const box = panel.getByRole("textbox", { name: "Instruction for alpha" });
    return { core, user, panel, box };
  }

  it("lists every skill when a / is typed, and filters as the name is typed", async () => {
    const { user, box } = await open();

    await user.type(box, "/");
    const menu = await screen.findByRole("listbox", { name: "Skills" });
    await waitFor(() => expect(within(menu).getAllByRole("option")).toHaveLength(2));

    await user.type(box, "thi");
    expect(within(menu).getAllByRole("option")).toHaveLength(1);
    expect(within(menu).getByText("/think-fable")).toBeInTheDocument();
  });

  it("puts the chosen skill in the field with Enter, and does not send", async () => {
    const { core, user, box } = await open();

    await user.type(box, "/gr");
    await screen.findByRole("listbox", { name: "Skills" });
    await user.keyboard("{Enter}");

    expect(box).toHaveValue("/graft ");
    expect(screen.queryByRole("listbox", { name: "Skills" })).toBeNull();
    expect(core.callsTo("sendToAgent")).toEqual([]);
  });

  it("sends the instruction with the file of the skill to read", async () => {
    const { core, user, panel, box } = await open();

    await user.type(box, "/gr");
    await screen.findByRole("listbox", { name: "Skills" });
    await user.keyboard("{Enter}");
    await user.type(box, "map the crates");
    await user.click(panel.getByRole("button", { name: "Send" }));

    await waitFor(() => expect(core.callsTo("sendToAgent")).toHaveLength(1));
    expect(core.callsTo("sendToAgent")[0][1]).toBe(
      "Use these skills for this instruction:\n- graft: read C:/s/graft/SKILL.md and follow it\n\n/graft map the crates",
    );
  });

  it("closes on Escape and opens again on the next keystroke", async () => {
    const { user, box } = await open();

    await user.type(box, "/");
    await screen.findByRole("listbox", { name: "Skills" });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox", { name: "Skills" })).toBeNull();

    await user.type(box, "g");
    expect(await screen.findByRole("listbox", { name: "Skills" })).toBeInTheDocument();
  });
});
