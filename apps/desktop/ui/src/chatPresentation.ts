import { Lexer } from "marked";

import { isReplying } from "./agentActions";
import type { AgentDto, AgentWorkDto } from "./api/types";

/**
 * How the chats present what agents say (WIT-58): long answers in readable blocks, each agent in its own tone, and
 * what an agent is doing right now.
 */

/** About how long one block of an answer gets before the next one starts. */
export const BLOCK_CHARS = 700;

/**
 * `text` cut into blocks of about `max` characters, only between the top-level Markdown blocks (paragraphs, lists,
 * headings, code), so a code block, a list or a table is never cut. A text the parser gives up on stays whole.
 */
export function splitBlocks(text: string, max: number = BLOCK_CHARS): string[] {
  let tokens;
  try {
    tokens = new Lexer({ gfm: true, breaks: true }).lex(text);
  } catch {
    return [text];
  }
  const blocks: string[] = [];
  let current = "";
  for (const token of tokens) {
    const raw = token.raw;
    if (current.trim() !== "" && token.type !== "space" && current.length + raw.length > max) {
      blocks.push(current.trim());
      current = "";
    }
    current += raw;
  }
  if (current.trim() !== "") blocks.push(current.trim());
  return blocks.length > 0 ? blocks : [text];
}

/** A muted hue per agent, the same in every chat, so two agents' bubbles read apart. */
export function agentTone(agentId: string): string {
  let hash = 0;
  for (const char of agentId) hash = (hash * 31 + char.charCodeAt(0)) >>> 0;
  return `hsl(${hash % 360} 32% 58%)`;
}

/** What an agent is doing now, as the chats say it. */
export type ActivityKind = "typing" | "thinking" | "tools" | "waiting";

export interface Activity {
  kind: ActivityKind;
  label: string;
}

const LABELS: Record<ActivityKind, string> = {
  typing: "typing",
  thinking: "thinking",
  tools: "running tools",
  waiting: "waiting for an answer",
};

/**
 * What `agent` is doing in its turn, from the phase its runtime reports: tools for commands and tests, typing while it
 * writes (code or its answer), waiting while a permission waits for a person, thinking otherwise. `null` when it
 * takes no turn.
 */
export function activityOf(agent: AgentDto, work: AgentWorkDto | undefined): Activity | null {
  const taking = agent.state === "BUSY" || isReplying(agent, work);
  if (!taking) return null;
  let kind: ActivityKind;
  switch (work?.phase) {
    case "running_commands":
    case "running_tests":
      kind = "tools";
      break;
    case "awaiting_approval":
    case "blocked":
      kind = "waiting";
      break;
    case "writing_code":
    case "fixing":
    case "finished":
      kind = "typing";
      break;
    default:
      kind = "thinking";
  }
  return { kind, label: LABELS[kind] };
}
