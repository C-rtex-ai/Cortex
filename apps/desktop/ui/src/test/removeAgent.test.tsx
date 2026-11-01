import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";
import { renderApp } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

async function openBack(user: User, name: string) {
  await user.click(within(screen.getByRole("group", { name })).getByRole("button", { name: "Stats" }));
  return within(screen.getByRole("group", { name: `${name} details` }));
}

describe("Remove from the card", () => {
  it("asks for a second click, then removes the Agent and its card leaves the grid", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Remove" }));
    expect(core.callsTo("removeAgent")).toEqual([]);
    await user.click(back.getByRole("button", { name: "Cancel" }));
    expect(back.queryByRole("button", { name: "Confirm remove" })).toBeNull();
    expect(core.callsTo("removeAgent")).toEqual([]);

    await user.click(back.getByRole("button", { name: "Remove" }));
    await user.click(back.getByRole("button", { name: "Confirm remove" }));

    expect(core.callsTo("removeAgent")).toEqual([[alpha.agent_id]]);
    await waitFor(() => expect(screen.queryByRole("group", { name: "alpha details" })).toBeNull());
    expect(screen.queryByRole("group", { name: "alpha", hidden: true })).toBeNull();
    expect(core.agents).toEqual([]);
  });

  it("is unavailable on a running Agent and does not call the Core", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    const remove = back.getByRole("button", { name: "Remove" });
    expect(remove).toBeDisabled();
    expect(remove).toHaveAttribute("title", "Stop the agent to remove it.");
    await user.click(remove);
    expect(core.callsTo("removeAgent")).toEqual([]);
  });

  it("does not confirm a removal once the Agent is started again", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Remove" }));
    await user.click(back.getByRole("button", { name: "Start" }));
    await waitFor(() => expect(back.getByRole("button", { name: "Start" })).toBeDisabled());

    const confirm = back.getByRole("button", { name: "Confirm remove" });
    expect(confirm).toBeDisabled();
    expect(confirm).toHaveAttribute("title", "Stop the agent to remove it.");
    await user.click(confirm);
    expect(core.callsTo("removeAgent")).toEqual([]);
  });

  it("keeps the card and shows the Core's refusal when the removal is refused", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    core.removeAgent = async (agentId) => {
      core.calls.push({ method: "removeAgent", args: [agentId] });
      throw errorDto("agent.state_conflict", `Agent ${agentId} may have a live session`, {
        remediation: "Stop the agent first.",
      });
    };
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Remove" }));
    await user.click(back.getByRole("button", { name: "Confirm remove" }));

    await waitFor(() => expect(back.getByText("The agent is not in a state that allows that.")).toBeInTheDocument());
    expect(back.getByText("Stop the agent first.")).toBeInTheDocument();
    // The Core's sentence carries the agent's id: it is not shown by default.
    expect(back.queryByText(/may have a live session/)).toBeNull();
    expect(core.agents).toHaveLength(1);
    expect(back.getByRole("button", { name: "Confirm remove" })).toBeEnabled();
  });

  it("drops the card even when the Core's removal event never arrives", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "FAILED" });
    const core = new FakeCore({ agents: [alpha] });
    core.removeAgent = async (agentId) => {
      core.calls.push({ method: "removeAgent", args: [agentId] });
      core.agents = core.agents.filter((agent) => agent.agent_id !== agentId);
    };
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Remove" }));
    await user.click(back.getByRole("button", { name: "Confirm remove" }));

    await waitFor(() => expect(screen.queryByRole("group", { name: "alpha details" })).toBeNull());
    expect(core.agents).toEqual([]);
  });

  it("holds the card in Removing… until the Core answers", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const answer = deferred<void>();
    core.removeAgent = async (agentId) => {
      core.calls.push({ method: "removeAgent", args: [agentId] });
      await answer.promise;
      core.agents = core.agents.filter((agent) => agent.agent_id !== agentId);
    };
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Remove" }));
    await user.click(back.getByRole("button", { name: "Confirm remove" }));

    const removing = await back.findByRole("button", { name: "Removing…" });
    expect(removing).toBeDisabled();
    expect(back.getByRole("button", { name: "Cancel" })).toBeDisabled();

    answer.resolve();
    await waitFor(() => expect(screen.queryByRole("group", { name: "alpha details" })).toBeNull());
  });
});
