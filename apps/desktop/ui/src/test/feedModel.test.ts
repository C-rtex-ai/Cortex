import { describe, expect, it } from "vitest";

import type { OutputLineDto } from "../api/types";
import { buildFeed, parseFeedEntry, splitFences } from "../feed";

const AT = "2026-11-08T12:00:00.000Z";

/** An `event` line as the Core writes it. */
function event(seq: number, body: Record<string, unknown>): OutputLineDto {
  return { seq, stream: "event", text: JSON.stringify({ at: AT, ...body }), at: null };
}

function out(seq: number, text: string, stream: "stdout" | "stderr" = "stdout"): OutputLineDto {
  return { seq, stream, text, at: null };
}

const start = (seq: number, call_id: string, tool: string, extra: Record<string, unknown> = {}) =>
  event(seq, { kind: "tool", call_id, tool, ...extra });
const end = (seq: number, call_id: string, ok: boolean, extra: Record<string, unknown> = {}) =>
  event(seq, { kind: "tool_end", call_id, ok, ...extra });

describe("parseFeedEntry", () => {
  it("reads the kinds of the contract", () => {
    expect(parseFeedEntry(JSON.stringify({ kind: "plan", at: AT, completed: 2, total: 5 }))).toMatchObject({
      kind: "plan",
      completed: 2,
      total: 5,
    });
    expect(
      parseFeedEntry(JSON.stringify({ kind: "message", at: AT, from: { type: "user" }, text: "fix it" })),
    ).toMatchObject({ kind: "message", text: "fix it" });
  });

  it("ignores what is not a valid entry instead of failing", () => {
    for (const text of [
      "not json",
      "null",
      "[]",
      JSON.stringify({ kind: "something_new", at: AT }),
      JSON.stringify({ kind: "tool", at: AT }),
      JSON.stringify({ kind: "tool_end", at: AT, call_id: "c" }),
      JSON.stringify({ kind: "delegation", at: AT, phase: "created", direction: "out" }),
    ]) {
      expect(parseFeedEntry(text), text).toBeNull();
    }
  });
});

describe("buildFeed", () => {
  it("joins consecutive stdout lines into one reply and keeps stderr and entries apart", () => {
    const feed = buildFeed([
      out(0, "Reading"),
      out(1, "the file"),
      out(2, "warning: slow", "stderr"),
      start(3, "c1", "execute", { target: "cargo test" }),
      out(4, "Done"),
    ]);

    expect(feed.map((item) => item.type)).toEqual(["response", "error", "tool", "response"]);
    expect(feed[0]).toMatchObject({ text: "Reading\nthe file" });
  });

  it("makes the start and the end of a call one row, with its result", () => {
    const feed = buildFeed([
      start(0, "c1", "execute", { target: "cargo test", name: "Bash" }),
      end(1, "c1", false, { output: "2 failed" }),
    ]);

    expect(feed).toHaveLength(1);
    expect(feed[0]).toMatchObject({
      type: "tool",
      state: "failed",
      target: "cargo test",
      name: "Bash",
      output: "2 failed",
    });
  });

  it("fills in what a runtime reports later for a call it already announced", () => {
    // OpenCode announces a call with an empty input and reports the start again once it knows the path.
    const feed = buildFeed([
      start(0, "c1", "edit", { name: "edit" }),
      start(1, "c1", "edit", { target: "src/lib.rs" }),
      end(2, "c1", true),
    ]);

    expect(feed).toHaveLength(1);
    expect(feed[0]).toMatchObject({ type: "tool", name: "edit", target: "src/lib.rs", state: "ok" });
  });

  it("still shows an end whose start left the buffer, and marks a denied call", () => {
    const feed = buildFeed([
      end(0, "gone", true),
      start(1, "w1", "edit", { target: "out.txt" }),
      event(2, { kind: "denied", call_id: "w1" }),
      end(3, "w1", false),
    ]);

    expect(feed).toHaveLength(2);
    expect(feed[0]).toMatchObject({ type: "tool", callId: "gone", state: "ok" });
    expect(feed[1]).toMatchObject({ type: "tool", callId: "w1", state: "denied" });
  });

  it("collapses three or more reads and searches in a row, and leaves fewer alone", () => {
    const reads = (count: number) =>
      Array.from({ length: count }, (_, index) => start(index, `r${index}`, "read", { target: `src/${index}.rs` }));

    const grouped = buildFeed(reads(3));
    expect(grouped).toHaveLength(1);
    expect(grouped[0]).toMatchObject({ type: "tools", label: "Read 3 files" });

    expect(buildFeed(reads(2)).map((item) => item.type)).toEqual(["tool", "tool"]);
    // An edit between them breaks the run.
    const broken = buildFeed([...reads(2), start(2, "e", "edit"), start(3, "r9", "read", { target: "x" })]);
    expect(broken.map((item) => item.type)).toEqual(["tool", "tool", "tool", "tool"]);
  });

  it("keeps the other kinds as events, in order", () => {
    const feed = buildFeed([
      event(0, { kind: "reasoning", text: "check the tests first" }),
      event(1, { kind: "plan", completed: 1, total: 3 }),
      event(2, { kind: "turn", outcome: "completed", message: "done" }),
      out(3, "kept"),
      { seq: 4, stream: "event", text: "not json", at: null },
    ]);

    expect(feed.map((item) => item.type)).toEqual(["event", "event", "event", "response"]);
  });
});

describe("splitFences", () => {
  it("separates prose from fenced code, and an open fence keeps the rest as code", () => {
    expect(splitFences("before\n```ts\nlet a = 1;\n```\nafter")).toEqual([
      { code: false, text: "before" },
      { code: true, text: "let a = 1;" },
      { code: false, text: "after" },
    ]);
    expect(splitFences("```\nstill writing")).toEqual([{ code: true, text: "still writing" }]);
  });
});
