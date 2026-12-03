import { act, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { EVENT_LIMIT } from "../state/EventsProvider";
import { FakeCore, makeAgent, makeObjective } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// The events are Control's "Recent activity" now (WIT-61): plain words, no payload, no details to open.

const activity = () => within(screen.getByRole("region", { name: "Recent activity" }));
const list = () => within(activity().getByRole("list", { name: "Events" }));
const whats = () => list().getAllByRole("listitem").map((row) => row.querySelector("span span")?.firstChild?.textContent);

describe("Control › Recent activity (ADR 0045, WIT-61)", () => {
  it("sits beside the requests, and says it is quiet before anything arrives", async () => {
    const { user } = await renderApp(new FakeCore());
    await openPage(user, "Control");

    expect(screen.getByRole("region", { name: "Requests" })).toBeInTheDocument();
    expect(activity().getByText("Quiet for now. What agents and tasks do shows up here.")).toBeInTheDocument();
    expect(activity().getByRole("button", { name: "Clear" })).toBeDisabled();
  });

  it("lists what the Core announced, newest first, with the agent and the task by name", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    core.objectives = [makeObjective([{ title: "Fix the slug", status: "RUNNING" }], { title: "Slug" })];
    const taskId = core.objectives[0].tasks[0].task_id;
    const { user } = await renderApp(core);
    await openPage(user, "Control");

    act(() => {
      core.emit("task.started", { task_id: taskId, agent_id: alpha.agent_id });
      core.emit("task.failed", { task_id: taskId });
      core.emit("some.future_event", {});
    });

    expect(await list().findByText("some.future_event")).toBeInTheDocument();
    expect(whats()).toEqual(["some.future_event", "Task failed", "Task started"]);
    const rows = list().getAllByRole("listitem");
    expect(within(rows[2]).getByText("alpha · Fix the slug")).toBeInTheDocument();
    expect(within(rows[1]).getByText("Fix the slug")).toBeInTheDocument();
  });

  it("folds a run of the same event into one row with a count, and leaves out the noisy ones", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Control");

    act(() => {
      core.emit("task.created", {});
      core.emit("task.created", {});
      core.emit("task.created", {});
      core.emit("agent.progress_changed", {});
    });

    expect(await list().findByText("×3")).toBeInTheDocument();
    expect(list().getAllByRole("listitem")).toHaveLength(1);
  });

  it("shows a classified agent error as a problem, with what Cortex did next, and not the runtime's message (WIT-58)", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await openPage(user, "Control");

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
      activity().getByText(/rate_limited · HTTP 429 · rate_limit_error · model opus · retried on another model \(sonnet\)/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/RUNTIME-SAID-THIS/)).toBeNull();
    await user.click(activity().getByRole("tab", { name: /^Problems/ }));
    expect(list().getAllByRole("listitem")).toHaveLength(1);
  });

  it("keeps no payload of an event", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Control");

    act(() => {
      core.emit("message.sent", { text: "TOP-SECRET-TEXT", summary: "rm -rf everything" });
    });

    expect(await list().findByText("Message sent")).toBeInTheDocument();
    expect(screen.queryByText(/TOP-SECRET-TEXT|rm -rf everything/)).toBeNull();
  });

  it("collects events while another page is open, and Clear empties the list without touching the Core", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);

    act(() => {
      core.emit("task.created", {});
    });
    await openPage(user, "Control");
    expect(await list().findByText("Task created")).toBeInTheDocument();
    const calls = core.calls.length;

    await user.click(activity().getByRole("button", { name: "Clear" }));

    expect(activity().getByText(/Quiet for now/)).toBeInTheDocument();
    expect(core.calls.length).toBe(calls);
  });

  it("keeps the latest events only", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await openPage(user, "Control");

    act(() => {
      for (let index = 0; index < EVENT_LIMIT + 5; index += 1) core.emit(index % 2 ? "task.created" : "task.started", {});
    });

    expect(await list().findAllByRole("listitem")).toHaveLength(EVENT_LIMIT);
  });

  it("shows why it is empty when the window cannot hear the Core", async () => {
    const core = new FakeCore();
    core.onEvent = () => Promise.reject(new Error("no channel"));
    const { user } = await renderApp(core);
    await openPage(user, "Control");

    expect(await activity().findByText("This window cannot hear the Core's events.")).toBeInTheDocument();
  });
});
