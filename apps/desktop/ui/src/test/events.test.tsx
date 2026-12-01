import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { EVENT_LIMIT } from "../state/EventsProvider";
import { FakeCore, makeAgent, makeObjective } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

const list = () => within(screen.getByRole("list", { name: "Events" }));

describe("Activity › Events (ADR 0045)", () => {
  it("is a page of Activity beside Processes, and says what it holds before anything arrives", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Events");

    expect(screen.getByRole("heading", { level: 1, name: "Events" })).toBeInTheDocument();
    expect(within(screen.getByRole("navigation", { name: "Activity pages" })).getByRole("button", { name: /^Processes/ })).toBeInTheDocument();
    expect(screen.getByText("No events yet. They appear here as agents, tasks and permissions change.")).toBeInTheDocument();
    expect(screen.getByText("0 events")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Clear" })).toBeDisabled();
    expect(screen.getByText(/Only what arrived while this window was open, the latest 200\./)).toBeInTheDocument();
  });

  it("lists what the Core announced, newest first, with the agent and the task by name", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [makeObjective([{ title: "Fix the slug", status: "RUNNING" }], { title: "Slug" })];
    const taskId = core.objectives[0].tasks[0].task_id;
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      core.emit("task.started", { task_id: taskId, agent_id: alpha.agent_id });
      core.emit("task.failed", { task_id: taskId });
      core.emit("some.future_event", {});
    });

    expect(await screen.findByText("3 events")).toBeInTheDocument();
    const rows = list().getAllByRole("listitem");
    expect(rows.map((row) => within(row).getByText(/Task started|Task failed|some\.future_event/).textContent)).toEqual([
      "some.future_event",
      "Task failed",
      "Task started",
    ]);
    expect(within(rows[2]).getByText("alpha · Fix the slug")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Fix the slug")).toBeInTheDocument();
  });

  it("shows a classified agent error as a problem, with what Cortex did next, and not the runtime's message (WIT-58)", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      core.emit("agent.error_reported", {
        agent_id: alpha.agent_id,
        error_kind: "rate_limited",
        http_status: 429,
        provider_code: "rate_limit_error",
        model: "opus",
        recovery: "switch_model",
        next_model: "sonnet",
        message: "RUNTIME-SAID-THIS",
      });
      core.emit("task.created", {});
    });

    expect(await list().findByText("Agent error")).toBeInTheDocument();
    expect(
      screen.getByText("rate_limited · HTTP 429 · rate_limit_error · model opus · retried on another model (sonnet)"),
    ).toBeInTheDocument();
    expect(screen.queryByText(/RUNTIME-SAID-THIS/)).toBeNull();
    await user.click(screen.getByRole("checkbox", { name: "Problems only" }));
    expect(list().getAllByRole("listitem")).toHaveLength(1);
  });

  it("keeps no payload: only the type and the correlation id are behind Show details", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      core.emit("message.sent", { text: "TOP-SECRET-TEXT", summary: "rm -rf everything" });
    });

    const row = within(await list().findByRole("listitem"));
    expect(row.getByText("Message sent")).toBeInTheDocument();
    await user.click(row.getByRole("button", { name: "Show details" }));
    expect(row.getByText("message.sent")).toBeInTheDocument();
    expect(row.getByText("corr-event")).toBeInTheDocument();
    expect(screen.queryByText(/TOP-SECRET-TEXT|rm -rf everything/)).toBeNull();
  });

  it("collects events while another page is open, and Clear empties the list without touching the Core", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);

    act(() => {
      core.emit("task.created", {});
    });
    await openPage(user, "Events");
    expect(await screen.findByText("1 event")).toBeInTheDocument();
    const calls = core.calls.length;

    await user.click(screen.getByRole("button", { name: "Clear" }));

    expect(screen.getByText("0 events")).toBeInTheDocument();
    expect(screen.getByText(/No events yet/)).toBeInTheDocument();
    expect(core.calls.length).toBe(calls);
  });

  it("keeps the latest events only, and says so", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    act(() => {
      for (let index = 0; index < EVENT_LIMIT + 5; index += 1) core.emit("task.created", {});
    });

    expect(await screen.findByText(`${EVENT_LIMIT} events`)).toBeInTheDocument();
    expect(list().getAllByRole("listitem")).toHaveLength(EVENT_LIMIT);
  });

  it("shows why it is empty when the window cannot hear the Core", async () => {
    const core = new FakeCore();
    core.onEvent = () => Promise.reject(new Error("no channel"));
    const { user } = await renderApp(core);
    await openPage(user, "Events");

    expect(await screen.findByText("This window cannot hear the Core's events, so none show here.")).toBeInTheDocument();
  });
});
