import { describe, expect, it } from "vitest";

import type { AgentState, InteractionMode, WorkPhaseId } from "../api/types";
import {
  NO_PHASE,
  PROGRESS_KNOWN_TITLE,
  PROGRESS_UNKNOWN_TITLE,
  TERMINAL_MODE_TITLE,
  phaseLabel,
  progressView,
  workView,
} from "../workPhase";
import { makeWork } from "./fakeCore";

/** Typed as a record so a phase the Core adds fails the compiler here until it has a label. */
const LABELS: Record<WorkPhaseId, string> = {
  unclassified: "Working",
  scoping: "Scoping",
  planning: "Planning",
  researching: "Researching",
  writing_code: "Writing code",
  running_commands: "Running commands",
  running_tests: "Running tests",
  reviewing: "Reviewing",
  fixing: "Fixing",
  awaiting_approval: "Awaiting approval",
  finished: "Done",
  blocked: "Blocked",
};

const live = { state: "READY" as AgentState, interaction: "structured" as InteractionMode };

describe("phase labels", () => {
  it.each(Object.entries(LABELS) as [WorkPhaseId, string][])("labels %s as %s", (phase, label) => {
    expect(phaseLabel(phase)).toBe(label);
    expect(workView(live, makeWork({ turn: "running", phase })).phase.label).toBe(label);
  });

  it("falls back to how the turn ended when there is no phase, else to a dash", () => {
    expect(workView(live, makeWork({ turn: "failed", phase: null })).phase.label).toBe("Turn failed");
    expect(workView(live, makeWork({ turn: "interrupted", phase: null })).phase.label).toBe("Interrupted");
    for (const turn of ["idle", "running", "completed"] as const) {
      expect(workView(live, makeWork({ turn, phase: null })).phase.label).toBe(NO_PHASE);
    }
    expect(NO_PHASE).toBe("—");
  });

  it("lets a phase win over the turn that reported it", () => {
    expect(workView(live, makeWork({ turn: "failed", phase: "blocked" })).phase.label).toBe("Blocked");
  });

  it("colours only Done as healthy and Blocked or Turn failed as failure", () => {
    const tone = (work: Parameters<typeof makeWork>[0]) => workView(live, makeWork(work)).phase.tone;
    expect(tone({ turn: "completed", phase: "finished" })).toBe("healthy");
    expect(tone({ turn: "running", phase: "blocked" })).toBe("failure");
    expect(tone({ turn: "failed", phase: null })).toBe("failure");
    expect(tone({ turn: "running", phase: "fixing" })).toBe("neutral");
    expect(tone({ turn: "interrupted", phase: null })).toBe("neutral");
  });

  it("says the phase in words for a screen reader, with a word for no phase", () => {
    expect(workView(live, makeWork({ phase: "running_tests" })).phase.speech).toBe("Phase: Running tests");
    expect(workView(live, makeWork()).phase.speech).toBe("Phase: none");
  });
});

describe("when the phase counts", () => {
  const stale = makeWork({
    revision: 4,
    turn: "running",
    phase: "writing_code",
    progress: { completed: 2, total: 5 },
  });

  it.each(["READY", "BUSY"] as const)("shows it while the Agent is %s", (state) => {
    expect(workView({ ...live, state }, stale).phase.label).toBe("Writing code");
    expect(workView({ ...live, state }, stale).progress.text).toBe("step 2/5");
  });

  it.each(["CREATED", "STARTING", "STOPPING", "STOPPED", "FAILED", "CRASHED"] as const)(
    "shows nothing stale while the Agent is %s",
    (state) => {
      expect(workView({ ...live, state }, stale).phase.label).toBe("—");
      expect(workView({ ...live, state }, stale).progress).toMatchObject({ text: "step —", known: null });
      expect(workView({ ...live, state }, makeWork({ turn: "failed" })).phase.label).toBe("—");
    },
  );

  it("shows nothing before the Core reported any work", () => {
    expect(workView(live, undefined).phase.label).toBe("—");
    expect(workView(live, undefined).progress.known).toBeNull();
  });

  it("reports nothing for a terminal-mode Agent, and says why", () => {
    const view = workView(
      { state: "READY", interaction: "terminal" },
      makeWork({ turn: "running", phase: "reviewing", progress: { completed: 1, total: 2 } }),
    );
    expect(view.phase).toMatchObject({ label: "—", title: TERMINAL_MODE_TITLE });
    expect(view.progress).toEqual({ text: "step —", known: null, title: TERMINAL_MODE_TITLE });
  });
});

describe("progress", () => {
  it("writes the steps the runtime marked done and the fraction of the bar", () => {
    expect(progressView({ completed: 1, total: 3 })).toEqual({
      text: "step 1/3",
      known: { completed: 1, total: 3, fraction: 1 / 3 },
      title: PROGRESS_KNOWN_TITLE,
    });
    expect(progressView({ completed: 0, total: 4 }).known?.fraction).toBe(0);
    expect(progressView({ completed: 4, total: 4 }).known?.fraction).toBe(1);
  });

  it("is unknown, never zero, when the runtime wrote no plan", () => {
    expect(progressView(null)).toEqual({ text: "step —", known: null, title: PROGRESS_UNKNOWN_TITLE });
  });

  it("treats a plan without steps as unknown and keeps the bar within its track", () => {
    expect(progressView({ completed: 0, total: 0 }).known).toBeNull();
    expect(progressView({ completed: 5, total: 3 })).toMatchObject({ text: "step 3/3", known: { fraction: 1 } });
  });
});
