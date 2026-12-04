import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";

import { MENU_CLOSE_MS } from "../components/AgentContextMenu";
import { FEEDBACK_LIFETIME_MS } from "../state/FeedbackProvider";
import { FakeCore, deferred, errorDto, makeAgent, makeWork } from "./fakeCore";
import { card, renderApp } from "./renderApp";

/** A right click on the card; `prevented` says whether the page cancelled the browser's own menu. */
function rightClick(name: string, at: { clientX: number; clientY: number } = { clientX: 40, clientY: 50 }) {
  const notCancelled = fireEvent.contextMenu(card(name), at);
  return { prevented: !notCancelled };
}

const menu = () => screen.getByRole("menu");
const queryMenu = () => screen.queryByRole("menu");
const item = (label: string) => within(menu()).getByRole("menuitem", { name: label });
const labels = () => within(menu()).getAllByRole("menuitem").map((row) => row.textContent);
const isDisabled = (label: string) => item(label).getAttribute("aria-disabled") === "true";
const gone = () => waitFor(() => expect(queryMenu()).toBeNull());

afterEach(() => vi.restoreAllMocks());

/** The alert that tells about `text`: the open console repeats an agent's refusal in an alert of its own. */
const alertAbout = (text: string) =>
  waitFor(() => {
    const found = screen.getAllByRole("alert").find((node) => node.textContent?.includes(text));
    expect(found).toBeDefined();
    return found as HTMLElement;
  });

describe("the Agent context menu", () => {
  it("opens Cortex's own menu on a right click, cancels the browser's, and selects the card", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);
    expect(queryMenu()).toBeNull();

    const { prevented } = rightClick("alpha");

    expect(prevented).toBe(true);
    expect(menu()).toHaveAccessibleName("Actions for alpha");
    expect(card("alpha")).toHaveAttribute("aria-current", "true");
  });

  it("offers Pause, Stop, Start, Edit, Restart and Remove, in that order, each with an icon", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    await renderApp(core);

    rightClick("alpha");

    expect(labels()).toEqual(["Pause", "Stop", "Start", "Edit", "Restart", "Remove"]);
    for (const row of within(menu()).getAllByRole("menuitem")) {
      expect(row.querySelector("svg")).not.toBeNull();
      expect(row.querySelector("svg")).toHaveAttribute("aria-hidden", "true");
    }
    expect(within(menu()).getByRole("separator")).toBeInTheDocument();
  });

  it.each<[string, string[], string[]]>([
    ["CREATED", ["Start", "Edit", "Remove"], ["Pause", "Stop", "Restart"]],
    ["READY", ["Pause", "Stop", "Restart"], ["Start", "Edit", "Remove"]],
    ["PAUSED", ["Resume", "Stop", "Restart"], ["Start", "Edit", "Remove"]],
    ["STOPPED", ["Start", "Edit", "Restart", "Remove"], ["Pause", "Stop"]],
    ["FAILED", ["Start", "Edit", "Restart", "Remove"], ["Pause", "Stop"]],
    ["STOPPING", [], ["Pause", "Stop", "Start", "Edit", "Restart", "Remove"]],
  ])("in %s only the actions the Core accepts are enabled", async (state, enabled, disabled) => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: state as never })] });
    await renderApp(core);

    rightClick("alpha");

    for (const label of enabled) expect(isDisabled(label), `${label} in ${state}`).toBe(false);
    for (const label of disabled) {
      const row = item(label === "Pause" && state === "PAUSED" ? "Resume" : label);
      expect(row, `${label} in ${state}`).toHaveAttribute("aria-disabled", "true");
      // The reason is the tooltip and the description, never part of the name.
      expect(row.getAttribute("title"), `${label} in ${state}`).toMatch(/\S/);
      expect(row).toHaveAccessibleDescription(row.getAttribute("title") as string);
    }
  });

  it("does nothing when a disabled row is clicked, and keeps the menu open", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Remove"));

    expect(core.callsTo("removeAgent")).toEqual([]);
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(menu()).toBeInTheDocument();
  });

  it("offers no Pause to a terminal agent, one that is replying, or one working on a task, and says why", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({ display_name: "term", state: "READY", interaction: "terminal" }),
        makeAgent({ display_name: "chatty", state: "READY", work: makeWork({ turn: "running" }) }),
        makeAgent({ display_name: "busy", state: "BUSY", current_execution_id: "exec-1" }),
      ],
    });
    await renderApp(core);

    rightClick("term");
    expect(item("Pause").getAttribute("title")).toMatch(/terminal/);
    fireEvent.keyDown(menu(), { key: "Escape" });
    await gone();

    rightClick("chatty");
    expect(item("Pause").getAttribute("title")).toMatch(/replying/);
    fireEvent.keyDown(menu(), { key: "Escape" });
    await gone();

    rightClick("busy");
    expect(item("Pause").getAttribute("title")).toMatch(/task/);
    expect(isDisabled("Stop")).toBe(false);
  });
});

describe("dismissing the menu", () => {
  it("closes on Escape and gives the focus back to the card", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    await user.click(card("alpha"));
    card("alpha").focus();
    rightClick("alpha");
    expect(menu()).toContainElement(document.activeElement as HTMLElement);

    fireEvent.keyDown(document, { key: "Escape" });
    await gone();

    expect(document.activeElement).toBe(card("alpha"));
    expect(core.calls.filter((call) => call.method.endsWith("Agent") && call.method !== "getAgent")).toEqual([]);
  });

  it("closes on a click or a right click anywhere else, and on a wheel, a resize and a lost window focus", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);

    rightClick("alpha");
    await user.click(screen.getByRole("heading", { name: "Agents" }));
    await gone();

    rightClick("alpha");
    fireEvent.contextMenu(screen.getByRole("heading", { name: "Agents" }));
    await gone();

    rightClick("alpha");
    fireEvent.wheel(document.body);
    await gone();

    rightClick("alpha");
    fireEvent(window, new Event("resize"));
    await gone();

    rightClick("alpha");
    fireEvent(window, new Event("blur"));
    await gone();
  });

  it("is not closed by the agent's terminal scrolling itself as it prints, nor by a click on the menu", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");

    // A `scroll` event is not the person scrolling (the terminal scrolls itself); a pointer press inside is theirs.
    fireEvent.scroll(document.body);
    fireEvent.pointerDown(menu());
    await user.click(within(menu()).getByRole("separator"));
    await new Promise((resolve) => setTimeout(resolve, 150));

    expect(menu()).toBeInTheDocument();
  });

  it("closes when a row is chosen, and opens a new menu for a second right click elsewhere", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({ display_name: "alpha", state: "READY" }),
        makeAgent({ display_name: "beta", state: "STOPPED" }),
      ],
    });
    await renderApp(core);

    rightClick("alpha");
    expect(menu()).toHaveAccessibleName("Actions for alpha");
    rightClick("beta");

    await waitFor(() => expect(screen.getAllByRole("menu")).toHaveLength(1));
    expect(menu()).toHaveAccessibleName("Actions for beta");
    expect(card("beta")).toHaveAttribute("aria-current", "true");
  });

  it("opens a new menu at the new place for a second right click on the same card", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);

    rightClick("alpha", { clientX: 10, clientY: 10 });
    rightClick("alpha", { clientX: 60, clientY: 70 });
    await new Promise((resolve) => setTimeout(resolve, 150));

    expect(screen.getAllByRole("menu")).toHaveLength(1);
    expect(menu().style.left).toBe("60px");
    expect(menu().style.top).toBe("70px");
  });

  it("opens again at the very same place while the previous menu is still closing", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);
    rightClick("alpha", { clientX: 40, clientY: 50 });
    fireEvent.keyDown(document, { key: "Escape" });

    // Inside the closing animation, at the same pixel.
    rightClick("alpha", { clientX: 40, clientY: 50 });
    await new Promise((resolve) => setTimeout(resolve, 200));

    expect(screen.getAllByRole("menu")).toHaveLength(1);
    expect(menu()).toBeInTheDocument();
  });

  it("opens from the context-menu key at the card, not at the corner of the window", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);
    // The face sits in `.inner`, which sits in the slot that receives the event.
    vi.spyOn(card("alpha").parentElement!.parentElement as HTMLElement, "getBoundingClientRect").mockReturnValue({
      left: 300,
      top: 200,
      right: 600,
      bottom: 400,
      width: 300,
      height: 200,
      x: 300,
      y: 200,
      toJSON: () => ({}),
    });

    fireEvent.contextMenu(card("alpha"), { clientX: 0, clientY: 0 });

    expect(menu().style.left).toBe("324px");
    expect(menu().style.top).toBe("224px");
  });

  it("works from the back of the card as well", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core);
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));

    fireEvent.contextMenu(screen.getByRole("group", { name: "alpha details" }), { clientX: 30, clientY: 30 });

    expect(menu()).toHaveAccessibleName("Actions for alpha");
  });
});

describe("keeping the menu inside the window", () => {
  function sizeMenu(width: number, height: number) {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
      const isMenu = this.getAttribute("role") === "menu";
      return {
        left: 0,
        top: 0,
        right: isMenu ? width : 0,
        bottom: isMenu ? height : 0,
        width: isMenu ? width : 0,
        height: isMenu ? height : 0,
        x: 0,
        y: 0,
        toJSON: () => ({}),
      };
    });
  }

  it("opens down and to the right of the pointer when there is room", async () => {
    sizeMenu(180, 180);
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);

    rightClick("alpha", { clientX: 100, clientY: 120 });

    expect(menu().style.left).toBe("100px");
    expect(menu().style.top).toBe("120px");
    expect(menu().style.transformOrigin).toBe("left top");
  });

  it("flips to the left and above the pointer near the bottom right corner, and never leaves the window", async () => {
    sizeMenu(180, 180);
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);
    const { innerWidth, innerHeight } = window;

    rightClick("alpha", { clientX: innerWidth - 10, clientY: innerHeight - 10 });

    expect(parseFloat(menu().style.left)).toBe(innerWidth - 10 - 180);
    expect(parseFloat(menu().style.top)).toBe(innerHeight - 10 - 180);
    expect(menu().style.transformOrigin).toBe("right bottom");
    expect(parseFloat(menu().style.left) + 180).toBeLessThanOrEqual(innerWidth - 8);
    expect(parseFloat(menu().style.top) + 180).toBeLessThanOrEqual(innerHeight - 8);
  });

  it("is clamped to the margin when it fits on neither side", async () => {
    sizeMenu(window.innerWidth + 200, window.innerHeight + 200);
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);

    rightClick("alpha", { clientX: 500, clientY: 400 });

    expect(menu().style.left).toBe("8px");
    expect(menu().style.top).toBe("8px");
    expect(menu().style.maxHeight).toBe("calc(100vh - 16px)");
  });
});

describe("keyboard", () => {
  it("puts the focus on the first enabled row and moves between the enabled ones with the arrows, Home and End", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    await waitFor(() => expect(item("Start")).toHaveFocus());

    await user.keyboard("{ArrowDown}");
    expect(item("Edit")).toHaveFocus();
    await user.keyboard("{ArrowDown}{ArrowDown}");
    expect(item("Remove")).toHaveFocus();
    await user.keyboard("{ArrowDown}");
    expect(item("Start")).toHaveFocus();
    await user.keyboard("{ArrowUp}");
    expect(item("Remove")).toHaveFocus();
    await user.keyboard("{Home}");
    expect(item("Start")).toHaveFocus();
    await user.keyboard("{End}");
    expect(item("Remove")).toHaveFocus();
  });

  it("chooses the focused row with Enter and with Space", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    await waitFor(() => expect(item("Start")).toHaveFocus());

    await user.keyboard("{Enter}");

    await waitFor(() => expect(core.callsTo("startAgent")).toEqual([[core.agents[0]!.agent_id]]));
    await gone();

    // Started, so READY: Pause is the first enabled row, Stop the next.
    rightClick("alpha");
    await waitFor(() => expect(item("Pause")).toHaveFocus());
    await user.keyboard("{ArrowDown}");
    expect(item("Stop")).toHaveFocus();
    await user.keyboard(" ");
    await waitFor(() => expect(core.callsTo("stopAgent")).toHaveLength(1));
  });

  it("closes on Tab instead of tabbing through the page", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    await waitFor(() => expect(item("Pause")).toHaveFocus());

    await user.keyboard("{Tab}");

    await gone();
  });

  it("gives the focus to the menu itself when no row is enabled", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPING" })] });
    await renderApp(core);

    rightClick("alpha");

    await waitFor(() => expect(menu()).toHaveFocus());
  });
});

describe("the six actions are real operations of the Core", () => {
  it("Pause holds an idle READY agent, tells the person, and the card shows PAUSED", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Pause"));

    expect(core.callsTo("pauseAgent")).toEqual([[alpha.agent_id]]);
    expect(await screen.findByRole("status")).toHaveTextContent("Paused alpha");
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "PAUSED" })).toBeInTheDocument());
    expect(core.agents[0]!.state).toBe("PAUSED");
    await gone();
  });

  it("Resume takes a paused agent back to READY", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "PAUSED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    expect(labels()[0]).toBe("Resume");

    await user.click(item("Resume"));

    expect(core.callsTo("resumeAgent")).toEqual([[alpha.agent_id]]);
    expect(await screen.findByText("Resumed alpha")).toBeInTheDocument();
    await waitFor(() => expect(within(card("alpha")).getByRole("img", { name: "READY" })).toBeInTheDocument());
  });

  it("Stop ends a running agent, with a note while it stops and the outcome after", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const stopping = deferred<ReturnType<typeof makeAgent>>();
    vi.spyOn(core, "stopAgent").mockImplementation(async () => stopping.promise);
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Stop"));

    expect(await screen.findByText("Stopping alpha…")).toBeInTheDocument();
    stopping.resolve({ ...alpha, state: "STOPPED" });
    expect(await screen.findByText("Stopped alpha")).toBeInTheDocument();
    expect(screen.queryByText("Stopping alpha…")).toBeNull();
  });

  it("Start starts a stopped agent and Restart restarts a running one", async () => {
    const core = new FakeCore({
      agents: [
        makeAgent({ display_name: "alpha", state: "STOPPED" }),
        makeAgent({ display_name: "beta", state: "READY" }),
      ],
    });
    const { user } = await renderApp(core);

    rightClick("alpha");
    await user.click(item("Start"));
    expect(await screen.findByText("Started alpha")).toBeInTheDocument();
    expect(core.callsTo("startAgent")).toEqual([[core.agents[0]!.agent_id]]);
    await gone();

    rightClick("beta");
    await user.click(item("Restart"));
    expect(await screen.findByText("Restarted beta")).toBeInTheDocument();
    expect(core.callsTo("restartAgent")).toEqual([[core.agents[1]!.agent_id]]);
  });

  it("Edit opens the agent's edit dialog, which the Core then applies", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Edit"));

    const dialog = await screen.findByRole("dialog", { name: "Edit agent" });
    expect(within(dialog).getByLabelText("Name")).toHaveValue("alpha");
    await gone();
    // Escape answers the dialog, and the focus returns to the card the menu came from.
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(core.callsTo("updateAgentConfig")).toEqual([]);
  });

  it("Remove asks first, does nothing on Cancel, and removes the agent for good on confirm", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Remove"));

    const dialog = await screen.findByRole("alertdialog", { name: "Remove agent?" });
    expect(dialog).toHaveAccessibleDescription(/removed from Cortex for good/);
    expect(core.callsTo("removeAgent")).toEqual([]);
    // Cancel has the focus: an Enter pressed by habit does not remove anything.
    expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
    await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.callsTo("removeAgent")).toEqual([]);
    expect(card("alpha")).toBeInTheDocument();

    rightClick("alpha");
    await user.click(item("Remove"));
    await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove agent" }));

    await waitFor(() => expect(core.callsTo("removeAgent")).toEqual([[alpha.agent_id]]));
    expect(await screen.findByText("Removed alpha")).toBeInTheDocument();
    await waitFor(() => expect(screen.queryByRole("group", { name: "alpha" })).toBeNull());
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.agents).toEqual([]);
  });

  it("Escape answers no to the removal and a right click inside the dialog does not open the menu", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "STOPPED" })] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    await user.click(item("Remove"));
    const dialog = await screen.findByRole("alertdialog");

    await gone();

    const notCancelled = fireEvent.contextMenu(dialog, { clientX: 5, clientY: 5 });

    expect(notCancelled, "the browser's own menu stays in a dialog").toBe(true);
    expect(queryMenu()).toBeNull();
    await user.keyboard("{Escape}");
    await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
    expect(core.callsTo("removeAgent")).toEqual([]);
  });
});

describe("errors, loading and races", () => {
  it("shows the Core's reason and what to do when it refuses, and leaves the agent as it is", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    vi.spyOn(core, "startAgent").mockRejectedValue(
      errorDto("runtime.not_installed", "Claude Code is not installed", { remediation: "Install it, then try again." }),
    );
    const { user } = await renderApp(core);
    rightClick("alpha");

    await user.click(item("Start"));

    const alert = await alertAbout("Could not start alpha");
    expect(alert).toHaveTextContent("Claude Code is not installed");
    expect(alert).toHaveTextContent("Install it, then try again.");
    expect(within(card("alpha")).getByRole("img", { name: "STOPPED" })).toBeInTheDocument();
  });

  it("reports a refused Remove (the agent started meanwhile) and keeps the card", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    rightClick("alpha");
    await user.click(item("Remove"));
    const dialog = await screen.findByRole("alertdialog");
    // The Core moves on while the question is open.
    core.transition(alpha.agent_id, "STARTING");
    core.transition(alpha.agent_id, "READY");

    await user.click(within(dialog).getByRole("button", { name: "Remove agent" }));

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Could not remove alpha");
    expect(alert).toHaveTextContent("Stop the agent first.");
    expect(card("alpha")).toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).toBeNull();
  });

  it("disables everything but Stop while one of its commands runs, and never sends a command twice", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const restarting = deferred<ReturnType<typeof makeAgent>>();
    const restart = vi.spyOn(core, "restartAgent").mockImplementation(async () => restarting.promise);
    const { user } = await renderApp(core);
    rightClick("alpha");

    // Two quick activations of one row reach the Core once: the menu is already closing after the first.
    await user.dblClick(item("Restart"));
    expect(restart).toHaveBeenCalledTimes(1);
    expect(await screen.findByText("Restarting alpha…")).toBeInTheDocument();
    expect(card("alpha")).toHaveTextContent(/restarting…/);
    await gone();

    rightClick("alpha");
    expect(
      labels().filter((label) => !isDisabled(label as string)),
      "only Stop stays available while a restart is in flight",
    ).toEqual(["Stop"]);
    expect(item("Restart").getAttribute("title")).toMatch(/current command/);
    await user.click(item("Restart"));
    expect(restart).toHaveBeenCalledTimes(1);

    restarting.resolve({ ...alpha, state: "READY" });
    expect(await screen.findByText("Restarted alpha")).toBeInTheDocument();
    expect(card("alpha")).not.toHaveTextContent(/restarting…/);
  });

  it("does not send a command the card already has in flight, and shows the row disabled", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "STOPPED" });
    const core = new FakeCore({ agents: [alpha] });
    const starting = deferred<ReturnType<typeof makeAgent>>();
    const start = vi.spyOn(core, "startAgent").mockImplementation(async () => starting.promise);
    const { user } = await renderApp(core);
    // The card's own Start button is in flight, then the menu is asked for the same thing.
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = within(screen.getByRole("group", { name: "alpha details" }));
    await user.click(back.getByRole("button", { name: "Start" }));
    await waitFor(() => expect(start).toHaveBeenCalledTimes(1));

    // The card shows its back, so that is where the person right-clicks.
    fireEvent.contextMenu(screen.getByRole("group", { name: "alpha details" }), { clientX: 40, clientY: 50 });
    expect(isDisabled("Start")).toBe(true);
    fireEvent.click(item("Start"));

    expect(start).toHaveBeenCalledTimes(1);
    starting.resolve({ ...alpha, state: "READY" });
  });

  it("lets a message pass by itself and keeps an error until it is dismissed or its time is up", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      const core = new FakeCore({
        agents: [
          makeAgent({ display_name: "alpha", state: "READY" }),
          makeAgent({ display_name: "beta", state: "STOPPED" }),
        ],
      });
      vi.spyOn(core, "startAgent").mockRejectedValue(errorDto("runtime.not_installed", "Not installed"));
      await renderApp(core);

      rightClick("alpha");
      fireEvent.click(item("Pause"));
      expect(await screen.findByText("Paused alpha")).toBeInTheDocument();
      await act(async () => {
        vi.advanceTimersByTime(MENU_CLOSE_MS + 20);
      });
      rightClick("beta");
      fireEvent.click(item("Start"));
      expect(await alertAbout("Could not start beta")).toBeInTheDocument();

      await act(async () => {
        vi.advanceTimersByTime(FEEDBACK_LIFETIME_MS.success + 100);
      });
      expect(screen.queryByText("Paused alpha")).toBeNull();
      expect(await alertAbout("Could not start beta")).toBeInTheDocument();

      fireEvent.click(screen.getByRole("button", { name: /Dismiss: Could not start beta/ }));
      expect(screen.queryByRole("button", { name: /Dismiss: Could not start beta/ })).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });
});

describe("the real Pause on the back of the card", () => {
  it("pauses an idle agent and then offers Resume in its place", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    const { user } = await renderApp(core);
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = within(screen.getByRole("group", { name: "alpha details" }));
    expect(back.getByRole("button", { name: "Pause" })).toBeEnabled();

    await user.click(back.getByRole("button", { name: "Pause" }));

    await waitFor(() => expect(back.getByRole("button", { name: "Resume" })).toBeEnabled());
    expect(back.queryByRole("button", { name: "Pause" })).toBeNull();
    expect(back.getByRole("button", { name: "Start" })).toBeDisabled();
    expect(back.getByRole("button", { name: "Stop" })).toBeEnabled();
    expect(back.getByRole("button", { name: "Edit" })).toBeDisabled();
    await user.click(back.getByRole("button", { name: "Resume" }));
    await waitFor(() => expect(back.getByRole("button", { name: "Pause" })).toBeEnabled());
    expect(core.callsTo("pauseAgent")).toHaveLength(1);
    expect(core.callsTo("resumeAgent")).toHaveLength(1);
  });

  it("says why Pause is unavailable for an agent that is replying", async () => {
    const core = new FakeCore({
      agents: [makeAgent({ display_name: "alpha", state: "READY", work: makeWork({ turn: "running" }) })],
    });
    const { user } = await renderApp(core);
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = within(screen.getByRole("group", { name: "alpha details" }));

    const pause = back.getByRole("button", { name: "Pause" });

    expect(pause).toBeDisabled();
    expect(pause.getAttribute("title")).toMatch(/replying/);
  });
});
