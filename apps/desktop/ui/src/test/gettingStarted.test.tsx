import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import type { OnboardingDto } from "../api/types";
import { FakeCore, errorDto, makeAgent, makeSetupItem } from "./fakeCore";

type User = ReturnType<typeof userEvent.setup>;

/** An install whose progress is kept on disk, as every real one is. */
function keptCore(onboarding: Partial<OnboardingDto> = {}): FakeCore {
  const core = new FakeCore();
  core.onboarding = { ...core.onboarding, remembered: true, ...onboarding };
  return core;
}

/** A workspace that was never set up: this is what a first launch sees. */
function neverSetUp(core: FakeCore): FakeCore {
  core.setup = { first_run: true, installing: false, runtimes: [makeSetupItem({ runtime_id: "claude-code" })] };
  return core;
}

function open(core: FakeCore) {
  const user = userEvent.setup();
  const view = render(<App client={core} />);
  return { user, ...view };
}

const writes = (core: FakeCore) => core.callsTo("updateOnboarding").map(([change]) => change);

async function save(user: User) {
  await user.click(screen.getByRole("button", { name: "Save and continue" }));
}

/** The guide as a first visit opens it, on the first question. */
async function openedOnFirstQuestion(core: FakeCore) {
  const rendered = open(neverSetUp(core));
  await screen.findByText("Question 1 of 3");
  return rendered;
}

describe("When the app opens on the guide", () => {
  it("opens on the guide, and not on Runtimes, at the first launch of a kept install", async () => {
    const core = neverSetUp(keptCore());
    open(core);

    expect(await screen.findByRole("heading", { name: "Welcome to Cortex" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Getting started" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Set up agent CLIs" })).not.toBeInTheDocument();
    expect(screen.getByText("0 of 3 parts done")).toBeInTheDocument();
    expect(screen.getByText("Question 1 of 3")).toBeInTheDocument();
    expect(writes(core), "looking at the guide saves nothing").toEqual([]);
  });

  it("leaves an install that already exists alone, with the guide one click away in Settings", async () => {
    const core = keptCore();
    const { user } = open(core);
    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Welcome to Cortex" })).not.toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Resume guide" })).not.toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: /^Settings/ }));
    const section = (await screen.findByRole("heading", { name: "Getting started" })).closest("section")!;
    expect(within(section).getByText("Not started.")).toBeInTheDocument();
    await user.click(within(section).getByRole("button", { name: "Start the guide" }));

    expect(await screen.findByRole("heading", { name: "Welcome to Cortex" })).toBeInTheDocument();
    expect(writes(core)).toEqual([]);
  });

  it("keeps the older first launch when the progress cannot be kept (a pinned data folder)", async () => {
    open(neverSetUp(new FakeCore()));

    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Welcome to Cortex" })).not.toBeInTheDocument();
  });

  it("falls back to the older first launch when the saved progress cannot be read, and does not hold the app back", async () => {
    const core = neverSetUp(keptCore());
    core.onboardingFails.read = errorDto("storage.corrupt_record", "Record onboarding is not valid");
    open(core);

    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
  });
});

describe("The interview", () => {
  it("walks every question, shows a summary of the answers and finishes", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);

    await user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await user.click(screen.getByRole("checkbox", { name: "Claude Code" }));
    await save(user);
    await screen.findByText("Question 2 of 3");
    await user.click(screen.getByRole("radio", { name: "A new project" }));
    await save(user);
    await screen.findByText("Question 3 of 3");
    await user.click(screen.getByRole("radio", { name: /By handing over tasks/ }));
    await save(user);

    const answers = await screen.findByLabelText("Your answers");
    expect(within(answers).getByText("Claude Code, Codex")).toBeInTheDocument();
    expect(within(answers).getByText("A new project")).toBeInTheDocument();
    expect(within(answers).getByText("By handing over tasks")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Finish interview" }));
    await waitFor(() => expect(core.onboarding.parts.interview).toBe("done"));
    expect(writes(core)).toEqual([
      { kind: "answer", question: "tools", values: ["codex", "claude-code"] },
      { kind: "answer", question: "project_kind", values: ["new"] },
      { kind: "answer", question: "work_style", values: ["orchestrator"] },
      { kind: "finish_part", part: "interview" },
    ]);
    // The next open part takes over by itself.
    expect(await screen.findByRole("list", { name: "First steps" })).toBeInTheDocument();
    expect(screen.getByText("1 of 3 parts done")).toBeInTheDocument();
  });

  it("tells skipping a question from saving an empty answer", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);

    // Nothing chosen: there is nothing to save, only to skip.
    expect(screen.getByRole("button", { name: "Save and continue" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Skip for now" }));
    await screen.findByText("Question 2 of 3");
    await user.click(screen.getByRole("button", { name: "Skip for now" }));
    await screen.findByText("Question 3 of 3");
    await user.click(screen.getByRole("button", { name: "Skip for now" }));

    const answers = await screen.findByLabelText("Your answers");
    expect(within(answers).getAllByText("Skipped for now")).toHaveLength(3);
    expect(core.onboarding.answers.tools).toEqual({ state: "skipped" });

    // Later: "none of these" is an answer of its own, and it is not the skip.
    await user.click(within(answers).getByRole("button", { name: "Answer: Which agent CLIs do you use?" }));
    await user.click(screen.getByRole("checkbox", { name: "None of these yet" }));
    await save(user);

    await screen.findByLabelText("Your answers");
    expect(core.onboarding.answers.tools).toEqual({ state: "answered", values: [] });
    expect(within(screen.getByLabelText("Your answers")).getByText("None of these yet")).toBeInTheDocument();
    expect(writes(core).at(-1)).toEqual({ kind: "answer", question: "tools", values: [] });
  });

  it("makes 'none of these' and the tools exclusive, and never saves a choice nobody made", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    const none = screen.getByRole("checkbox", { name: "None of these yet" });
    const codex = screen.getByRole("checkbox", { name: "Codex" });

    await user.click(codex);
    await user.click(none);
    expect(none).toBeChecked();
    expect(codex).not.toBeChecked();
    await user.click(codex);
    expect(none).not.toBeChecked();
    expect(codex).toBeChecked();
    await user.click(codex);
    expect(screen.getByRole("button", { name: "Save and continue" })).toBeDisabled();
    expect(writes(core)).toEqual([]);
  });

  it("goes back without losing what was saved, and keeps a saved answer when 'Next' is used", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    await user.click(screen.getByRole("checkbox", { name: "OpenCode" }));
    await save(user);
    await screen.findByText("Question 2 of 3");
    expect(screen.getByRole("button", { name: "Back" })).toBeEnabled();

    await user.click(screen.getByRole("button", { name: "Back" }));
    await screen.findByText("Question 1 of 3");
    expect(screen.getByRole("checkbox", { name: "OpenCode" })).toBeChecked();
    expect(screen.getByRole("button", { name: "Back" })).toBeDisabled();
    // An answered question offers "Next", which writes nothing, instead of a skip that could never replace it.
    expect(screen.queryByRole("button", { name: "Skip for now" })).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByText("Question 2 of 3");
    expect(core.onboarding.answers.tools).toEqual({ state: "answered", values: ["opencode"] });
    expect(writes(core)).toHaveLength(1);
  });

  it("can be answered from the keyboard alone", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    await user.click(screen.getByRole("button", { name: "Skip for now" }));
    await screen.findByText("Question 2 of 3");

    screen.getByRole("radio", { name: "A project I already have" }).focus();
    await user.keyboard(" ");
    expect(screen.getByRole("radio", { name: "A project I already have" })).toBeChecked();
    await user.keyboard("{Enter}");

    await screen.findByText("Question 3 of 3");
    expect(core.onboarding.answers.project_kind).toEqual({ state: "answered", values: ["existing"] });
  });

  it("keeps the answers when the whole interview is skipped, and picks up where it stopped when reopened", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    await user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await save(user);
    await screen.findByText("Question 2 of 3");

    await user.click(screen.getByRole("button", { name: "Skip the interview for now" }));
    await waitFor(() => expect(core.onboarding.parts.interview).toBe("skipped"));
    expect(core.onboarding.answers.tools).toEqual({ state: "answered", values: ["codex"] });

    const row = screen.getByRole("heading", { name: "Quick interview" }).closest("li")!;
    expect(within(row).getByText("Skipped for now")).toBeInTheDocument();
    await user.click(within(row).getByRole("button", { name: "Do it now: Quick interview" }));
    expect(await within(row).findByText("Question 2 of 3")).toBeInTheDocument();
  });
});

describe("Closing and reopening", () => {
  it("resumes where the person stopped, after the app was closed and opened again", async () => {
    const core = keptCore();
    const first = await openedOnFirstQuestion(core);
    await first.user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await save(first.user);
    await screen.findByText("Question 2 of 3");
    first.unmount();

    // The same Core, a new window: the progress is what the Core kept.
    open(neverSetUp(core));
    expect(await screen.findByRole("heading", { name: "Welcome back" })).toBeInTheDocument();
    expect(screen.getByText("Question 2 of 3")).toBeInTheDocument();
    expect(screen.getByText("0 of 3 parts done")).toBeInTheDocument();
  });

  it("resumes a guide the person began even when the workspace is not new", async () => {
    const core = keptCore({ started: true, answers: { tools: { state: "skipped" } } });
    open(core);

    expect(await screen.findByRole("heading", { name: "Welcome back" })).toBeInTheDocument();
    expect(screen.getByText("Question 2 of 3")).toBeInTheDocument();
  });

  it("does not open again once every part was done or skipped", async () => {
    const core = neverSetUp(
      keptCore({
        started: true,
        finished: true,
        parts: { interview: "done", guide: "skipped", notifications: "skipped" },
      }),
    );
    open(core);

    // The older first launch (the CLIs were never set up) still applies; the guide does not come back.
    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Welcome back" })).not.toBeInTheDocument();
  });

  it("leaves without changing anything, and offers to resume while it is not over", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    await user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await save(user);
    await screen.findByText("Question 2 of 3");
    const before = writes(core).length;

    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Processes" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Processes" })).toBeInTheDocument();
    await user.click(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("button", { name: "Agents" }));
    expect(writes(core)).toHaveLength(before);

    await user.click(await screen.findByRole("button", { name: "Resume guide" }));
    expect(await screen.findByText("Question 2 of 3")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Close" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(writes(core)).toHaveLength(before);
  });

  it("skips everything that is open for now, keeps the answers, and does not open again", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    await user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await save(user);
    await screen.findByText("Question 2 of 3");

    await user.click(screen.getByRole("button", { name: "Skip the rest for now" }));
    expect(await screen.findByRole("heading", { name: "You are all set" })).toBeInTheDocument();
    expect(core.onboarding.parts).toEqual({ interview: "skipped", guide: "skipped", notifications: "skipped" });
    expect(core.onboarding.answers.tools).toEqual({ state: "answered", values: ["codex"] });
    expect(screen.getByText("0 of 3 parts done, 3 skipped")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Back to Agents" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Resume guide" })).not.toBeInTheDocument();
  });
});

describe("When keeping the progress fails", () => {
  it("says why, keeps what the person chose, and goes on once the same step works", async () => {
    const core = keptCore();
    const { user } = await openedOnFirstQuestion(core);
    core.onboardingFails.write = errorDto("storage.write_failed", "The disk refused the write", {
      category: "integration",
    });

    await user.click(screen.getByRole("checkbox", { name: "Codex" }));
    await save(user);

    expect(await screen.findByRole("alert")).toBeInTheDocument();
    expect(screen.getByText("Question 1 of 3")).toBeInTheDocument();
    expect(screen.getByRole("checkbox", { name: "Codex" })).toBeChecked();
    expect(core.onboarding.started, "nothing was kept").toBe(false);

    core.onboardingFails.write = undefined;
    await save(user);
    expect(await screen.findByText("Question 2 of 3")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("alert")).not.toBeInTheDocument());
    expect(core.onboarding.answers.tools).toEqual({ state: "answered", values: ["codex"] });
  });

  it("offers to try again or start over when the saved progress cannot be read", async () => {
    const core = keptCore({ started: true });
    core.onboardingFails.read = errorDto("storage.corrupt_record", "Record onboarding is not valid", {
      category: "integration",
    });
    const { user } = open(core);
    await screen.findByRole("heading", { level: 1, name: "Agents" });

    await user.click(screen.getByRole("button", { name: /^Settings/ }));
    const section = (await screen.findByRole("heading", { name: "Getting started" })).closest("section")!;
    expect(within(section).getByText("Its progress could not be read.")).toBeInTheDocument();
    await user.click(within(section).getByRole("button", { name: "Start the guide" }));

    expect(await screen.findByText(/could not read the saved progress/)).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText(/could not read the saved progress/)).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Start over" }));
    expect(await screen.findByRole("heading", { name: "Welcome to Cortex" })).toBeInTheDocument();
    expect(writes(core)).toEqual([{ kind: "reset" }]);
  });
});

describe("The first steps", () => {
  async function onSteps(core: FakeCore) {
    const rendered = open(core);
    await rendered.user.click(await screen.findByRole("button", { name: "Skip the interview for now" }));
    await screen.findByRole("list", { name: "First steps" });
    return rendered;
  }

  it("say what is missing and do not claim a setup that did not happen", async () => {
    const core = neverSetUp(keptCore());
    await onSteps(core);

    const steps = within(screen.getByRole("list", { name: "First steps" }));
    expect(steps.getAllByText("To do")).toHaveLength(3);
    expect(steps.queryByText("Done")).not.toBeInTheDocument();
    expect(steps.getByText(/No agent CLI is ready yet/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Finish first steps" })).not.toBeInTheDocument();
  });

  it("send the person to the real Runtimes screen, offering the same first-run choice as before", async () => {
    const core = neverSetUp(keptCore());
    const { user } = await onSteps(core);

    await user.click(screen.getByRole("button", { name: "Open Runtimes" }));

    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Welcome to Cortex" })).not.toBeInTheDocument();
    expect(core.onboarding.parts.guide, "going there does not mark the step").toBe("open");
  });

  it("open the real New agent dialog", async () => {
    const core = neverSetUp(keptCore());
    const { user } = await onSteps(core);

    await user.click(screen.getByRole("button", { name: "New agent" }));

    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(core.onboarding.parts.guide).toBe("open");
  });

  it("follow what Cortex sees: done only when a CLI is ready, an agent exists and one runs", async () => {
    const core = neverSetUp(keptCore());
    core.setup = {
      first_run: true,
      installing: false,
      runtimes: [makeSetupItem({ runtime_id: "claude-code", status: "ready", can_install: false })],
    };
    core.agents = [makeAgent({ state: "READY", display_name: "alpha" })];
    const { user } = await onSteps(core);

    const steps = within(screen.getByRole("list", { name: "First steps" }));
    await waitFor(() => expect(steps.getAllByText("Done")).toHaveLength(3));
    expect(steps.getByText("Claude Code is ready.")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Finish first steps" }));
    await waitFor(() => expect(core.onboarding.parts.guide).toBe("done"));
  });
});

describe("The notices", () => {
  it("are the real preferences: saving one keeps every other setting as it was", async () => {
    const core = keptCore();
    core.preferences = { ...core.preferences, card_width: 400, card_height: 350, default_workspace: "D:\\Work" };
    const { user } = open(neverSetUp(core));
    await screen.findByText("Question 1 of 3");
    await user.click(screen.getByRole("button", { name: "Skip the interview for now" }));
    await user.click(await screen.findByRole("button", { name: "Skip the first steps for now" }));

    expect(await screen.findByText("Choose which notices Cortex shows in the window.")).toBeInTheDocument();
    await user.click(screen.getByRole("checkbox", { name: "A task fails" }));
    await waitFor(() => expect(core.callsTo("updatePreferences")).toHaveLength(1));

    expect(core.callsTo("updatePreferences")[0][0]).toEqual({
      notify_task_completed: true,
      notify_task_failed: false,
      notify_approval_required: true,
      default_workspace: "D:\\Work",
      card_width: 400,
      card_height: 350,
      launch_at_sign_in: false,
    });
    expect(writes(core).some((change) => (change as { kind: string }).kind === "answer")).toBe(false);

    await user.click(screen.getByRole("button", { name: "Done" }));
    expect(await screen.findByRole("heading", { name: "You are all set" })).toBeInTheDocument();
    expect(screen.getByText("1 of 3 parts done, 2 skipped")).toBeInTheDocument();
  });
});

describe("The whole guide", () => {
  it("can be finished from the first launch to the last part", async () => {
    const core = neverSetUp(keptCore());
    core.setup = {
      first_run: true,
      installing: false,
      runtimes: [makeSetupItem({ runtime_id: "claude-code", status: "ready", can_install: false })],
    };
    core.agents = [makeAgent({ state: "READY" })];
    const { user } = open(core);
    await screen.findByText("Question 1 of 3");

    await user.click(screen.getByRole("checkbox", { name: "Claude Code" }));
    await save(user);
    await user.click(await screen.findByRole("radio", { name: "A project I already have" }));
    await save(user);
    await user.click(await screen.findByRole("radio", { name: /From a console/ }));
    await save(user);
    await user.click(await screen.findByRole("button", { name: "Finish interview" }));

    await user.click(await screen.findByRole("button", { name: "Finish first steps" }));
    await user.click(await screen.findByRole("button", { name: "Done" }));

    expect(await screen.findByRole("heading", { name: "You are all set" })).toBeInTheDocument();
    expect(screen.getByText("3 of 3 parts done")).toBeInTheDocument();
    expect(core.onboarding).toMatchObject({
      started: true,
      finished: true,
      parts: { interview: "done", guide: "done", notifications: "done" },
    });
    await user.click(screen.getByRole("button", { name: "Back to Agents" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Resume guide" })).not.toBeInTheDocument();
  });
});
