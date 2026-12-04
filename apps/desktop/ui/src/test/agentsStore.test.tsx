import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto } from "../api/types";
import { FakeCore, deferred, errorDto, makeAgent } from "./fakeCore";
import { card, chatPane, openChat, openPage, renderApp, showDetails, inConsole } from "./renderApp";

/** The direct chat with the selected agent, in Chats (WIT-47). */
function consolePanel() {
  return chatPane();
}

/** The entry of an agent in the list of Chats: its name and the state the Core named. */
function chatEntry(name: string) {
  return within(screen.getByRole("navigation", { name: "Chats" })).getByRole("button", { name: new RegExp("^" + name + " ") });
}

/** The chat's header: the name of the selected agent and its state. */
function consoleHeader() {
  return within(consolePanel()).getByRole("heading", { name: "alpha" }).parentElement as HTMLElement;
}

describe("Agent state comes from the Core", () => {
  it("shows each Agent with the state the Core named", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "READY" }), makeAgent({ display_name: "beta", state: "CRASHED" })],
    });
    await renderApp(core);
    expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument();
    expect(within(card("beta")).getByRole("img", { name: "CRASHED" })).toBeInTheDocument();
  });

  it("updates the card on agent.state_changed without any user action", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);

    await act(async () => core.transition(alpha.agent_id, "STARTING"));
    expect(within(card("alpha")).getByRole("img", { name: "STARTING" })).toBeInTheDocument();
    await act(async () => core.transition(alpha.agent_id, "READY"));
    expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument();
  });

  it("discards a snapshot older than the one on screen", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    await renderApp(core);

    const stale: AgentDto = { ...alpha, state: "STARTING", updated_at: "2000-01-01T00:00:00Z" };
    core.getAgent = async () => stale;
    await act(async () =>
      core.emit("agent.state_changed", { agent_id: alpha.agent_id, from: "CREATED", to: "STARTING", reason: "late" }),
    );
    expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument();
    expect(within(card("alpha")).queryByRole("img", { name: "STARTING" })).toBeNull();
  });

  it("shows STARTING from the event while start is in flight, and READY only from the final snapshot", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const finish = deferred<AgentDto>();
    core.startAgent = async (agentId) => {
      core.transition(agentId, "STARTING");
      return finish.promise;
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    await waitFor(() => expect(within(chatEntry("alpha")).getByRole("img", { name: "STARTING" })).toBeInTheDocument());
    // The header names the state; the feed also notes the change.
    expect(within(consoleHeader()).getByText("STARTING")).toBeInTheDocument();
    expect(within(chatEntry("alpha")).queryByRole("img", { name: "READY" })).toBeNull();
    expect(inConsole("Start")).toBeDisabled();
    // Stop stays available while the Agent is STARTING: it cancels a start that hangs.
    expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();

    await act(async () => {
      core.transition(alpha.agent_id, "READY");
      finish.resolve(core.snapshot(alpha.agent_id));
    });
    expect(within(chatEntry("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Stop" })).toBeEnabled();
  });

  it("stops an Agent whose start is still in flight, and shows the interrupted start as a warning", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    const interruptedStart = deferred<AgentDto>();
    core.startAgent = async (agentId) => {
      core.transition(agentId, "STARTING");
      return interruptedStart.promise;
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));
    await waitFor(() => expect(within(chatEntry("alpha")).getByRole("img", { name: "STARTING" })).toBeInTheDocument());

    await user.click(screen.getByRole("button", { name: "Stop" }));
    expect(await within(chatEntry("alpha")).findByRole("img", { name: "STOPPED" })).toBeInTheDocument();
    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
    expect(screen.getByRole("button", { name: "Stop" })).toBeDisabled();

    await act(async () => interruptedStart.reject(errorDto("agent.state_conflict", "A stop interrupted the start")));
    expect(await within(consolePanel()).findByText("A stop interrupted the start")).toBeInTheDocument();
    expect(within(chatEntry("alpha")).getByRole("img", { name: "STOPPED" })).toBeInTheDocument();
    expect(inConsole("Start")).toBeEnabled();
  });

  it("stops a ready Agent and shows STOPPED", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(screen.getByRole("button", { name: "Stop" }));

    expect(await within(chatEntry("alpha")).findByRole("img", { name: "STOPPED" })).toBeInTheDocument();
    expect(core.callsTo("stopAgent")).toEqual([[alpha.agent_id]]);
  });

  it("shows a failed start in full and the Agent as FAILED with its last failure", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    core.startAgent = async (agentId) => {
      core.transition(agentId, "STARTING");
      core.transition(agentId, "FAILED", {
        last_failure: { code: "agent.start_failed", message: "claude exited with code 1" },
      });
      throw errorDto("agent.start_failed", "claude exited with code 1", {
        category: "integration",
        remediation: "Check that Claude Code is installed.",
        causes: ["exit status: 1"],
        correlation_id: "corr-77",
      });
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    const notice = await screen.findByRole("alert");
    // "claude exited with code 1" is wording for a report: the plain sentence of its category shows instead.
    expect(notice).toHaveTextContent("A tool Cortex relies on did not respond.");
    expect(notice).toHaveTextContent("Check that Claude Code is installed.");
    expect(notice).not.toHaveTextContent("claude exited with code 1");
    expect(notice).not.toHaveTextContent("agent.start_failed");
    expect(within(notice).queryByText("exit status: 1")).toBeNull();
    await showDetails(user, notice);
    expect(notice).toHaveTextContent("claude exited with code 1");
    expect(notice).toHaveTextContent("agent.start_failed");
    expect(notice).toHaveTextContent("corr-77");
    expect(within(notice).getByText("exit status: 1")).toBeInTheDocument();

    await waitFor(() => expect(within(chatEntry("alpha")).getByRole("img", { name: "FAILED" })).toBeInTheDocument());
    // The persisted failure and the command error are the same failure: one notice, not two.
    expect(screen.getAllByRole("alert")).toHaveLength(1);
    expect(inConsole("Start")).toBeEnabled();
    await openPage(user, "Agents");
    // The card says what the command that was just issued answered, in the same words as the console.
    expect(within(card("alpha")).getByText("A tool Cortex relies on did not respond.")).toBeInTheDocument();
    expect(within(card("alpha")).getByText("Check that Claude Code is installed.")).toBeInTheDocument();
    expect(within(card("alpha")).queryByText("claude exited with code 1")).toBeNull();
    expect(within(card("alpha")).queryByTitle(/agent\.start_failed/)).toBeNull();
  });

  it("renders agent.state_conflict as a neutral warning, not an error", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    core.startAgent = async () => {
      throw errorDto("agent.state_conflict", "Agent is already starting", { remediation: "Wait for it to be READY." });
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    const warning = await screen.findByRole("status");
    expect(warning).toHaveTextContent("Agent is already starting");
    expect(warning).toHaveTextContent("Check its state on the card, then try again.");
    expect(warning).not.toHaveTextContent("READY");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("turns a rejection that is not an ErrorDto into an ipc.failed communication error", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    core.startAgent = () => Promise.reject("socket closed");
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));

    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("socket closed");
    expect(notice).not.toHaveTextContent("ipc.failed");
    await showDetails(user, notice);
    expect(notice).toHaveTextContent("ipc.failed");
  });

  it("lets the user dismiss the error of the last command", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "CREATED" });
    const core = new FakeCore({ agents: [alpha] });
    core.startAgent = async () => {
      throw errorDto("agent.start_failed", "nope");
    };
    const { user } = await renderApp(core);
    await openChat(user, "alpha");
    await user.click(inConsole("Start"));
    await user.click(await screen.findByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });
});

describe("Agent events", () => {
  it("adds an Agent on agent.created and drops it, with its selection, on agent.removed", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);

    const beta = makeAgent({ display_name: "beta" });
    core.agents.push(beta);
    await act(async () => core.emit("agent.created", { agent_id: beta.agent_id }));
    await openChat(user, "beta");
    expect(within(consolePanel()).getByRole("heading", { name: "beta" })).toBeInTheDocument();

    core.agents = core.agents.filter((agent) => agent.agent_id !== beta.agent_id);
    await act(async () => core.emit("agent.removed", { agent_id: beta.agent_id }));
    expect(within(screen.getByRole("navigation", { name: "Chats" })).queryByRole("button", { name: /^beta / })).toBeNull();
    // With its agent gone, Chats shows the main group.
    expect(screen.getByRole("region", { name: "Main group" })).toBeInTheDocument();
  });

  it("ignores an event whose Agent is already gone (agent.not_found)", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    await renderApp(core);
    await act(async () => core.emit("agent.state_changed", { agent_id: "ghost", from: "READY", to: "STOPPED", reason: "x" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("reports any other failure to refresh an Agent, dismissibly", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    core.getAgent = async () => {
      throw errorDto("core.unavailable", "The Core stopped answering");
    };
    await act(async () =>
      core.emit("agent.state_changed", { agent_id: alpha.agent_id, from: "CREATED", to: "STARTING", reason: "x" }),
    );
    expect(await screen.findByRole("alert")).toHaveTextContent("The Core stopped answering");
    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("cancels the event subscription on unmount, even under StrictMode", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { unmount } = await renderApp(core, { strict: true });
    expect(core.listenerCount).toBe(11); // the agents, the processes, the MCP requests, the tasks, the hook runs, the settings, the collaboration, the events page, the main group, the code graphs and the conversations between agents
    unmount();
    expect(core.listenerCount).toBe(0);
  });
});

describe("initial load", () => {
  it("shows the Core error and retries on demand", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const listAgents = core.listAgents.bind(core);
    core.listAgents = async () => {
      throw errorDto("core.unavailable", "Could not read agents", { remediation: "Restart Cortex." });
    };
    const { user } = await renderApp(core, { awaitLoad: false });

    const notice = await screen.findByRole("alert");
    expect(notice).toHaveTextContent("Could not read agents");
    expect(notice).toHaveTextContent("Restart Cortex.");

    core.listAgents = listAgents;
    await user.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByRole("group", { name: "alpha" })).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
  });
});
