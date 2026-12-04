import { fireEvent, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

import type { AgentState } from "../api/types";
import { FakeCore, deferred, makeAgent, makeProject } from "./fakeCore";
import { card, renderApp } from "./renderApp";

const STATES: AgentState[] = ["CREATED", "STARTING", "READY", "STOPPING", "STOPPED", "FAILED", "CRASHED"];

/** The grid cell of a card: the box its faces and its resize corner share. */
function slotOf(name: string): HTMLElement {
  return card(name).parentElement?.parentElement as HTMLElement;
}

describe("Agents grid", () => {
  it("says there are no agents and offers to add one", async () => {
    const core = new FakeCore({ agents: [] });
    const { user } = await renderApp(core);
    expect(screen.getByText("0 agents")).toBeInTheDocument();
    const empty = within(screen.getByRole("region", { name: "No agents yet" }));
    expect(empty.getByRole("img", { name: "Cortex" })).toBeInTheDocument();

    expect(screen.getAllByRole("button", { name: "New agent" })).toHaveLength(2);
    await user.click(empty.getByRole("button", { name: "New agent" }));
    expect(screen.getByRole("dialog", { name: "Add agent" })).toBeInTheDocument();
  });

  it("keeps the layout and shows no count or New agent while the Agents load", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const slow = deferred<Awaited<ReturnType<FakeCore["listAgents"]>>>();
    core.listAgents = () => slow.promise;
    await renderApp(core, { awaitLoad: false });

    expect(screen.getByText("Loading agents…")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "New agent" })).toBeDisabled();
    expect(screen.queryByText(/^\d+ agents?$/)).toBeNull();

    slow.resolve([]);
    expect(await screen.findByRole("region", { name: "No agents yet" })).toBeInTheDocument();
  });

  it.each(STATES)("shows a %s Agent with that exact state", async (state) => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state })] });
    await renderApp(core);
    const alpha = within(card("alpha"));
    // The dot names the state and the task line writes it out; no other state exists.
    expect(alpha.getByRole("img", { name: state })).toHaveAttribute("title", state);
    expect(alpha.getByText(`${state} · Claude Code · cortex · structured`)).toBeInTheDocument();
  });

  it("shows the runtime, the project, the short id and the last failure on the card", async () => {
    const failed = makeAgent({
      display_name: "alpha",
      state: "FAILED",
      last_failure: { code: "runtime.exited_unexpectedly", message: "claude exited with code 1" },
    });
    const orphan = makeAgent({ display_name: "beta", project_id: "gone", runtime_id: "codex" });
    const core = new FakeCore({ projects: [makeProject({ name: "cortex" })], agents: [failed, orphan] });
    await renderApp(core);

    const alpha = within(card("alpha"));
    expect(alpha.getByText("FAILED · Claude Code · cortex · structured")).toBeInTheDocument();
    expect(alpha.getByTitle(failed.agent_id)).toHaveTextContent(failed.agent_id.slice(-8));
    // QA-006: the card says what happened in plain words; the code and the Core's wording are not on its front.
    expect(alpha.getByText("The agent stopped unexpectedly.")).toBeInTheDocument();
    expect(alpha.queryByText("claude exited with code 1")).toBeNull();
    expect(alpha.queryByText("runtime.exited_unexpectedly")).toBeNull();
    expect(alpha.queryByTitle(/runtime\.exited_unexpectedly/)).toBeNull();

    const beta = within(card("beta"));
    expect(beta.getByText("CREATED · codex · — · structured")).toBeInTheDocument();
  });

  it("names a runtime as the Core lists it, and a runtime it does not list by its id", async () => {
    const codex = makeAgent({ display_name: "gamma", runtime_id: "codex" });
    const unknown = makeAgent({ display_name: "delta", runtime_id: "retired-runtime" });
    const core = new FakeCore({ projects: [makeProject({ name: "cortex" })], agents: [codex, unknown] });
    core.runtimes.push({
      runtime_id: "codex",
      display_name: "Codex",
      model_hint: null,
      capabilities: ["interrupt", "streaming", "turn_completion"],
      health: "unavailable",
    });
    const { user } = await renderApp(core);

    expect(within(card("gamma")).getByText(/^CREATED · Codex · /)).toBeInTheDocument();
    expect(within(card("delta")).getByText(/^CREATED · retired-runtime · /)).toBeInTheDocument();
    await user.type(screen.getByRole("textbox", { name: "Search agents" }), "codex");
    expect(screen.queryByRole("group", { name: "delta" })).not.toBeInTheDocument();
    expect(card("gamma")).toBeInTheDocument();
  });

  it("keeps what the Core has not reported visible and inert on the card front, with no sample data", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha", state: "READY" })] });
    await renderApp(core);

    const alpha = within(card("alpha"));
    // Nothing reported: no work row and no made-up number (WIT-61).
    expect(alpha.queryByText("step —")).toBeNull();
    expect(alpha.queryByRole("progressbar")).toBeNull();
    expect(alpha.getByRole("button", { name: "Stats" })).toBeEnabled();
    expect(screen.getByTestId("overall-progress")).toBeInTheDocument();
    // No line is made up, and no shell prompt pretends the structured output is a terminal.
    expect(alpha.getByRole("log", { name: "alpha output" })).toHaveTextContent(/^Waiting for its first step$/);
    for (const sample of ["repo-triage", "docs-indexer", "31 / 62", "step 7/12", "41872"]) {
      expect(screen.queryByText(new RegExp(sample))).toBeNull();
    }
  });

  it("filters by name, id or runtime and says when nothing matches", async () => {
    const alpha = makeAgent({ display_name: "alpha" });
    const beta = makeAgent({ display_name: "beta", runtime_id: "codex" });
    const core = new FakeCore({ agents: [alpha, beta] });
    const { user } = await renderApp(core);
    const search = screen.getByRole("textbox", { name: "Search agents" });
    expect(search).toHaveAttribute("placeholder", "Search agents by name, ID or runtime");

    await user.type(search, "ALP");
    expect(screen.queryByRole("group", { name: "beta" })).toBeNull();
    expect(card("alpha")).toBeInTheDocument();

    await user.clear(search);
    await user.type(search, beta.agent_id.slice(-8));
    expect(card("beta")).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "alpha" })).toBeNull();

    await user.clear(search);
    await user.type(search, "codex");
    expect(card("beta")).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "alpha" })).toBeNull();

    await user.clear(search);
    await user.type(search, "zzz");
    expect(screen.getByText("No agents match the filter.")).toBeInTheDocument();
    expect(screen.getByText("2 agents")).toBeInTheDocument();
  });

  it("selects a card by click, Enter and Space", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    const { user } = await renderApp(core);
    expect(card("alpha")).not.toHaveAttribute("aria-current");

    await user.click(card("alpha"));
    expect(card("alpha")).toHaveAttribute("aria-current", "true");

    card("beta").focus();
    await user.keyboard("{Enter}");
    expect(card("beta")).toHaveAttribute("aria-current", "true");
    expect(card("alpha")).not.toHaveAttribute("aria-current");

    card("alpha").focus();
    await user.keyboard(" ");
    expect(card("alpha")).toHaveAttribute("aria-current", "true");
  });

  it("flips to the details and back without selecting the card", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY", config: { model: "sonnet" } });
    const core = new FakeCore({ projects: [makeProject({ name: "cortex", root_path: "C:\\work\\cortex" })], agents: [alpha] });
    const { user } = await renderApp(core);

    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = screen.getByRole("group", { name: "alpha details" });
    expect(back).not.toHaveAttribute("aria-current");
    expect(within(back).getByText("Stats")).toBeInTheDocument();
    for (const [key, value] of [
      ["state", "READY"],
      ["pid", "—"],
      ["runtime", "Claude Code"],
      ["project", "cortex"],
      ["workdir", "C:\\work\\cortex"],
      ["model", "sonnet"],
      ["last failure", "—"],
    ]) {
      expect(within(back).getByText(key).nextSibling).toHaveTextContent(value);
    }
    expect(within(back).getByText("created")).toBeInTheDocument();
    expect(within(back).getByText("updated")).toBeInTheDocument();

    await user.click(within(back).getByRole("button", { name: "Terminal" }));
    expect(card("alpha")).toBeInTheDocument();
    expect(card("alpha")).not.toHaveAttribute("aria-current");
  });

  it("sizes the cards from the saved card size", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    core.preferences = { ...core.preferences, card_width: 400, card_height: 260 };
    await renderApp(core);

    // The board lays the cards out on a grid of that size (WIT-61: cards can be dragged to any cell).
    const board = card("alpha").closest<HTMLElement>('[style*="grid-template-columns"]')!;
    expect(board.style.gridTemplateColumns).toMatch(/^repeat\(\d+, 400px\)$/);
    expect(board.style.gridTemplateRows).toMatch(/^repeat\(\d+, 260px\)$/);
  });

  it("resizes every card from the corner, and saves the size when the pointer is released", async () => {
    // jsdom has no pointer capture; the drag does not need it.
    Element.prototype.setPointerCapture = vi.fn();
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" }), makeAgent({ display_name: "beta" })] });
    await renderApp(core);
    const corner = slotOf("alpha").lastElementChild as HTMLElement;

    fireEvent.pointerDown(corner, { pointerId: 1, clientX: 100, clientY: 100 });
    fireEvent.pointerMove(corner, { pointerId: 1, clientX: 160, clientY: 150 });
    expect(slotOf("beta")).toHaveStyle({ height: "350px" });
    expect(core.callsTo("updatePreferences")).toEqual([]);

    fireEvent.pointerUp(corner, { pointerId: 1, clientX: 160, clientY: 150 });
    await waitFor(() => expect(core.preferences).toMatchObject({ card_width: 380, card_height: 350 }));
    expect(slotOf("beta")).toHaveStyle({ height: "350px" });
  });

  it("shows a dash for the model when the Agent has none", async () => {
    const core = new FakeCore({ agents: [makeAgent({ display_name: "alpha" })] });
    const { user } = await renderApp(core);
    await user.click(within(card("alpha")).getByRole("button", { name: "Stats" }));
    const back = screen.getByRole("group", { name: "alpha details" });
    expect(within(back).getByText("model").nextSibling).toHaveTextContent("—");
  });
});
