import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { mentions, triggerToken, withoutMention } from "../chatReferences";
import { FakeCore, makeAgent, makeObjective } from "./fakeCore";
import { chatPane, openChat, openPage, renderApp } from "./renderApp";

const group = () => within(screen.getByRole("region", { name: "Main group" }));
const messages = () => within(group().getByRole("list", { name: "Messages" }));
const groupField = () => group().getByRole("textbox", { name: "Message for the main group" });

describe("the tokens of the message field", () => {
  it("finds @ at the start of a word, up to the caret, only among the triggers asked for", () => {
    expect(triggerToken("ask @be", 7, ["/", "@"])).toEqual({ trigger: "@", start: 4, query: "be" });
    expect(triggerToken("see @src/lo", 11, ["@"])).toEqual({ trigger: "@", start: 4, query: "src/lo" });
    expect(triggerToken("a@b", 3, ["@"])).toBeNull();
    expect(triggerToken("ask @be", 7, ["/"])).toBeNull();
  });

  it("reads a mention as the Core does: any case, a whole name", () => {
    expect(mentions("hi @Alpha.", "alpha")).toBe(true);
    expect(mentions("hi @alphabet", "alpha")).toBe(false);
    expect(mentions("mail a@b", "b")).toBe(true);
    expect(withoutMention("hi @alpha please @Alpha", "alpha")).toBe("hi please ");
  });
});

describe("Chats: mentions, references and pictures", () => {
  it("offers the agents on @ and keeps the picked one as a mention the Core reads", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY", runtime_id: "codex" });
    const core = new FakeCore({ agents: [alpha, beta] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(groupField(), "ask @b");
    const menu = group().getByRole("listbox", { name: "Mentions" });
    expect(within(menu).getAllByRole("option").map((option) => option.textContent)).toEqual(["@betaagentcodex"]);
    await user.keyboard("{Enter}");
    expect(groupField()).toHaveValue("ask @beta ");
    const chips = group().getByRole("list", { name: "Mentions and references" });
    expect(within(chips).getByText("@beta")).toBeInTheDocument();

    await user.type(groupField(), "about it{Enter}");
    expect(core.callsTo("postToGroup")).toEqual([["ask @beta about it"]]);
    const mine = await messages().findByRole("listitem", { name: "User" });
    expect(within(mine).getByText("@beta").tagName).toBe("STRONG");
  });

  it("removes a mention from the text with its chip", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(groupField(), "hi @alpha please");
    await user.click(group().getByRole("button", { name: "Remove mention of alpha" }));

    expect(groupField()).toHaveValue("hi please");
  });

  it("offers agents, tasks and files on one @, and sends the picked tasks and files with the post", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "login-bot", state: "READY" })] });
    core.projectFiles = [
      { project_id: "project-1", project_name: "cortex", path: "src/login.rs" },
      { project_id: "project-1", project_name: "cortex", path: "README.md" },
    ];
    core.objectives = [makeObjective([{ task_id: "task-login", title: "Fix the login", status: "RUNNING" }])];
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(groupField(), "see @login");
    // The agents at once, then the tasks and the files once the search answers.
    await within(chatMenu()).findByRole("option", { name: /src\/login\.rs/ });
    expect(within(chatMenu()).getAllByRole("option").map((option) => option.textContent)).toEqual([
      "@login-botagentclaude-code",
      "Fix the logintaskRUNNING",
      "src/login.rsfilecortex",
    ]);
    await user.keyboard("{ArrowDown}{Enter}");
    await user.type(groupField(), "@login");
    await user.click(await within(chatMenu()).findByRole("option", { name: /src\/login\.rs/ }));
    // The `@query` of a task or file leaves the text; the picks show as chips.
    expect(groupField()).toHaveValue("see ");
    const chips = within(group().getByRole("list", { name: "Mentions and references" }));
    expect(chips.getByText("Fix the login")).toBeInTheDocument();
    expect(chips.getByText("src/login.rs")).toBeInTheDocument();

    await user.type(groupField(), "please{Enter}");

    expect(core.callsTo("postToGroup")).toEqual([
      [
        "see please",
        [
          { kind: "task", task_id: "task-login" },
          { kind: "file", project_id: "project-1", path: "src/login.rs" },
        ],
      ],
    ]);
    const mine = await messages().findByRole("listitem", { name: "User" });
    const references = within(within(mine).getByRole("list", { name: "References" }));
    expect(references.getByText("Fix the login")).toBeInTheDocument();
    expect(references.getByText("src/login.rs")).toBeInTheDocument();
    expect(group().queryByRole("list", { name: "Mentions and references" })).toBeNull();
  });

  it("sends the files and tasks of a direct instruction to the Core with it", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.projectFiles = [{ project_id: "project-1", project_name: "cortex", path: "src/app.ts" }];
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    const field = within(chatPane()).getByRole("textbox", { name: "Instruction for alpha" });

    await user.type(field, "fix @app");
    await user.click(await within(chatPane()).findByRole("option", { name: /src\/app\.ts/ }));
    await user.type(field, "now{Enter}");

    expect(core.callsTo("sendToAgent")).toEqual([
      [alpha.agent_id, "fix now", [{ kind: "file", project_id: "project-1", path: "src/app.ts" }]],
    ]);
  });

  it("shows the logos of up to four agents as the group's picture", async () => {
    const core = new FakeCore({ agents: ["a", "b", "c", "d"].map((name) => makeAgent({ display_name: name })) });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const entry = screen.getByRole("button", { name: /^Main group/ });
    expect(entry.querySelectorAll("img")).toHaveLength(4);
    expect(within(entry).queryByText("…")).toBeNull();
  });

  it("shows three logos and … as the group's picture past four agents", async () => {
    const core = new FakeCore({ agents: ["a", "b", "c", "d", "e"].map((name) => makeAgent({ display_name: name })) });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const entry = screen.getByRole("button", { name: /^Main group/ });
    expect(entry.querySelectorAll("img")).toHaveLength(3);
    expect(within(entry).getByText("…")).toBeInTheDocument();
  });

  it("draws an agent's posts as bubbles under its logo, one picture and name per run", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    for (const text of ["one", "two"]) {
      core.addGroupPost({ author_kind: "agent", author_agent_id: alpha.agent_id, author_name: "alpha", text });
    }
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const [first, second] = await messages().findAllByRole("listitem", { name: "alpha" });
    expect(first.querySelector("img")).not.toBeNull();
    expect(within(first).getByText("alpha")).toBeInTheDocument();
    expect(second.querySelector("img")).toBeNull();
    expect(within(second).queryByText("alpha")).toBeNull();
  });
});

describe("The collapsible sidebar", () => {
  it("collapses to its icons and expands again", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);
    const nav = screen.getByRole("navigation", { name: "Primary" });

    await user.click(within(nav).getByRole("button", { name: "Collapse sidebar" }));
    const expand = within(nav).getByRole("button", { name: "Expand sidebar" });
    expect(expand).toHaveAttribute("aria-expanded", "false");
    expect(nav.className).toMatch(/collapsed/);
    // The areas still open from the rail.
    await openPage(user, "Chats");
    expect(screen.getByRole("heading", { name: "Chats", level: 1 })).toBeInTheDocument();

    await user.click(expand);
    expect(within(nav).getByRole("button", { name: "Collapse sidebar" })).toHaveAttribute("aria-expanded", "true");
    expect(nav.className).not.toMatch(/collapsed/);
  });
});

describe("Chats: the work of an agent behind working…", () => {
  it("shows a working agent's commands and thinking on hover of working…, in the group and in the list", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "BUSY" });
    const core = new FakeCore({ agents: [alpha] });
    core.output.set(alpha.agent_id, [
      {
        seq: 0,
        stream: "event",
        at: null,
        text: JSON.stringify({ kind: "tool", call_id: "c1", tool: "execute", name: "Bash", target: "npm test" }),
      },
      { seq: 1, stream: "event", at: null, text: JSON.stringify({ kind: "reasoning", text: "Checking the token" }) },
    ]);
    const { user } = await renderApp(core);
    await openPage(user, "Chats");
    expect(screen.queryByRole("tooltip")).toBeNull();

    await user.hover(group().getByText("alpha working…"));
    const popover = within(await screen.findByRole("tooltip"));
    expect(await popover.findByText(/npm test/)).toBeInTheDocument();
    expect(popover.getByText(/Checking the token/)).toBeInTheDocument();
    await user.unhover(group().getByText("alpha working…"));
    await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());

    const entry = screen.getByRole("button", { name: "alpha BUSY working" });
    await user.hover(within(entry).getByText("working…"));
    expect(await within(await screen.findByRole("tooltip")).findByText(/npm test/)).toBeInTheDocument();
  });
});

function chatMenu(): HTMLElement {
  return group().getByRole("listbox", { name: "Mentions" });
}
