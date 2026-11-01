import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { HookDto, HookRunDto } from "../api/types";
import { FakeCore, errorDto, makeAgent, makeProject } from "./fakeCore";
import { openConfig, renderApp } from "./renderApp";

async function open(core: FakeCore, name: "Hooks" | "Behaviours") {
  const rendered = await renderApp(core);
  await openConfig(rendered.user, name);
  await screen.findByRole("heading", { name });
  return rendered;
}

const cellsOf = (row: HTMLElement) => within(row).getAllByRole("cell").map((cell) => cell.textContent);

function rows(table: string): HTMLElement[] {
  return within(screen.getByRole("table", { name: table })).getAllByRole("row").slice(1);
}

function hook(overrides: Partial<HookDto> = {}): HookDto {
  return {
    name: "done-notify",
    scope: { kind: "global", target: null },
    enabled: true,
    trigger: "task.completed",
    order: 0,
    filter: [],
    action: { kind: "notify", text: "A task completed", agent_id: null, task_type: null, priority: null },
    timeout_ms: 10000,
    ...overrides,
  };
}

function run(overrides: Partial<HookRunDto> = {}): HookRunDto {
  return {
    at: "2026-10-17T15:00:00.000Z",
    hook: "done-notify",
    trigger: "task.completed",
    outcome: "executed",
    code: null,
    message: "A task completed",
    duration_ms: 3,
    origin: ["done-notify"],
    effect: null,
    ...overrides,
  };
}

describe("Hooks screen", () => {
  it("lists the hooks in their order with their action, scope, filter, timeout and state", async () => {
    const project = makeProject({ project_id: "project-1", name: "Cortex" });
    const alpha = makeAgent({ display_name: "alpha", project_id: "project-1" });
    const core = new FakeCore({ projects: [project], agents: [alpha] });
    core.hooks.hooks = [
      hook({ name: "first", order: -1, filter: [{ field: "task_type", value: "test" }] }),
      hook({
        name: "follow-up",
        scope: { kind: "project", target: "project-1" },
        trigger: "task.failed",
        action: { kind: "create_task", text: "Investigate", agent_id: alpha.agent_id, task_type: "analysis", priority: "high" },
        timeout_ms: 2500,
      }),
      hook({
        name: "ping",
        enabled: false,
        scope: { kind: "agent", target: alpha.agent_id },
        trigger: "agent.ready",
        action: { kind: "send_message", text: "hello", agent_id: alpha.agent_id, task_type: null, priority: null },
      }),
    ];

    await open(core, "Hooks");

    const [first, followUp, ping] = rows("Hooks");
    expect(cellsOf(first)).toEqual([
      "firstNotify: A task completed",
      "task.completed",
      "global",
      "-1",
      "task_type = test",
      "10000 ms",
      "enabled",
    ]);
    expect(cellsOf(followUp)).toEqual([
      "follow-upTask (analysis, high on alpha): Investigate",
      "task.failed",
      "project Cortex",
      "0",
      "—",
      "2500 ms",
      "enabled",
    ]);
    expect(cellsOf(ping).slice(0, 3)).toEqual(["pingMessage to alpha: hello", "agent.ready", "agent alpha"]);
    expect(cellsOf(ping)[6]).toBe("disabled");
    expect(screen.getByText("3 hooks")).toBeInTheDocument();
  });

  it("explains where hooks.json is when there are none, and lists the entries that are not valid", async () => {
    const core = new FakeCore();
    await open(core, "Hooks");
    expect(screen.getByText(/No hooks\. Add them to .*hooks\.json; Cortex reads it when it starts\./)).toBeInTheDocument();
    expect(screen.getByText("No hook has run since Cortex started.")).toBeInTheDocument();
    expect(screen.queryByRole("table", { name: "Hooks that are not valid" })).not.toBeInTheDocument();
  });

  it("shows the invalid entries with their position and reason", async () => {
    const core = new FakeCore();
    core.hooks.invalid = [
      { index: 1, name: "shell", problem: "unknown variant `run_command`" },
      { index: null, name: null, problem: "the file is not a valid record" },
    ];
    await open(core, "Hooks");

    expect(screen.getByText("No valid hooks. The entries listed below are not valid.")).toBeInTheDocument();
    expect(rows("Hooks that are not valid").map(cellsOf)).toEqual([
      ["#2", "shell", "unknown variant `run_command`"],
      ["file", "—", "the file is not a valid record"],
    ]);
  });

  it("lists the latest runs, newest first, with the result, duration and what they did", async () => {
    const core = new FakeCore();
    core.hooks.hooks = [hook()];
    core.hooks.runs = [
      run({
        hook: "follow-up",
        outcome: "failed",
        code: "hook.recursion_blocked",
        message: "the event was caused by this hook",
        duration_ms: 0,
        origin: ["follow-up"],
      }),
      run({ hook: "follow-up", message: null, effect: "task t-9", origin: ["a", "follow-up"] }),
      run(),
    ];
    await open(core, "Hooks");

    // A failed run has a second row under it, with the link that opens its code.
    const [blocked, blockedDetails, created, notified] = rows("Recent runs").map(cellsOf);
    expect(blockedDetails).toEqual(["Show details"]);
    expect(blocked.slice(1)).toEqual([
      "follow-up",
      "task.completed",
      "Blocked: it would trigger itself",
      "0 ms",
      "the event was caused by this hook",
    ]);
    expect(created.slice(1)).toEqual(["follow-up", "task.completed", "executed", "3 ms", "task t-9 · chain a → follow-up"]);
    expect(notified[5]).toBe("A task completed");
    // Only a failed run has a code, and it is not on the screen until someone asks for it.
    expect(screen.queryByText("hook.recursion_blocked")).toBeNull();
    expect(screen.getAllByRole("button", { name: "Show details" })).toHaveLength(1);
  });

  it("opens the code of a failed run from Show details", async () => {
    const core = new FakeCore();
    core.hooks.hooks = [hook()];
    core.hooks.runs = [run({ hook: "follow-up", outcome: "failed", code: "hook.timeout", message: "took too long" })];
    const { user } = await open(core, "Hooks");

    expect(within(screen.getByRole("table", { name: "Recent runs" })).getByText("Timed out")).toBeInTheDocument();
    expect(screen.queryByText("hook.timeout")).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText("hook.timeout")).toBeInTheDocument();
  });

  it("reads again when the Core announces a run", async () => {
    const core = new FakeCore();
    core.hooks.hooks = [hook()];
    await open(core, "Hooks");
    expect(screen.getByText("No hook has run since Cortex started.")).toBeInTheDocument();

    core.hooks.runs = [run()];
    act(() => core.emit("hook.executed", { hook: "done-notify" }));

    await waitFor(() => expect(rows("Recent runs")).toHaveLength(1));
  });

  it("shows why it could not read the hooks", async () => {
    const core = new FakeCore();
    core.listHooks = async () => {
      throw errorDto("core.not_ready", "The Core is DRAINING and does not accept commands");
    };
    const { user } = await open(core, "Hooks");
    // The Core's sentence names a state, so a plain one shows; the Core's words are behind Show details.
    expect(await screen.findByText("That did not work.")).toBeInTheDocument();
    expect(screen.queryByText(/DRAINING/)).toBeNull();
    await user.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText(/The Core is DRAINING/)).toBeInTheDocument();
  });
});

describe("Behaviours screen", () => {
  function seeded() {
    const project = makeProject({ project_id: "project-1", name: "Cortex" });
    const alpha = makeAgent({ display_name: "alpha", project_id: "project-1" });
    const core = new FakeCore({ projects: [project], agents: [alpha] });
    core.behaviours = {
      behaviors: [
        {
          name: "patient",
          scope: { kind: "global", target: null },
          enabled: true,
          settings: [
            { field: "retry.max_retries", value: "3" },
            { field: "idle.release_after_secs", value: "600 s" },
          ],
        },
        {
          name: "reviewed",
          scope: { kind: "project", target: "project-1" },
          enabled: false,
          settings: [{ field: "review.required", value: "yes" }],
        },
      ],
      invalid: [{ index: 2, name: "typo", problem: "unknown field `retyr`" }],
      ignored_permissions: [{ index: 0, name: "patient", requested: ["git.force_push", "allow"], critical: ["git.force_push"] }],
      conflicts: [{ field: "retry.backoff_ms", level: "project", behaviors: ["a", "b"] }],
    };
    core.effectiveBehaviours.set(alpha.agent_id, {
      agent_id: alpha.agent_id,
      review_enforced: false,
      settings: [
        { field: "retry.max_retries", value: "3", level: "global", behavior: "patient" },
        { field: "retry.backoff_ms", value: "5000 ms", level: "default", behavior: null },
        { field: "review.required", value: "yes", level: "project", behavior: "reviewed" },
      ],
    });
    return { core, alpha };
  }

  it("lists the behaviours with their settings, the invalid entries, the ignored permissions and the conflicts", async () => {
    const { core } = seeded();
    await open(core, "Behaviours");

    const [patient, reviewed] = rows("Behaviours").map(cellsOf);
    expect(patient).toEqual(["patient", "global", "retry.max_retries 3idle.release_after_secs 600 s", "enabled"]);
    expect(reviewed).toEqual(["reviewed", "project Cortex", "review.required yes", "disabled"]);
    expect(rows("Behaviours that are not valid").map(cellsOf)).toEqual([["#3", "typo", "unknown field `retyr`"]]);
    expect(rows("Permissions ignored").map(cellsOf)).toEqual([["patient", "git.force_push, allow", "git.force_push"]]);
    expect(rows("Conflicts").map(cellsOf)).toEqual([["retry.backoff_ms", "project", "a, b"]]);
    expect(screen.getByText("2 behaviours")).toBeInTheDocument();
  });

  it("shows what the behaviours decide for the chosen agent, with where each value comes from", async () => {
    const { core, alpha } = seeded();
    const { user } = await open(core, "Behaviours");
    expect(screen.getByText("Choose an agent to see what the behaviours decide for it.")).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText("Agent"), alpha.agent_id);

    await screen.findByRole("table", { name: "Effective values" });
    expect(rows("Effective values").map(cellsOf)).toEqual([
      ["retry.max_retries", "3", "global · patient"],
      ["retry.backoff_ms", "5000 ms", "default"],
      ["review.required", "yes", "project · reviewed"],
    ]);
    expect(screen.getByRole("status")).toHaveTextContent("Review is required but not applied yet");
    expect(core.calls.some((call) => call.method === "listBehaviours" && call.args[0] === alpha.agent_id)).toBe(true);
  });

  it("explains where behaviors.json is when there are none", async () => {
    const core = new FakeCore();
    await open(core, "Behaviours");
    expect(
      screen.getByText(
        /No behaviours yet\. Add them to the file behaviors\.json \(.*behaviors\.json\); Cortex reads it when it starts\./,
      ),
    ).toBeInTheDocument();
    expect(screen.queryByRole("table", { name: "Conflicts" })).not.toBeInTheDocument();
  });
});
