import type { AgentState, ApprovalDto, OutputLineDto, VoiceClipDto } from "./api/types";

/**
 * The Console feed: what an Agent reported, in order. `event` output lines carry one JSON entry each (WIT-30); the
 * parser takes only what it recognises and the builder shows only what an entry says. Nothing is guessed: an entry
 * without a name or target is shown as its kind alone.
 */

export type FeedSource =
  | { type: "user" }
  | { type: "agent"; agent_id: string; name: string | null }
  | { type: "task"; task_id: string; title: string | null };

export type ToolKind = "read" | "search" | "fetch" | "edit" | "execute" | "plan" | "other";
const TOOL_KINDS: readonly ToolKind[] = ["read", "search", "fetch", "edit", "execute", "plan", "other"];

/** `at` is RFC 3339; a missing one is filled from the output line when the feed is built. */
export type FeedEntry =
  | { kind: "message"; at: string | null; from: FeedSource; text: string; voice?: VoiceClipDto }
  | { kind: "tool"; at: string | null; call_id: string; tool: ToolKind; name: string | null; target: string | null }
  | { kind: "tool_end"; at: string | null; call_id: string; ok: boolean; output: string | null }
  | { kind: "plan"; at: string | null; completed: number; total: number }
  | { kind: "reasoning"; at: string | null; text: string }
  | { kind: "denied"; at: string | null; call_id: string | null }
  | {
      kind: "turn";
      at: string | null;
      outcome: "completed" | "failed";
      cause: string | null;
      message: string | null;
    }
  | {
      kind: "delegation";
      at: string | null;
      phase: "created" | "finished";
      direction: "out" | "in";
      peer: { agent_id: string; name: string | null };
      task_id: string | null;
      title: string | null;
      outcome: string | null;
    };

type Json = Record<string, unknown>;

const object = (value: unknown): Json | null =>
  typeof value === "object" && value !== null && !Array.isArray(value) ? (value as Json) : null;
/** A string that says something: the Core leaves a field out rather than send an empty one. */
const filled = (value: unknown): string | null => (typeof value === "string" && value !== "" ? value : null);
const count = (value: unknown): number | null =>
  typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : null;
const oneOf = <T extends string>(value: unknown, allowed: readonly T[]): T | null =>
  allowed.find((candidate) => candidate === value) ?? null;

function parseSource(value: unknown): FeedSource | null {
  const from = object(value);
  if (!from) return null;
  if (from.type === "user") return { type: "user" };
  if (from.type === "agent") {
    const agent_id = filled(from.agent_id);
    return agent_id ? { type: "agent", agent_id, name: filled(from.name) } : null;
  }
  if (from.type === "task") {
    const task_id = filled(from.task_id);
    return task_id ? { type: "task", task_id, title: filled(from.title) } : null;
  }
  return null;
}

/** One entry of an `event` line, or `null` for anything that is not a well-formed entry of a known kind. */
/** The voice clip of a dictated message (WIT-48), when it is one. */
function parseVoice(value: unknown): VoiceClipDto | null {
  const voice = object(value);
  return voice && typeof voice.id === "string" && typeof voice.duration_ms === "number"
    ? { id: voice.id, duration_ms: voice.duration_ms }
    : null;
}

export function parseFeedEntry(text: string): FeedEntry | null {
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch {
    return null;
  }
  const entry = object(json);
  if (!entry) return null;
  const at = filled(entry.at);
  switch (entry.kind) {
    case "message": {
      const from = parseSource(entry.from);
      if (!from || typeof entry.text !== "string") return null;
      const voice = parseVoice(entry.voice);
      return { kind: "message", at, from, text: entry.text, ...(voice ? { voice } : {}) };
    }
    case "tool": {
      const call_id = filled(entry.call_id);
      // A kind from a newer Core is still a tool call.
      const tool = oneOf(entry.tool, TOOL_KINDS) ?? "other";
      return call_id ? { kind: "tool", at, call_id, tool, name: filled(entry.name), target: filled(entry.target) } : null;
    }
    case "tool_end": {
      const call_id = filled(entry.call_id);
      return call_id && typeof entry.ok === "boolean"
        ? { kind: "tool_end", at, call_id, ok: entry.ok, output: filled(entry.output) }
        : null;
    }
    case "plan": {
      const completed = count(entry.completed);
      const total = count(entry.total);
      return completed !== null && total !== null ? { kind: "plan", at, completed, total } : null;
    }
    case "reasoning": {
      const reasoning = filled(entry.text);
      return reasoning ? { kind: "reasoning", at, text: reasoning } : null;
    }
    case "denied":
      return { kind: "denied", at, call_id: filled(entry.call_id) };
    case "turn": {
      const outcome = oneOf(entry.outcome, ["completed", "failed"] as const);
      return outcome ? { kind: "turn", at, outcome, cause: filled(entry.cause), message: filled(entry.message) } : null;
    }
    case "delegation": {
      const phase = oneOf(entry.phase, ["created", "finished"] as const);
      const direction = oneOf(entry.direction, ["out", "in"] as const);
      const peer = object(entry.peer);
      const agent_id = filled(peer?.agent_id);
      if (!phase || !direction || !agent_id) return null;
      return {
        kind: "delegation",
        at,
        phase,
        direction,
        peer: { agent_id, name: filled(peer?.name) },
        task_id: filled(entry.task_id),
        title: filled(entry.title),
        outcome: filled(entry.outcome),
      };
    }
    default:
      return null;
  }
}

export type ToolState = "running" | "ok" | "failed" | "denied";

export interface ToolItem {
  type: "tool";
  key: string;
  at: string | null;
  callId: string;
  tool: ToolKind;
  name: string | null;
  target: string | null;
  state: ToolState;
  output: string | null;
}

/** An Agent state seen changing while the Console was open: the DTO keeps only the current one. */
export interface FeedStatus {
  key: string;
  /** RFC 3339, the moment it was seen. */
  at: string;
  state: AgentState;
}

export type FeedItem =
  | { type: "message"; key: string; at: string | null; from: FeedSource; text: string; voice?: VoiceClipDto }
  /** Consecutive `stdout` lines of one reply, joined by newlines. */
  | { type: "response"; key: string; at: string | null; text: string }
  | { type: "error"; key: string; at: string | null; text: string }
  | ToolItem
  /** A run of read/search tools collapsed into one row. */
  | { type: "tools"; key: string; at: string | null; label: string; state: ToolState; tools: ToolItem[] }
  | {
      type: "event";
      key: string;
      at: string | null;
      entry: Exclude<FeedEntry, { kind: "message" | "tool" | "tool_end" }>;
    }
  | { type: "status"; key: string; at: string; state: AgentState }
  | { type: "approval"; key: string; at: string; approval: ApprovalDto };

/** Fewer than this many read/search calls in a row stay as separate rows: a group of two saves nothing. */
const GROUP_MIN = 3;

function groupable(item: FeedItem): item is ToolItem {
  return item.type === "tool" && (item.tool === "read" || item.tool === "search");
}

function groupLabel(tools: ToolItem[]): string {
  // Reading the same file again is not another file.
  const files = new Set(tools.filter((tool) => tool.tool === "read").map((tool) => tool.target ?? tool.key)).size;
  const searches = tools.filter((tool) => tool.tool === "search").length;
  return [
    files > 0 ? `Read ${files} ${files === 1 ? "file" : "files"}` : null,
    searches > 0 ? `${files > 0 ? "searched" : "Searched"} ${searches} ${searches === 1 ? "time" : "times"}` : null,
  ]
    .filter(Boolean)
    .join(", ");
}

function groupState(tools: ToolItem[]): ToolState {
  for (const state of ["running", "failed", "denied"] as const) {
    if (tools.some((tool) => tool.state === state)) return state;
  }
  return "ok";
}

function groupTools(items: FeedItem[]): FeedItem[] {
  const grouped: FeedItem[] = [];
  for (let index = 0; index < items.length; ) {
    let end = index;
    while (end < items.length && groupable(items[end])) end += 1;
    const run = items.slice(index, end) as ToolItem[];
    if (run.length >= GROUP_MIN) {
      grouped.push({
        type: "tools",
        key: `group-${run[0].key}`,
        at: run[0].at,
        label: groupLabel(run),
        state: groupState(run),
        tools: run,
      });
      index = end;
    } else {
      grouped.push(items[index]);
      index += 1;
    }
  }
  return grouped;
}

interface FeedExtras {
  statuses?: FeedStatus[];
  /** The pending approvals of the Agent; they wait at the end, where its turn waits. */
  approvals?: ApprovalDto[];
}

/**
 * The feed of one Agent from its output lines: `stdout` runs become one response, `tool` and `tool_end` of a call are
 * one row, runs of reads and searches are grouped, and lines that are not a valid entry are left out.
 */
export function buildFeed(lines: OutputLineDto[], { statuses = [], approvals = [] }: FeedExtras = {}): FeedItem[] {
  const items: FeedItem[] = [];
  const calls = new Map<string, ToolItem>();

  for (const line of lines) {
    const key = String(line.seq);
    if (line.stream === "stdout" || line.stream === "stderr") {
      const type = line.stream === "stdout" ? "response" : "error";
      const last = items[items.length - 1];
      if (last && last.type === type) last.text += `\n${line.text}`;
      else items.push({ type, key, at: line.at, text: line.text });
      continue;
    }
    const entry = line.stream === "event" ? parseFeedEntry(line.text) : null;
    if (!entry) continue;
    const at = entry.at ?? line.at;
    switch (entry.kind) {
      case "message":
        items.push({ type: "message", key, at, from: entry.from, text: entry.text, ...(entry.voice ? { voice: entry.voice } : {}) });
        break;
      case "tool": {
        const known = calls.get(entry.call_id);
        if (known) {
          // A runtime that learns what a call acts on after announcing it reports the start again with it.
          known.name ??= entry.name;
          known.target ??= entry.target;
          break;
        }
        const item: ToolItem = {
          type: "tool",
          key,
          at,
          callId: entry.call_id,
          tool: entry.tool,
          name: entry.name,
          target: entry.target,
          state: "running",
          output: null,
        };
        calls.set(entry.call_id, item);
        items.push(item);
        break;
      }
      case "tool_end": {
        let item = calls.get(entry.call_id);
        if (!item) {
          // Its start fell out of the buffer: the end is still a fact.
          item = { type: "tool", key, at, callId: entry.call_id, tool: "other", name: null, target: null, state: "running", output: null };
          calls.set(entry.call_id, item);
          items.push(item);
        }
        if (item.state !== "denied") item.state = entry.ok ? "ok" : "failed";
        item.output = entry.output;
        break;
      }
      case "denied": {
        const call = entry.call_id ? calls.get(entry.call_id) : undefined;
        if (call?.state === "running") call.state = "denied";
        else items.push({ type: "event", key, at, entry });
        break;
      }
      default:
        items.push({ type: "event", key, at, entry });
    }
  }

  const feed = groupTools(items);
  for (const { key, at, state } of statuses) {
    const when = Date.parse(at);
    const index = feed.findIndex((item) => item.at !== null && Date.parse(item.at) > when);
    feed.splice(index === -1 ? feed.length : index, 0, { type: "status", key, at, state });
  }
  for (const approval of approvals) {
    feed.push({ type: "approval", key: `approval-${approval.approval_id}`, at: approval.requested_at, approval });
  }
  return feed;
}

/** The commands, tool calls and thinking of a turn: how an Agent works, not what it says. */
export function isProcess(item: FeedItem): boolean {
  return (
    item.type === "tool" ||
    item.type === "tools" ||
    (item.type === "event" && (item.entry.kind === "reasoning" || item.entry.kind === "plan"))
  );
}

/** The process of the newest turn: what came after the last message to the Agent. */
export function currentProcess(items: FeedItem[]): FeedItem[] {
  let start = 0;
  items.forEach((item, index) => {
    if (item.type === "message") start = index + 1;
  });
  return items.slice(start).filter(isProcess);
}

/** A piece of text for display: prose, or the inside of a fenced code block. */
export interface TextSegment {
  code: boolean;
  text: string;
}

/**
 * Splits text on ``` fences, which are not shown. A fence left open (a reply still being written) keeps the rest as
 * code. This is all the formatting of text shown as written; what an agent says is drawn by `Markdown`.
 */
export function splitFences(text: string): TextSegment[] {
  const segments: TextSegment[] = [];
  let code = false;
  let held: string[] = [];
  const flush = () => {
    if (held.length > 0) segments.push({ code, text: held.join("\n") });
    held = [];
  };
  for (const line of text.split(/\r?\n/)) {
    if (/^\s*```/.test(line)) {
      flush();
      code = !code;
    } else {
      held.push(line);
    }
  }
  flush();
  return segments;
}

/** "14:05" in local time, or `null` when there is no valid instant. */
export function clock(at: string | null): string | null {
  const date = at === null ? null : new Date(at);
  if (!date || Number.isNaN(date.getTime())) return null;
  return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
}

/** The last segment of a path in either separator style. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
}

/** A small stable number for an Agent id, to pick one of a few accents. */
export function accentOf(agentId: string, accents: number): number {
  let hash = 0;
  for (const char of agentId) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return hash % accents;
}
