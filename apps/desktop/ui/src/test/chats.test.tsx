import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, errorDto, makeAgent } from "./fakeCore";
import { card, chatPane, openChat, openPage, renderApp } from "./renderApp";

const group = () => within(screen.getByRole("region", { name: "Main group" }));
const messages = () => within(group().getByRole("list", { name: "Messages" }));

describe("Chats (WIT-47)", () => {
  it("is an area of the navigation, and the window has no console any more", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    expect(screen.queryByRole("complementary")).toBeNull();
    expect(screen.queryByRole("button", { name: /console/i })).toBeNull();
    await openPage(user, "Chats");
    expect(screen.getByRole("heading", { name: "Chats", level: 1 })).toBeInTheDocument();
    expect(group().getByText(/No messages yet/)).toBeInTheDocument();
  });

  it("sends the person's message to the group and shows it, mentions marked", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(group().getByRole("textbox", { name: "Message for the main group" }), "@alpha check the login{Enter}");

    expect(core.callsTo("postToGroup")).toEqual([["@alpha check the login"]]);
    const mine = await messages().findByRole("listitem", { name: "User" });
    expect(within(mine).getByText("You")).toBeInTheDocument();
    expect(within(mine).getByText("@alpha").tagName).toBe("STRONG");
    expect(group().getByRole("textbox", { name: "Message for the main group" })).toHaveValue("");
  });

  it("shows the agents' posts and their direct messages to each other as they arrive", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "READY" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.addGroupPost({ author_kind: "user", author_agent_id: null, author_name: "User", text: "Who knows the cause?" });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");
    expect(await messages().findByText("Who knows the cause?")).toBeInTheDocument();

    await act(async () => {
      core.addGroupPost({ author_kind: "agent", author_agent_id: alpha.agent_id, author_name: "alpha", text: "A stale token." });
      core.addGroupPost({
        author_kind: "agent",
        author_agent_id: alpha.agent_id,
        author_name: "alpha",
        to_agent_id: beta.agent_id,
        to_name: "beta",
        text: "Can you run the tests?",
      });
    });

    expect(await messages().findByText("A stale token.")).toBeInTheDocument();
    const direct = await messages().findByRole("listitem", { name: "alpha to beta" });
    expect(within(direct).getByText("→ beta · direct")).toBeInTheDocument();
    expect(messages().getAllByRole("listitem")).toHaveLength(3);
  });

  it("says who is working now", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");
    expect(group().getByText("Everyone sees every post")).toBeInTheDocument();

    await act(async () => core.reportWork(alpha.agent_id, "agent.phase_changed", { turn: "running", phase: "unclassified" }));

    expect(await group().findByText("alpha working…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "alpha READY working" })).toBeInTheDocument();
  });

  it("keeps the draft and shows why when the Core refuses the message", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.postToGroup = async () => {
      throw errorDto("group.payload_too_large", "The post has too many bytes");
    };
    const { user } = await renderApp(core);
    await openPage(user, "Chats");

    await user.type(group().getByRole("textbox", { name: "Message for the main group" }), "long text{Enter}");

    expect(await group().findByRole("alert")).toHaveTextContent("The post has too many bytes");
    expect(group().getByRole("textbox", { name: "Message for the main group" })).toHaveValue("long text");
  });
});

describe("Chats: the direct chat with an agent", () => {
  it("starts, sends to and stops the agent", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    const pane = () => within(chatPane());

    await user.click(pane().getByRole("button", { name: "Start" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "alpha READY" })).toBeInTheDocument());
    expect(core.callsTo("startAgent")).toEqual([[alpha.agent_id]]);

    await user.type(pane().getByRole("textbox", { name: "Instruction for alpha" }), "hello{Enter}");
    expect(core.callsTo("sendToAgent")).toEqual([[alpha.agent_id, "hello"]]);

    await user.click(pane().getByRole("button", { name: "Stop" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "alpha STOPPED" })).toBeInTheDocument());
    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
  });

  it("opens the Tasks screen from New task", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);
    await openChat(user, "alpha");

    await user.click(within(chatPane()).getByRole("button", { name: "New task" }));

    expect(await screen.findByRole("heading", { name: "Tasks" })).toBeInTheDocument();
  });

  it("reads the agent's output only while its chat is open", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));
    await act(async () => {});

    // Off Chats nothing reads the selected Agent's output (an idle card does not either).
    expect(core.callsTo("agentOutput")).toEqual([]);
    await openChat(user, "alpha");
    await waitFor(() => expect(core.callsTo("agentOutput")).toHaveLength(1));
  });
});
