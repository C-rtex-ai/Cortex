import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, makeAgent, makeProcess } from "./fakeCore";
import { card, renderApp } from "./renderApp";

// The Processes page went in the redesign (WIT-61): each Agent's process is on its card.
describe("pid on the card back", () => {
  async function openBack(user: Awaited<ReturnType<typeof renderApp>>["user"], name: string) {
    await user.click(within(card(name)).getByRole("button", { name: "Stats" }));
    return within(screen.getByRole("group", { name: `${name} details` }));
  }

  const pidCell = (back: ReturnType<typeof within>) => back.getByText("pid").nextSibling;

  it("shows the pid of the process the Agent owns, and a dash when it has none", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const beta = makeAgent({ display_name: "beta", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha, beta] });
    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    const { user } = await renderApp(core);

    const alphaBack = await openBack(user, "alpha");
    await waitFor(() => expect(pidCell(alphaBack)).toHaveTextContent("4242"));
    const betaBack = await openBack(user, "beta");
    expect(pidCell(betaBack)).toHaveTextContent("—");
  });

  it("follows the Core by event: the pid appears with the process and goes with it", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    const back = await openBack(user, "alpha");
    expect(pidCell(back)).toHaveTextContent("—");

    core.processes = [makeProcess(alpha.agent_id, { pid: 4242 })];
    await act(async () => core.emit("process.started", { agent_id: alpha.agent_id }));
    await waitFor(() => expect(pidCell(back)).toHaveTextContent("4242"));

    core.processes = [];
    await act(async () => core.emit("process.exited", { agent_id: alpha.agent_id }));
    await waitFor(() => expect(pidCell(back)).toHaveTextContent("—"));
  });
});
