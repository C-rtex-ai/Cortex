import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { activityOf, agentTone, splitBlocks } from "../chatPresentation";
import { FakeCore, makeAgent, makeWork } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

const chats = () => within(screen.getByRole("navigation", { name: "Chats" }));

describe("Chat presentation (WIT-58)", () => {
  it("cuts a long answer only between Markdown blocks, never inside code", () => {
    const code = "```rust\n" + "let x = 1;\n".repeat(60) + "```";
    const prose = "A paragraph that explains the change in a few words. ".repeat(10).trim();
    const text = `${prose}\n\n${code}\n\n- one\n- two\n\n${prose}`;

    const blocks = splitBlocks(text, 700);

    expect(blocks.length).toBeGreaterThan(1);
    expect(blocks.some((block) => block.includes(code))).toBe(true);
    expect(blocks.join("\n\n").replace(/\s+/g, " ")).toBe(text.replace(/\s+/g, " "));
    expect(splitBlocks("short")).toEqual(["short"]);
  });

  it("says what an agent does from the phase its runtime reports, and nothing outside a turn", () => {
    const busy = (phase: NonNullable<Parameters<typeof makeWork>[0]>["phase"]) =>
      activityOf(makeAgent({ state: "BUSY" }), makeWork({ turn: "running", phase }))?.kind;
    expect(busy("running_commands")).toBe("tools");
    expect(busy("running_tests")).toBe("tools");
    expect(busy("writing_code")).toBe("typing");
    expect(busy("awaiting_approval")).toBe("waiting");
    expect(busy("planning")).toBe("thinking");
    expect(busy("unclassified")).toBe("thinking");
    expect(activityOf(makeAgent({ state: "READY" }), makeWork({ turn: "idle" }))).toBeNull();
    // Answering an instruction in a direct chat is a turn too.
    expect(activityOf(makeAgent({ state: "READY" }), makeWork({ turn: "running" }))?.kind).toBe("thinking");
  });

  it("gives each agent one tone, the same every time", () => {
    expect(agentTone("a")).toBe(agentTone("a"));
    expect(agentTone("agent-1")).not.toBe(agentTone("agent-2"));
  });
});

describe("Chats › Between agents (WIT-58)", () => {
  it("lists the pairs that wrote to each other and opens their conversation in order, live", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY", role: "orchestrator" });
    const gamma = makeAgent({ display_name: "gamma", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta, gamma] });
    core.sendAgentMessage({ from_agent_id: alpha.agent_id, to_agent_id: beta.agent_id, body: "Tests fail on login." });
    core.sendAgentMessage({
      from_agent_id: beta.agent_id,
      to_agent_id: alpha.agent_id,
      body: "Fix the **token** check.",
      topic: "decision",
    });
    core.sendAgentMessage({ from_agent_id: gamma.agent_id, to_agent_id: alpha.agent_id, body: "Not in this pair." });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(await chats().findByRole("button", { name: "alpha and beta, 2 messages" }));

    const conversation = within(await screen.findByRole("region", { name: "Conversation between alpha and beta" }));
    const list = within(await conversation.findByRole("list", { name: "Messages between agents" }));
    const rows = list.getAllByRole("listitem", { name: /to/ });
    expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual(["alpha to beta", "beta to alpha"]);
    expect(within(rows[1]).getByText("token").tagName).toBe("STRONG");
    expect(within(rows[1]).getByText("orchestrator")).toBeInTheDocument();
    expect(within(rows[1]).getByText("decision")).toBeInTheDocument();
    expect(conversation.queryByText("Not in this pair.")).toBeNull();

    act(() => {
      core.sendAgentMessage({ from_agent_id: alpha.agent_id, to_agent_id: beta.agent_id, body: "Done, tests pass." });
    });

    expect(await list.findByText("Done, tests pass.")).toBeInTheDocument();
    expect(conversation.getByText("3 messages")).toBeInTheDocument();
  });

  it("picks two agents that never wrote to each other and says so", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(chats().getByRole("button", { name: /Pick two agents/ }));
    const conversation = within(await screen.findByRole("region", { name: "Conversation between agents" }));
    expect(conversation.getByText("Pick two agents to read what they wrote to each other.")).toBeInTheDocument();
    await user.selectOptions(conversation.getByRole("combobox", { name: "and" }), beta.agent_id);

    expect(await screen.findByText("These two agents have not written to each other yet.")).toBeInTheDocument();
    expect(core.callsTo("readAgentConversation")).toEqual([[alpha.agent_id, beta.agent_id]]);
  });

  it("removes a removed agent's conversation and keeps it out of later refreshes", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const gamma = makeAgent({ display_name: "gamma", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta, gamma] });
    core.sendAgentMessage({ from_agent_id: alpha.agent_id, to_agent_id: beta.agent_id, body: "Remove with beta." });
    core.sendAgentMessage({ from_agent_id: alpha.agent_id, to_agent_id: gamma.agent_id, body: "Keep with gamma." });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.click(await chats().findByRole("button", { name: "alpha and beta, 1 message" }));
    expect(await screen.findByRole("region", { name: "Conversation between alpha and beta" })).toBeInTheDocument();

    core.agents = core.agents.filter((agent) => agent.agent_id !== beta.agent_id);
    await act(async () => core.emit("agent.removed", { agent_id: beta.agent_id }));

    expect(chats().queryByRole("button", { name: /alpha and beta/ })).toBeNull();
    expect(chats().getByRole("button", { name: "alpha and gamma, 1 message" })).toBeInTheDocument();
    expect(await screen.findByRole("region", { name: "Conversation between agents" })).toBeInTheDocument();

    await act(async () => {
      core.sendAgentMessage({ from_agent_id: gamma.agent_id, to_agent_id: alpha.agent_id, body: "Refresh remaining pair." });
    });

    expect(chats().queryByRole("button", { name: /alpha and beta/ })).toBeNull();
    expect(chats().getByRole("button", { name: "alpha and gamma, 2 messages" })).toBeInTheDocument();
  });

  it("shows who is taking a turn in the main group, with what it does", async () => {
    const alpha = makeAgent({
      display_name: "alpha",
      state: "BUSY",
      work: makeWork({ turn: "running", phase: "running_tests" }),
    });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    const group = within(screen.getByRole("region", { name: "Main group" }));
    const activity = within(group.getByRole("list", { name: "Activity" }));
    expect(activity.getByRole("listitem", { name: "alpha is running tools" })).toBeInTheDocument();
  });
});
