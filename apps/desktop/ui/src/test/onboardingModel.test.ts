import { describe, expect, it } from "vitest";

import type { OnboardingDto, RuntimeSetupDto } from "../api/types";
import {
  QUESTIONS,
  type AnswerView,
  answerView,
  describeAnswer,
  guideSteps,
  partStatus,
  progress,
  resumeIndex,
  savedValues,
  shouldAutoOpen,
} from "../onboarding/model";
import { makeAgent, makeSetupItem } from "./fakeCore";

function progressOf(overrides: Partial<OnboardingDto> = {}): OnboardingDto {
  return {
    answers: {},
    parts: { interview: "open", guide: "open", notifications: "open" },
    started: false,
    finished: false,
    remembered: true,
    ...overrides,
  };
}

function setupOf(...items: Parameters<typeof makeSetupItem>[0][]): RuntimeSetupDto {
  return { first_run: false, installing: false, runtimes: items.map((item) => makeSetupItem(item)) };
}

const ready = { runtime_id: "claude-code", status: "ready" } as const;

describe("the vocabulary", () => {
  // The Core refuses any other id (crates/cortex-infrastructure/src/onboarding.rs pins the same lists).
  it("is the closed list the Core accepts, and only the tools question takes several", () => {
    expect(QUESTIONS.map((spec) => [spec.id, spec.options.map((option) => option.id)])).toEqual([
      ["tools", ["claude-code", "codex", "opencode", "other"]],
      ["project_kind", ["existing", "new", "exploring"]],
      ["work_style", ["terminal", "console", "orchestrator"]],
    ]);
    expect(QUESTIONS.filter((spec) => spec.multiple).map((spec) => spec.id)).toEqual(["tools"]);
    expect(QUESTIONS.filter((spec) => spec.none).map((spec) => spec.id)).toEqual(["tools"]);
  });
});

describe("answers", () => {
  const tools = QUESTIONS[0];

  it("tells a skipped question from an empty answer from a question never reached", () => {
    const state = progressOf({
      answers: { tools: { state: "answered", values: [] }, project_kind: { state: "skipped" } },
    });

    expect(answerView(state, "tools")).toEqual({ kind: "answered", values: [] });
    expect(answerView(state, "project_kind")).toEqual({ kind: "skipped" });
    expect(answerView(state, "work_style")).toEqual({ kind: "unanswered" });
    expect(savedValues(state, "tools")).toEqual([]);
    expect(savedValues(state, "project_kind")).toBeNull();
    expect(savedValues(state, "work_style")).toBeNull();
    expect(savedValues(null, "tools")).toBeNull();

    expect(describeAnswer(tools, answerView(state, "tools"))).toBe("None of these yet");
    expect(describeAnswer(QUESTIONS[1], answerView(state, "project_kind"))).toBe("Skipped for now");
    expect(describeAnswer(QUESTIONS[2], answerView(state, "work_style"))).toBe("Not answered");
  });

  it("lists several choices in the order of the options, whatever order they were saved in", () => {
    const view: AnswerView = { kind: "answered", values: ["codex", "claude-code", "future-tool"] };
    expect(describeAnswer(tools, view)).toBe("Claude Code, Codex, future-tool");
  });

  it("resumes at the first question never reached, and a skipped one is not asked again on its own", () => {
    expect(resumeIndex(null)).toBe(0);
    expect(resumeIndex(progressOf())).toBe(0);
    expect(
      resumeIndex(progressOf({ answers: { tools: { state: "answered", values: ["codex"] } } })),
    ).toBe(1);
    expect(
      resumeIndex(
        progressOf({
          answers: { tools: { state: "skipped" }, project_kind: { state: "answered", values: ["new"] } },
        }),
      ),
    ).toBe(2);
    expect(
      resumeIndex(
        progressOf({
          answers: {
            tools: { state: "skipped" },
            project_kind: { state: "skipped" },
            work_style: { state: "skipped" },
          },
        }),
      ),
    ).toBe(QUESTIONS.length);
  });
});

describe("progress", () => {
  it("counts what the person did, and says it in words", () => {
    expect(progress(progressOf()).text).toBe("0 of 3 parts done");
    const some = progressOf({ parts: { interview: "done", guide: "skipped", notifications: "open" } });
    expect(progress(some)).toEqual({ handled: 2, total: 3, text: "1 of 3 parts done, 1 skipped" });
  });

  it("names the state of each part, an unfinished interview with answers being in progress", () => {
    const state = progressOf({
      answers: { tools: { state: "skipped" } },
      parts: { interview: "open", guide: "done", notifications: "skipped" },
    });
    expect(partStatus(state, "interview")).toBe("In progress");
    expect(partStatus(state, "guide")).toBe("Done");
    expect(partStatus(state, "notifications")).toBe("Skipped for now");
    expect(partStatus(progressOf(), "interview")).toBe("Not started");
    // A part with nothing to answer is not "started" by looking at it: its steps follow what Cortex sees.
    expect(partStatus(progressOf(), "guide")).toBe("Not finished");
    expect(partStatus(progressOf(), "notifications")).toBe("Not finished");
  });
});

describe("when the app opens on the guide", () => {
  it.each([
    ["a fresh install whose progress is kept", progressOf(), true, true],
    ["a guide the person began and left", progressOf({ started: true }), false, true],
    ["an install that already exists: not started, not first-run", progressOf(), false, false],
    ["a guide that is over", progressOf({ started: true, finished: true }), true, false],
    ["progress that cannot be kept: it could never be resumed", progressOf({ remembered: false }), true, false],
  ])("%s", (_name, state, firstRun, opens) => {
    expect(shouldAutoOpen(state, firstRun)).toBe(opens);
  });
});

describe("the steps of the guide", () => {
  const nothingSeen = { setup: null, agents: null };

  it("check what Cortex sees, and are only checking until it has seen", () => {
    expect(guideSteps(null, nothingSeen).map((step) => step.state)).toEqual(["checking", "checking", "checking"]);
  });

  it("are done only for what was observed, never because the guide was opened or finished", () => {
    const claimed = progressOf({ parts: { interview: "done", guide: "done", notifications: "done" }, finished: true });
    const steps = guideSteps(claimed, { setup: setupOf({ runtime_id: "claude-code" }), agents: [] });
    expect(steps.map((step) => step.state)).toEqual(["todo", "todo", "todo"]);
  });

  it("treat a CLI that still needs its sign-in as not ready", () => {
    const steps = guideSteps(null, {
      setup: setupOf({ runtime_id: "claude-code", status: "sign_in_required" }),
      agents: [],
    });
    expect(steps[0].state).toBe("todo");
    expect(steps[0].action).toEqual({ kind: "open-runtimes", label: "Open Runtimes" });
  });

  it("say which CLIs are ready", () => {
    const one = guideSteps(null, { setup: setupOf(ready), agents: [] })[0];
    expect(one).toMatchObject({ state: "done", text: "Claude Code is ready.", action: null });
    const two = guideSteps(null, { setup: setupOf(ready, { runtime_id: "codex", status: "ready" }), agents: [] })[0];
    expect(two.text).toBe("Claude Code, Codex are ready.");
  });

  it("follow the tools the person said they use, without claiming they are installed", () => {
    const setup = setupOf({ runtime_id: "claude-code" }, { runtime_id: "codex" });
    const said = progressOf({ answers: { tools: { state: "answered", values: ["codex", "other"] } } });
    const text = guideSteps(said, { setup, agents: [] })[0].text;
    expect(text).toContain("You use Codex.");
    expect(text).toContain("whether Cortex can find it");
    expect(text).not.toMatch(/installed|ready/);

    const none = progressOf({ answers: { tools: { state: "answered", values: [] } } });
    expect(guideSteps(none, { setup, agents: [] })[0].text).toBe(
      "You have none yet. Cortex can install one for you from Runtimes.",
    );
    const cannot = setupOf({ runtime_id: "claude-code", can_install: false });
    expect(guideSteps(none, { setup: cannot, agents: [] })[0].text).toBe(
      "You have none yet. Runtimes shows how to get one.",
    );
    // A skipped question changes nothing.
    const skipped = progressOf({ answers: { tools: { state: "skipped" } } });
    expect(guideSteps(skipped, { setup, agents: [] })[0].text).toContain("No agent CLI is ready yet");
  });

  it("point to the install that is already running", () => {
    const setup = { ...setupOf({ runtime_id: "claude-code" }), installing: true };
    expect(guideSteps(null, { setup, agents: [] })[0].text).toBe("An install is running. Runtimes shows its progress.");
  });

  it("word the first agent after the kind of project, and are done once an agent exists", () => {
    const text = (kind: string | null) =>
      guideSteps(
        kind ? progressOf({ answers: { project_kind: { state: "answered", values: [kind] } } }) : null,
        { setup: null, agents: [] },
      )[1].text;
    expect(text("existing")).toContain("folder of your project");
    expect(text("new")).toContain("create the folder the new project");
    expect(text("exploring")).toContain("experimenting");
    expect(text(null)).toContain("one running copy of the CLI");

    const one = guideSteps(null, { setup: null, agents: [makeAgent()] })[1];
    expect(one).toMatchObject({ state: "done", text: "1 agent in this workspace.", action: null });
    expect(guideSteps(null, { setup: null, agents: [makeAgent(), makeAgent()] })[1].text).toBe(
      "2 agents in this workspace.",
    );
  });

  it("send the person where they like to work once there is an agent to start", () => {
    const withStyle = (style: string | null) =>
      guideSteps(style ? progressOf({ answers: { work_style: { state: "answered", values: [style] } } }) : null, {
        setup: null,
        agents: [makeAgent({ state: "STOPPED" })],
      })[2];

    expect(withStyle("console").action).toEqual({ kind: "open-console", label: "Open Console" });
    expect(withStyle("orchestrator").action).toEqual({ kind: "open-orchestrator", label: "Open Orchestrator" });
    expect(withStyle("terminal")).toMatchObject({ action: null });
    expect(withStyle("terminal").text).toContain("terminal");
    expect(withStyle(null)).toMatchObject({ state: "todo", action: null });
  });

  it("are not started before there is an agent, and done only while an agent really runs", () => {
    expect(guideSteps(null, { setup: null, agents: [] })[2]).toMatchObject({
      state: "todo",
      text: "Add an agent first, then start it from its card.",
    });
    for (const state of ["READY", "BUSY"] as const) {
      expect(guideSteps(null, { setup: null, agents: [makeAgent({ state })] })[2].state).toBe("done");
    }
    for (const state of ["CREATED", "STARTING", "STOPPED", "FAILED", "CRASHED"] as const) {
      expect(guideSteps(null, { setup: null, agents: [makeAgent({ state })] })[2].state).toBe("todo");
    }
  });
});
