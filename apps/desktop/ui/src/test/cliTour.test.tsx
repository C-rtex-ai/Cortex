import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import type { OnboardingDto, RuntimeSetupDto } from "../api/types";
import { allInPlace, tourScreens } from "../onboarding/cliTour";
import { FakeCore, errorDto, makeAgent, makeSetupItem } from "./fakeCore";
import { openPage } from "./renderApp";

type User = ReturnType<typeof userEvent.setup>;

/** An install whose progress is kept on disk and whose workspace was never set up: a first launch. */
function firstLaunch(): FakeCore {
  const core = new FakeCore();
  core.onboarding = { ...core.onboarding, remembered: true };
  core.setup = { first_run: true, installing: false, runtimes: [makeSetupItem({ runtime_id: "claude-code" })] };
  return core;
}

/** What a person who finished every step would have: a CLI that is ready and an agent that runs. */
function everythingInPlace(): FakeCore {
  const core = firstLaunch();
  core.setup = {
    first_run: true,
    installing: false,
    runtimes: [makeSetupItem({ runtime_id: "claude-code", status: "ready", can_install: false })],
  };
  core.agents = [makeAgent({ state: "READY", display_name: "alpha" })];
  return core;
}

const updates = (core: FakeCore) => core.callsTo("updateOnboarding").map(([change]) => change as { kind: string });

/** A first launch: the tour opens by itself, on its first screen, over the guide. */
async function openTour(core: FakeCore) {
  const user = userEvent.setup();
  render(<App client={core} />);
  await screen.findByRole("heading", { name: "Every agent, one window" });
  return { user };
}

const heading = (name: string) => screen.findByRole("heading", { name });
const press = (user: User, name: string) => user.click(screen.getByRole("button", { name }));

describe("The tour screen", () => {
  it("is one step on the whole window: a title, a sentence, a picture, a way on and a way out, nothing more", async () => {
    await openTour(firstLaunch());

    const dialog = screen.getByRole("dialog", { name: "Every agent, one window" });
    expect(dialog).toHaveAccessibleDescription(/Cortex runs your agent CLIs as managed agents/);
    expect(within(dialog).queryByRole("list")).not.toBeInTheDocument();
    expect(within(dialog).queryByRole("navigation")).not.toBeInTheDocument();
    expect(within(dialog).getAllByRole("button").map((button) => button.getAttribute("aria-label") ?? button.textContent)).toEqual([
      "Leave the tour",
      "Start the tour",
      "Skip the tour",
    ]);
    expect(dialog.querySelector("svg[aria-hidden='true']")).not.toBeNull();
  });

  it("says where it is, in words and in a progress bar, and moves with the buttons and the arrow keys", async () => {
    const { user } = await openTour(firstLaunch());
    expect(screen.getByRole("progressbar", { name: "Tour progress" })).toHaveAttribute("aria-valuenow", "1");

    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    expect(screen.getByText("Step 2 of 5: Bring an agent CLI")).toBeInTheDocument();
    expect(screen.getByRole("progressbar", { name: "Tour progress" })).toHaveAttribute("aria-valuenow", "2");
    expect(screen.getByRole("button", { name: "Previous step" })).toBeInTheDocument();

    await user.keyboard("{ArrowLeft}");
    await heading("Every agent, one window");
    expect(screen.queryByRole("button", { name: "Previous step" })).not.toBeInTheDocument();

    await user.keyboard("{ArrowRight}");
    await heading("Bring an agent CLI");
    await press(user, "Previous step");
    await heading("Every agent, one window");
  });

  it("lets the pieces leave before the next step comes in, and goes straight there when motion is not wanted", async () => {
    const { user } = await openTour(firstLaunch());
    await press(user, "Start the tour");
    expect(document.querySelector("[data-phase='leaving']")).not.toBeNull();
    expect(screen.getByRole("heading", { name: "Every agent, one window" })).toBeInTheDocument();
    await heading("Bring an agent CLI");
    expect(document.querySelector("[data-phase='entering'][data-dir='fwd']")).not.toBeNull();

    await press(user, "Previous step");
    await heading("Every agent, one window");
    expect(document.querySelector("[data-phase='entering'][data-dir='back']")).not.toBeNull();
  });

  it("changes step at once for a person who asked for less motion", async () => {
    const original = window.matchMedia;
    window.matchMedia = ((query: string) => ({
      matches: query.includes("prefers-reduced-motion"),
      media: query,
      onchange: null,
      addEventListener() {},
      removeEventListener() {},
      addListener() {},
      removeListener() {},
      dispatchEvent: () => false,
    })) as typeof window.matchMedia;
    try {
      const { user } = await openTour(firstLaunch());
      await press(user, "Start the tour");
      expect(screen.getByRole("heading", { name: "Bring an agent CLI" })).toBeInTheDocument();
      expect(document.querySelector("[data-phase='leaving']")).toBeNull();
    } finally {
      if (original) window.matchMedia = original;
      else Reflect.deleteProperty(window, "matchMedia");
    }
  });
});

describe("The steps of the tour", () => {
  it("say what is missing, offer the real screen for it and let it wait, without marking anything", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await press(user, "Start the tour");

    await heading("Bring an agent CLI");
    expect(screen.getByText(/No agent CLI is ready yet/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Open Runtimes" })).toBeInTheDocument();
    await press(user, "Not now");

    await heading("Create your first agent");
    expect(screen.getByRole("button", { name: "New agent" })).toBeInTheDocument();
    await press(user, "Not now");

    await heading("Put it to work");
    expect(screen.getByText(/Add an agent first/)).toBeInTheDocument();
    await press(user, "Next");

    await heading("Almost there");
    expect(within(screen.getByRole("dialog")).getByText(/0 of 3 steps are in place/)).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Finish the tour" })).not.toBeInTheDocument();
    expect(core.onboarding.parts.guide, "walking through it marks nothing").toBe("open");
    expect(updates(core), "and saves nothing").toEqual([]);
  });

  it("send the person to the real Runtimes screen and leave the tour where it was", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");

    await press(user, "Open Runtimes");

    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    // Runtimes opens in the Settings window (WIT-61); the tour itself is gone.
    expect(screen.getAllByRole("dialog").map((dialog) => dialog.getAttribute("aria-label"))).toEqual(["Settings"]);
    expect(core.onboarding.parts.guide, "going there does not mark the step").toBe("open");
    expect(updates(core)).toEqual([]);
  });

  it("open the real New agent dialog", async () => {
    const core = firstLaunch();
    core.setup = {
      first_run: true,
      installing: false,
      runtimes: [makeSetupItem({ runtime_id: "claude-code", status: "ready", can_install: false })],
    };
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    await heading("Your CLI is ready");
    await press(user, "Next");
    await heading("Create your first agent");

    await press(user, "New agent");

    expect(await screen.findByRole("dialog")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Create your first agent" })).not.toBeInTheDocument();
    expect(core.onboarding.parts.guide).toBe("open");
  });

  it("come back to the step the person left at, from Resume guide", async () => {
    const { user } = await openTour(firstLaunch());
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    await press(user, "Open Runtimes");
    await screen.findByRole("heading", { name: "Set up agent CLIs" });
    await openPage(user, "Agents");

    // Nothing was saved, yet the tour was begun: Resume guide takes the person straight back to it.
    await user.click(await screen.findByRole("button", { name: "Resume guide" }));

    expect(await heading("Bring an agent CLI")).toBeInTheDocument();
  });

  it("follow what Cortex sees: each is done only for a CLI that is ready, an agent that exists and one that runs", async () => {
    const core = everythingInPlace();
    const { user } = await openTour(core);

    await press(user, "Start the tour");
    await heading("Your CLI is ready");
    expect(screen.getByText("Claude Code is ready.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Not now" }), "a step already in place has nothing to leave for later").not.toBeInTheDocument();
    await press(user, "Next");
    await heading("Your agent is in place");
    await press(user, "Next");
    await heading("Your agent is running");
    await press(user, "Next");
    await heading("You are set");
    expect(screen.getByText(/A CLI is ready, an agent exists and one is running/)).toBeInTheDocument();
    expect(core.onboarding.parts.guide).toBe("open");

    await press(user, "Finish the tour");

    await waitFor(() => expect(core.onboarding.parts.guide).toBe("done"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByText("1 of 3 parts done")).toBeInTheDocument();
  });
});

describe("Starting the tour again", () => {
  it("goes back to the first screen from any step, and saves nothing", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    expect(screen.queryByRole("button", { name: "Restart the tour" }), "there is nothing to restart yet").not.toBeInTheDocument();

    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    await press(user, "Not now");
    await heading("Create your first agent");

    await press(user, "Restart the tour");

    await heading("Every agent, one window");
    expect(screen.getByRole("progressbar", { name: "Tour progress" })).toHaveAttribute("aria-valuenow", "1");
    expect(document.querySelector("[data-phase='entering'][data-dir='back']")).not.toBeNull();
    expect(screen.queryByRole("button", { name: "Restart the tour" })).not.toBeInTheDocument();
    expect(updates(core)).toEqual([]);
    expect(core.onboarding.parts.guide).toBe("open");
  });

  it("is offered on the last screen, in place of a skip, and leaves a finished tour as it was", async () => {
    const core = everythingInPlace();
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    for (const title of ["Your CLI is ready", "Your agent is in place", "Your agent is running"]) {
      await heading(title);
      await press(user, "Next");
    }
    await heading("You are set");
    expect(screen.getAllByRole("button", { name: "Restart the tour" }), "one control, not two").toHaveLength(1);

    await press(user, "Restart the tour");

    await heading("Every agent, one window");
    expect(core.onboarding.parts.guide, "starting again does not finish or skip anything").toBe("open");
    expect(updates(core)).toEqual([]);
  });

  it("starts the next time from the first screen once the tour was restarted", async () => {
    const { user } = await openTour(firstLaunch());
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    await press(user, "Restart the tour");
    await heading("Every agent, one window");

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    await user.click(screen.getByRole("button", { name: "Open: First steps" }));
    await user.click(screen.getByRole("button", { name: "Take the tour" }));

    expect(await heading("Every agent, one window")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Resume guide" })).not.toBeInTheDocument();
  });
});

describe("When the tour opens by itself", () => {
  it("is the first thing a first launch shows, with the guide waiting under it", async () => {
    const core = firstLaunch();
    const user = userEvent.setup();
    render(<App client={core} />);

    expect(await screen.findByRole("dialog", { name: "Every agent, one window" })).toBeInTheDocument();
    expect(updates(core), "opening it saves nothing").toEqual([]);

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(screen.getByRole("heading", { name: "Welcome to Cortex" })).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Set up agent CLIs" })).not.toBeInTheDocument();
  });

  it("does not come back once the person skipped or finished it, and the guide opens alone", async () => {
    const core = firstLaunch();
    core.onboarding = {
      ...core.onboarding,
      started: true,
      parts: { ...core.onboarding.parts, guide: "skipped" },
    };
    render(<App client={core} />);

    expect(await screen.findByRole("heading", { name: "Welcome back" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("is left out of an install that already exists and of one whose progress cannot be kept", async () => {
    const existing = new FakeCore();
    existing.onboarding = { ...existing.onboarding, remembered: true };
    const { unmount } = render(<App client={existing} />);
    expect(await screen.findByRole("heading", { level: 1, name: "Agents" })).toBeInTheDocument();
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    unmount();

    const pinned = new FakeCore();
    pinned.setup = { first_run: true, installing: false, runtimes: [makeSetupItem({ runtime_id: "claude-code" })] };
    render(<App client={pinned} />);
    expect(await screen.findByRole("heading", { name: "Set up agent CLIs" })).toBeInTheDocument();
    expect(screen.getAllByRole("dialog").map((dialog) => dialog.getAttribute("aria-label"))).toEqual(["Settings"]);
  });
});

describe("The questions of the tour", () => {
  it("are asked with the first steps, saved as soon as an option is pressed, and reword the step", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    // The guide under the tour asks the same questions in its own part; these are the tour's.
    const tour = () => within(screen.getByRole("dialog"));
    expect(within(screen.getByRole("dialog")).queryByRole("group"), "the welcome asks nothing").not.toBeInTheDocument();
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    expect(tour().getByRole("group", { name: "Which agent CLIs do you use?" })).toBeInTheDocument();

    await user.click(tour().getByRole("button", { name: "Claude Code" }));
    await waitFor(() => expect(tour().getByRole("button", { name: "Claude Code" })).toHaveAttribute("aria-pressed", "true"));
    expect(updates(core)).toEqual([{ kind: "answer", question: "tools", values: ["claude-code"] }]);
    expect(await tour().findByText(/You use Claude Code/)).toBeInTheDocument();

    // Releasing the last option would save "none of these", which has to be chosen: nothing is sent.
    await user.click(tour().getByRole("button", { name: "Claude Code" }));
    expect(updates(core)).toHaveLength(1);

    await press(user, "Not now");
    await heading("Create your first agent");
    expect(tour().getByRole("group", { name: "What will you start with?" })).toBeInTheDocument();
    await press(user, "Not now");
    await heading("Put it to work");
    expect(tour().getByRole("group", { name: "How do you want to work with agents?" })).toBeInTheDocument();
  });
});

describe("Open Chats", () => {
  it("leads into the guided tour", async () => {
    const core = firstLaunch();
    core.agents = [makeAgent({ display_name: "alpha" })];
    core.onboarding = { ...core.onboarding, answers: { work_style: { state: "answered", values: ["orchestrator"] } } };
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    await press(user, "Not now");
    await heading("Your agent is in place");
    await press(user, "Next");
    await heading("Put it to work");

    await press(user, "Open Chats");

    expect(await screen.findByRole("dialog", { name: "Agents" })).toBeInTheDocument();
  });
});

describe("Leaving the tour", () => {
  it("skips only the tour from its first screen, and keeps it for later", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);

    await press(user, "Skip the tour");

    await waitFor(() => expect(core.onboarding.parts.guide).toBe("skipped"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(core.onboarding.parts.interview, "the other parts are left as they were").toBe("open");
    expect(core.onboarding.parts.notifications).toBe("open");
    expect(updates(core)).toEqual([{ kind: "skip_part", part: "guide" }]);
    expect(await screen.findByRole("heading", { name: "Welcome back" })).toBeInTheDocument();
  });

  it("changes nothing with Escape or the cross, and then reopens on the same screen", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    await heading("Bring an agent CLI");
    const before = updates(core).length;

    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(updates(core)).toHaveLength(before);

    await user.click(screen.getByRole("button", { name: "Open: First steps" }));
    await user.click(screen.getByRole("button", { name: "Take the tour" }));
    await heading("Bring an agent CLI");
    await press(user, "Leave the tour");
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(updates(core)).toHaveLength(before);
  });

  it("stays and says why when the end of the tour cannot be kept, and ends once the Core can", async () => {
    const core = everythingInPlace();
    const { user } = await openTour(core);
    await press(user, "Start the tour");
    for (const title of ["Your CLI is ready", "Your agent is in place", "Your agent is running"]) {
      await heading(title);
      await press(user, "Next");
    }
    await heading("You are set");

    core.onboardingFails.write = errorDto("storage.write_failed", "The progress could not be written.");
    await press(user, "Finish the tour");

    // The guide under the tour shows the same error; the tour says it where the person is looking.
    expect(await within(screen.getByRole("dialog")).findByRole("alert")).toHaveTextContent("The progress could not be written.");
    expect(screen.getByRole("heading", { name: "You are set" })).toBeInTheDocument();
    expect(core.onboarding.parts.guide, "a failed save changes nothing").toBe("open");

    core.onboardingFails.write = undefined;
    await press(user, "Finish the tour");
    await waitFor(() => expect(core.onboarding.parts.guide).toBe("done"));
    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
});

describe("tourScreens", () => {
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
  const setup = (...items: Parameters<typeof makeSetupItem>[0][]): RuntimeSetupDto => ({
    first_run: false,
    installing: false,
    runtimes: items.map((item) => makeSetupItem(item)),
  });

  it("is five screens: a welcome, the three steps, and a close", () => {
    const screens = tourScreens(progressOf(), { setup: setup(), agents: [] });
    expect(screens.map((screen) => screen.id)).toEqual(["welcome", "cli", "agent", "start", "ready"]);
    expect(screens.map((screen) => screen.state)).toEqual([null, "todo", "todo", "todo", null]);
  });

  it("offers the real action and the way to leave a step only while it is still to do", () => {
    const waiting = tourScreens(progressOf(), { setup: setup({ runtime_id: "claude-code" }), agents: [] });
    expect(waiting[1]).toMatchObject({ action: { kind: "open-runtimes" }, skippable: true });
    expect(waiting[2]).toMatchObject({ action: { kind: "new-agent" }, skippable: true });

    const placed = tourScreens(progressOf(), {
      setup: setup({ runtime_id: "claude-code", status: "ready" }),
      agents: [makeAgent({ state: "READY" })],
    });
    expect(placed[1]).toMatchObject({ title: "Your CLI is ready", action: null, skippable: false });
    expect(placed[2]).toMatchObject({ title: "Your agent is in place", action: null, skippable: false });
    expect(placed[3]).toMatchObject({ title: "Your agent is running", action: null, skippable: false });
    expect(allInPlace(placed)).toBe(true);
    expect(placed[4]).toMatchObject({ title: "You are set" });
  });

  it("is not in place until Cortex has answered, and counts only what it saw", () => {
    const unknown = tourScreens(progressOf(), { setup: null, agents: null });
    expect(unknown.slice(1, 4).map((screen) => screen.state)).toEqual(["checking", "checking", "checking"]);
    expect(unknown.slice(1, 4).every((screen) => screen.action === null && !screen.skippable)).toBe(true);
    expect(allInPlace(unknown)).toBe(false);

    const some = tourScreens(progressOf(), {
      setup: setup({ runtime_id: "claude-code", status: "ready" }),
      agents: [],
    });
    expect(some[4]).toMatchObject({ title: "Almost there" });
    expect(some[4].description).toContain("1 of 3 steps are in place");
    expect(allInPlace(some)).toBe(false);
  });
});
