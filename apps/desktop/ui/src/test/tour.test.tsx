import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import { FINISH_TOUR, SKIP_TOUR, TOUR_STEPS, placeCard, toggledValues } from "../onboarding/tour";
import { FakeCore, makeSetupItem } from "./fakeCore";
import { openPage } from "./renderApp";

type User = ReturnType<typeof userEvent.setup>;

/** An install whose progress is kept on disk and whose workspace was never set up: a first launch. */
function firstLaunch(): FakeCore {
  const core = new FakeCore();
  core.onboarding = { ...core.onboarding, remembered: true };
  core.setup = { first_run: true, installing: false, runtimes: [makeSetupItem({ runtime_id: "claude-code" })] };
  return core;
}

const updates = (core: FakeCore) => core.callsTo("updateOnboarding").map(([change]) => change);
const tour = () => screen.getByRole("dialog", { name: "Agents" });
const press = (user: User, name: string) => user.click(screen.getByRole("button", { name }));

async function openTour(core: FakeCore) {
  const user = userEvent.setup();
  render(<App client={core} />);
  // A first launch opens the CLI tour over the guide; closing the guide leads into the guided tour.
  await user.click(await screen.findByRole("button", { name: "Leave the tour" }));
  expect(screen.queryByRole("dialog"), "leaving the CLI tour shows the guide, not the guided tour").not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Close" }));
  await screen.findByRole("dialog", { name: "Agents" });
  return { user };
}

async function walkTo(user: User, title: string) {
  while (!screen.queryByRole("heading", { name: title, level: 2 })) {
    await press(user, "Next");
    await waitFor(() => expect(document.querySelector("[data-phase='out']")).toBeNull());
  }
}

describe("The tour", () => {
  it("opens once the guide is closed, on Agents with no welcome of its own, then walks the core pages, the Extensions and the first agent, in that order", async () => {
    const { user } = await openTour(firstLaunch());
    expect(tour()).toHaveAccessibleDescription(/one running copy of an agent CLI/);

    const seen: string[] = [];
    for (const step of TOUR_STEPS) {
      await screen.findByRole("heading", { name: step.title, level: 2 });
      seen.push(step.title);
      expect(screen.getByText(`Step ${seen.length} of ${TOUR_STEPS.length}: ${step.title}`)).toBeInTheDocument();
      await waitFor(() => expect(document.querySelector(`[data-tour="${step.target}"]`)).not.toBeNull());
      if (step.id !== "agent") await press(user, "Next");
    }
    expect(seen).toEqual(["Agents", "Tasks", "Approvals", "Processes", "Runtimes", "Extensions", "Create your first agent"]);
  });

  it("shows the real page of each step under it, and points at its area", async () => {
    const { user } = await openTour(firstLaunch());
    await walkTo(user, "Extensions");
    const primary = within(screen.getByRole("navigation", { name: "Primary" }));
    await waitFor(() => expect(primary.getByRole("button", { name: "Extensions" })).toHaveAttribute("aria-current", "true"));
    expect(primary.getByRole("button", { name: "Extensions" })).toHaveAttribute("data-tour", "area-extensions");
    expect(screen.getByRole("heading", { level: 1, name: "MCP" })).toBeInTheDocument();
    await press(user, "Previous step");
    await screen.findByRole("heading", { name: "Runtimes", level: 2 });
    await waitFor(() =>
      expect(
        within(screen.getByRole("group", { name: "Settings pages" })).getByRole("button", { name: "Runtimes" }),
      ).toHaveAttribute("aria-current", "page"),
    );
  });

  it("offers every agent CLI on its last step, with the official marks, and opens New agent on the one picked", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await walkTo(user, "Create your first agent");

    const list = screen.getByRole("list", { name: "Agent CLIs" });
    const options = within(list).getAllByRole("button");
    expect(options.map((option) => option.querySelector("span[class*='agentName']")?.textContent)).toEqual([
      "Claude Code",
      "Codex",
      "OpenCode",
      "Custom CLI",
    ]);
    // The fake Core lists only Claude Code: the others are shown and plainly not offered.
    expect(options.map((option) => (option as HTMLButtonElement).disabled)).toEqual([false, true, true, true]);
    expect(options[0].querySelector("img")?.getAttribute("src")).toContain("logos/claude-icon.svg");

    await user.click(options[0]);
    const dialog = await screen.findByRole("dialog", { name: "Add agent" });
    expect(within(dialog).getByLabelText("Runtime")).toHaveValue("claude-code");
    expect(screen.queryByRole("dialog", { name: "Agents" })).not.toBeInTheDocument();
    await waitFor(() => expect(updates(core)).toEqual(FINISH_TOUR));
  });

  it("finishes from its last step and keeps it finished", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await walkTo(user, "Create your first agent");
    await press(user, "Finish tour");
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Create your first agent" })).not.toBeInTheDocument());
    expect(updates(core)).toEqual(FINISH_TOUR);
    expect(core.onboarding.parts.interview).toBe("done");
    expect(core.onboarding.parts.guide, "the CLI tour is left as it was").toBe("open");
  });
});

describe("Skipping the tour", () => {
  it("asks first, says it can be taken again from Settings, and stays when the answer is no", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await press(user, "Skip tour");
    const confirm = screen.getByRole("alertdialog", { name: "Skip the tour?" });
    expect(confirm).toHaveTextContent(/from Settings/);
    await user.click(within(confirm).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).not.toBeInTheDocument();
    expect(tour()).toBeInTheDocument();
    expect(updates(core)).toEqual([]);
  });

  it("asks on Escape too, and skips only once it is confirmed", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await user.keyboard("{Escape}");
    const confirm = screen.getByRole("alertdialog", { name: "Skip the tour?" });
    await user.click(within(confirm).getByRole("button", { name: "Skip tour" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Agents" })).not.toBeInTheDocument());
    expect(updates(core)).toEqual([SKIP_TOUR]);
  });

  it("can be taken again from Settings, through the one guide button", async () => {
    const core = firstLaunch();
    const { user } = await openTour(core);
    await press(user, "Skip tour");
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Skip tour" }));
    await waitFor(() => expect(screen.queryByRole("dialog", { name: "Agents" })).not.toBeInTheDocument());

    // One button for both: the CLI tour over the guide, then the guided tour, even with its questions settled.
    await openPage(user, "General");
    await user.click(await screen.findByRole("button", { name: /^(Start|Resume|Open) the guide$/ }));
    await press(user, "Leave the tour");
    await press(user, "Close");
    expect(await screen.findByRole("dialog", { name: "Agents" })).toBeInTheDocument();
  });
});

describe("The rules of the tour", () => {
  it("toggles an answer without ever falling into the none choice", () => {
    expect(toggledValues(null, "codex", true)).toEqual(["codex"]);
    expect(toggledValues(["codex"], "opencode", true)).toEqual(["codex", "opencode"]);
    expect(toggledValues(["codex", "opencode"], "codex", true)).toEqual(["opencode"]);
    expect(toggledValues(["codex"], "codex", true)).toBeNull();
    expect(toggledValues(["codex"], null, true)).toEqual([]);
    expect(toggledValues(["new"], "existing", false)).toEqual(["existing"]);
  });

  it("puts the card beside the element when it fits, under it when not, and always inside the window", () => {
    const view = { width: 1200, height: 800 };
    const card = { width: 344, height: 200 };
    expect(placeCard({ top: 60, left: 0, width: 200, height: 28 }, card, view)).toEqual({ top: 56, left: 214 });
    expect(placeCard({ top: 8, left: 1080, width: 100, height: 24 }, card, view)).toEqual({ top: 46, left: 836 });
    expect(placeCard({ top: 780, left: 0, width: 200, height: 20 }, card, view).top).toBe(588);
    expect(placeCard(null, card, view)).toEqual({ top: 300, left: 428 });
  });
});
