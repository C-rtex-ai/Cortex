import { act, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { OutputLineDto } from "../api/types";
import { FakeCore, makeAgent } from "./fakeCore";
import { card, chatPane, openChat, openPage, renderApp } from "./renderApp";

const AT = "2026-11-08T12:00:00.000Z";

function event(seq: number, body: Record<string, unknown>): OutputLineDto {
  return { seq, stream: "event", text: JSON.stringify({ at: AT, ...body }), at: null };
}

/** An agent with `lines` already in its output, its direct chat open in Chats (WIT-47). */
async function consoleWith(lines: OutputLineDto[], state: "READY" | "BUSY" = "READY") {
  const alpha = makeAgent({ display_name: "alpha", state });
  const core = new FakeCore({ agents: [alpha] });
  core.output.set(alpha.agent_id, lines);
  const { user } = await renderApp(core);
  await openChat(user, "alpha");
  const panel = within(chatPane());
  return { core, alpha, user, panel, log: () => panel.findByRole("log", { name: "Agent output" }) };
}

describe("Console feed", () => {
  it("shows what the user sent as a message and the agent's reply as a block", async () => {
    const { log } = await consoleWith([
      event(0, { kind: "message", from: { type: "user" }, text: "fix the failing test" }),
      { seq: 1, stream: "stdout", text: "Looking at it", at: null },
      { seq: 2, stream: "stdout", text: "Found the cause", at: null },
    ]);

    const feed = within(await log());
    expect(await feed.findByText("fix the failing test")).toBeInTheDocument();
    expect(feed.getByText(/Looking at it/)).toBeInTheDocument();
    expect(feed.getByText(/Found the cause/)).toBeInTheDocument();
  });

  it("keeps commands and thinking out of the chat, which shows only what is said", async () => {
    const { log } = await consoleWith([
      event(0, { kind: "message", from: { type: "user" }, text: "fix it" }),
      event(1, { kind: "tool", call_id: "c1", tool: "execute", name: "Bash", target: "cargo test -p core" }),
      event(2, { kind: "reasoning", text: "The cache keeps the token" }),
      { seq: 3, stream: "stdout", text: "Fixed", at: null },
    ]);

    const feed = within(await log());
    expect(await feed.findByText("Fixed")).toBeInTheDocument();
    expect(feed.queryByText(/cargo test -p core/)).toBeNull();
    expect(feed.queryByText(/The cache keeps the token/)).toBeNull();
  });

  it("shows the turn's commands on working…, as compact rows that open to their command and result", async () => {
    const { user, panel } = await consoleWith(
      [
        event(0, { kind: "message", from: { type: "user" }, text: "fix it" }),
        event(1, { kind: "tool", call_id: "c1", tool: "execute", name: "Bash", target: "cargo test -p core" }),
        event(2, { kind: "tool_end", call_id: "c1", ok: false, output: "2 tests failed" }),
        event(3, { kind: "reasoning", text: "The cache keeps the token" }),
      ],
      "BUSY",
    );

    await user.hover(await panel.findByText("working…"));
    const popover = within(await screen.findByRole("tooltip"));
    expect(await popover.findByText(/The cache keeps the token/)).toBeInTheDocument();
    const row = await popover.findByRole("button", { name: /cargo test -p core/ });
    expect(row).toHaveAttribute("aria-expanded", "false");
    expect(popover.queryByText("2 tests failed")).toBeNull();

    await user.click(row);

    expect(row).toHaveAttribute("aria-expanded", "true");
    expect(popover.getByText("2 tests failed")).toBeInTheDocument();
  });

  it("names the file an edit changed", async () => {
    const { user, panel } = await consoleWith(
      [
        event(0, { kind: "tool", call_id: "e1", tool: "edit", name: "Edit", target: "C:\\work\\src\\lib.rs" }),
        event(1, { kind: "tool_end", call_id: "e1", ok: true }),
      ],
      "BUSY",
    );

    await user.hover(await panel.findByText("working…"));
    expect(await within(await screen.findByRole("tooltip")).findByText(/lib\.rs/)).toBeInTheDocument();
  });

  it("asks for a permission in the feed and answers it through the Core", async () => {
    const { core, alpha, user, panel } = await consoleWith([]);

    act(() => {
      core.askApproval({ agent_id: alpha.agent_id, tool: "Bash", summary: "rm -rf build" });
    });

    const request = await panel.findByRole("group", { name: "Permission Bash rm -rf build" });
    await user.click(within(request).getByRole("button", { name: "Allow" }));

    await waitFor(() => expect(core.callsTo("decideApproval")).toHaveLength(1));
    expect(core.callsTo("decideApproval")[0][1]).toBe(true);
  });

  it("draws the last items and adds earlier ones on request", async () => {
    const lines = Array.from({ length: 260 }, (_, index) =>
      event(index, { kind: "message", from: { type: "user" }, text: `message ${index}` }),
    );
    const { user, log } = await consoleWith(lines);

    const feed = within(await log());
    expect(await feed.findByText("message 259")).toBeInTheDocument();
    expect(feed.queryByText("message 0")).toBeNull();

    await user.click(feed.getByRole("button", { name: /^Show earlier/ }));

    expect(feed.getByText("message 0")).toBeInTheDocument();
  });

  it("keeps the card's mini terminal free of the feed's entries", async () => {
    const { alpha, user } = await consoleWith([
      event(0, { kind: "tool", call_id: "c1", tool: "read", target: "src/lib.rs" }),
      { seq: 1, stream: "stdout", text: "plain line", at: null },
    ]);

    await openPage(user, "Agents");
    const mini = within(card("alpha")).getByRole("log", { name: `${alpha.display_name} output` });
    expect(await within(mini).findByText("plain line")).toBeInTheDocument();
    expect(mini).not.toHaveTextContent('"kind"');
  });
});
