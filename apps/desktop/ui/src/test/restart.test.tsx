import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto, AgentState } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";
import { card, renderApp, showDetails } from "./renderApp";

type User = Awaited<ReturnType<typeof renderApp>>["user"];

const LIMIT = errorDto("resource.limit_reached", "6 of 6 process slots are in use", {
  remediation: "Stop another agent, or raise resources.max_active_processes in config.json.",
  correlation_id: "corr-limit",
});

function consolePanel() {
  return within(screen.getByRole("complementary", { name: "Agent console" }));
}

/** The console's header: the agent's name and its state (the feed also notes each change). */
function consoleHeader(name: string) {
  const heading = within(screen.getByRole("complementary", { name: "Agent console" })).getByRole("heading", { name });
  return within(heading.parentElement as HTMLElement);
}

async function openBack(user: User, name: string) {
  await user.click(within(card(name)).getByRole("button", { name: "Stats" }));
  return within(screen.getByRole("group", { name: `${name} details` }));
}

/** The Core refuses the start half of a restart: the Agent was stopped and stays STOPPED. */
function refuseRestart(core: FakeCore, agent: AgentDto) {
  core.restartAgent = async (agentId) => {
    core.calls.push({ method: "restartAgent", args: [agentId] });
    core.transition(agent.agent_id, "STOPPING");
    core.transition(agent.agent_id, "STOPPED");
    throw LIMIT;
  };
}

describe("Restart from the console", () => {
  it("restarts the selected Agent and shows the state the Core reports", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(consolePanel().getByRole("button", { name: "Restart" }));

    expect(core.callsTo("restartAgent")).toEqual([[alpha.agent_id]]);
    expect(core.callsTo("startAgent")).toEqual([]);
    expect(core.callsTo("stopAgent")).toEqual([]);
    await waitFor(() => expect(consoleHeader("alpha").getByText("READY")).toBeInTheDocument());
    expect(consolePanel().queryByRole("alert")).toBeNull();
  });

  it("restarts a STOPPED Agent too (the Core makes it a start)", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(consolePanel().getByRole("button", { name: "Restart" }));

    expect(core.callsTo("restartAgent")).toEqual([[alpha.agent_id]]);
    await waitFor(() => expect(consoleHeader("alpha").getByText("READY")).toBeInTheDocument());
  });

  it("explains why Restart is unavailable and does not call the Core", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "CREATED" })] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    const restart = consolePanel().getByRole("button", { name: "Restart" });
    expect(restart).toBeDisabled();
    expect(restart).toHaveAttribute("title", "Cannot restart an agent that is CREATED");
    await user.click(restart);
    expect(core.callsTo("restartAgent")).toEqual([]);
  });

  it("disables Start and Restart while the restart is in flight and follows the real state after", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const answer = deferred<void>();
    core.restartAgent = async (agentId) => {
      core.calls.push({ method: "restartAgent", args: [agentId] });
      await answer.promise;
      return core.snapshot(agentId);
    };
    const { user } = await renderApp(core);
    await user.click(card("alpha"));
    await user.click(consolePanel().getByRole("button", { name: "Restart" }));

    const restart = consolePanel().getByRole("button", { name: "Restart" });
    expect(restart).toBeDisabled();
    expect(restart).toHaveAttribute("title", "Waiting for the Core to finish the current command");
    expect(consolePanel().getByRole("button", { name: "Start" })).toBeDisabled();
    // Stop follows the state the Core reported (READY), as it does during a start: it cuts a hung restart short.
    expect(consolePanel().getByRole("button", { name: "Stop" })).toBeEnabled();
    await user.click(restart);
    expect(core.callsTo("restartAgent")).toHaveLength(1);

    await act(async () => answer.resolve());
    await waitFor(() => expect(consolePanel().getByRole("button", { name: "Restart" })).toBeEnabled());
  });

  it("shows the message, remediation and code of the Core when the restart is refused, with no fake success", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    refuseRestart(core, alpha);
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(consolePanel().getByRole("button", { name: "Restart" }));

    const notice = await consolePanel().findByRole("alert");
    expect(notice).toHaveTextContent("6 of 6 process slots are in use");
    // The config key is for a report: a plain next step stands in for it, and the details hold the Core's own words.
    expect(notice).toHaveTextContent("Stop one, then start this agent again.");
    expect(notice).not.toHaveTextContent("resources.max_active_processes");
    expect(notice).not.toHaveTextContent("resource.limit_reached");
    await showDetails(user, notice);
    expect(notice).toHaveTextContent("Stop another agent, or raise resources.max_active_processes in config.json.");
    expect(notice).toHaveTextContent("resource.limit_reached");
    expect(notice).toHaveTextContent("corr-limit");
    await waitFor(() => expect(consoleHeader("alpha").getByText("STOPPED")).toBeInTheDocument());
    expect(consoleHeader("alpha").queryByText("READY")).toBeNull();
    expect(consolePanel().getByRole("button", { name: "Start" })).toBeEnabled();
  });

  it("shows a restart refused by a stop in progress as a warning, not as a failure", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    core.restartAgent = async () => {
      throw errorDto("agent.state_conflict", "The agent is stopping", { remediation: "Try again when it is stopped." });
    };
    const { user } = await renderApp(core);
    await user.click(card("alpha"));

    await user.click(consolePanel().getByRole("button", { name: "Restart" }));

    const notice = await consolePanel().findByRole("status");
    expect(notice).toHaveTextContent("The agent is stopping");
    expect(notice).toHaveTextContent("Try again when it is stopped.");
  });
});

describe("Actions on the back of the card", () => {
  it("has Pause, Start, Stop, Restart and Edit enabled by the state", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    // Pause is real (ADR 0035): an idle READY agent can be held.
    expect(back.getByRole("button", { name: "Pause" })).toBeEnabled();
    // A live Agent cannot be edited: the Core refuses it, so the button says what to do.
    const edit = back.getByRole("button", { name: "Edit" });
    expect(edit).toBeDisabled();
    expect(edit).toHaveAttribute("title", "Stop the agent to edit it.");
    expect(back.getByRole("button", { name: "Start" })).toBeDisabled();
    expect(back.getByRole("button", { name: "Stop" })).toBeEnabled();
    expect(back.getByRole("button", { name: "Restart" })).toBeEnabled();
  });

  it.each<[AgentState, boolean, boolean, boolean]>([
    ["CREATED", true, false, false],
    ["STARTING", false, true, false],
    ["READY", false, true, true],
    ["STOPPING", false, false, false],
    ["STOPPED", true, false, true],
    ["FAILED", true, false, true],
    ["CRASHED", true, false, true],
  ])("in %s enables Start=%s, Stop=%s, Restart=%s", async (state, start, stop, restart) => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    expect(back.getByRole("button", { name: "Start" }).hasAttribute("disabled")).toBe(!start);
    expect(back.getByRole("button", { name: "Stop" }).hasAttribute("disabled")).toBe(!stop);
    expect(back.getByRole("button", { name: "Restart" }).hasAttribute("disabled")).toBe(!restart);
  });

  it("restarts from the back without selecting the card, and follows the state of the Core", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Restart" }));

    expect(core.callsTo("restartAgent")).toEqual([[alpha.agent_id]]);
    expect(screen.getByRole("group", { name: "alpha details" })).not.toHaveAttribute("aria-current");
    expect(consolePanel().getByText("Select an agent.")).toBeInTheDocument();
    await waitFor(() => expect(back.getByText("state").nextSibling).toHaveTextContent("READY"));
  });

  it("stops from the back through the Core", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Stop" }));

    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
    await waitFor(() => expect(back.getByText("state").nextSibling).toHaveTextContent("STOPPED"));
  });

  it("shows the refusal on the back, with the message and the remediation, while the card is not selected", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    refuseRestart(core, alpha);
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Restart" }));

    const notice = await back.findByRole("alert");
    expect(notice).toHaveTextContent("6 of 6 process slots are in use");
    expect(notice).toHaveTextContent("Stop one, then start this agent again.");
    expect(notice).not.toHaveTextContent("resource.limit_reached");
    await showDetails(user, notice);
    expect(notice).toHaveTextContent("Stop another agent, or raise resources.max_active_processes in config.json.");
    expect(notice).toHaveTextContent("resource.limit_reached");
    expect(back.getByText("state").nextSibling).toHaveTextContent("STOPPED");

    await user.click(within(notice).getByRole("button", { name: "Dismiss" }));
    expect(back.queryByRole("alert")).toBeNull();
  });

  it("disables the other actions of the Agent while one is in flight", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const answer = deferred<void>();
    core.startAgent = async (agentId) => {
      core.calls.push({ method: "startAgent", args: [agentId] });
      await answer.promise;
      return core.snapshot(agentId);
    };
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");

    await user.click(back.getByRole("button", { name: "Start" }));
    expect(back.getByRole("button", { name: "Start" })).toBeDisabled();
    expect(back.getByRole("button", { name: "Restart" })).toBeDisabled();

    await act(async () => answer.resolve());
    await waitFor(() => expect(back.getByRole("button", { name: "Restart" })).toBeEnabled());
  });
});
