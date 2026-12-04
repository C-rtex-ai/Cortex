import {
  Bot,
  Brain,
  Check,
  CircleAlert,
  FilePen,
  FileText,
  Files,
  Globe,
  ListChecks,
  MessageSquare,
  Search,
  SquareTerminal,
  Wrench,
  X,
  type LucideIcon,
} from "lucide-react";

import type { AgentDto } from "../api/types";
import { buildFeed, fileName, splitFences, type FeedItem, type ToolKind, type ToolState } from "../feed";
import { highlight } from "../highlight";
import { useAgents } from "../state/AgentsProvider";
import { isProducingOutput, useAgentOutput } from "../state/useAgentOutput";
import styles from "./MiniTerminal.module.css";

/** The card shows the last few steps; the console has the whole story. */
const VISIBLE_ITEMS = 6;
/** Lines of code or output a step shows under itself. */
const CODE_LINES = 4;
/** One live card reads about once per second; live cards are bounded by `max_active_processes`. */
const CARD_POLL_MS = 1000;

const TOOL_ICON: Record<ToolKind, LucideIcon> = {
  read: FileText,
  search: Search,
  fetch: Globe,
  edit: FilePen,
  execute: SquareTerminal,
  plan: ListChecks,
  other: Wrench,
};

const TOOL_VERB: Record<ToolKind, string> = {
  read: "Read",
  search: "Search",
  fetch: "Fetch",
  edit: "Edit",
  execute: "Run",
  plan: "Plan",
  other: "Tool",
};

function StateMark({ state }: { state: ToolState }) {
  if (state === "running") return <span className={styles.spinner} aria-label="running" />;
  if (state === "ok") return <Check size={12} strokeWidth={2.4} className={styles.ok} aria-label="done" />;
  return <X size={12} strokeWidth={2.4} className={styles.bad} aria-label={state} />;
}

function Code({ text }: { text: string }) {
  const lines = text.split(/\r?\n/);
  const shown = lines.slice(0, CODE_LINES).join("\n");
  return (
    <pre className={styles.code}>
      {highlight(shown)}
      {lines.length > CODE_LINES ? <span className={styles.more}>{`\n… ${lines.length - CODE_LINES} more`}</span> : null}
    </pre>
  );
}

/** One step of the agent, drawn by what it is: thinking, a tool and what it gave back, a message, a reply. */
function Step({ item }: { item: FeedItem }) {
  switch (item.type) {
    case "tool": {
      const Icon = TOOL_ICON[item.tool];
      const target = item.target ? (item.tool === "execute" ? item.target : fileName(item.target)) : (item.name ?? "");
      const showOutput = item.output !== null && (item.tool === "edit" || item.tool === "execute");
      return (
        <div className={styles.step}>
          <div className={styles.head}>
            <Icon size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
            <span className={styles.verb}>{TOOL_VERB[item.tool]}</span>
            <span className={styles.target} title={item.target ?? undefined}>
              {target}
            </span>
            <StateMark state={item.state} />
          </div>
          {showOutput && item.output ? <Code text={item.output} /> : null}
        </div>
      );
    }
    case "tools":
      return (
        <div className={`${styles.step} ${styles.head}`}>
          <Files size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
          <span className={styles.target}>{item.label}</span>
          <StateMark state={item.state} />
        </div>
      );
    case "message": {
      const from = item.from.type === "user" ? "You" : item.from.type === "agent" ? (item.from.name ?? "Agent") : "Task";
      return (
        <div className={`${styles.step} ${styles.head}`}>
          <MessageSquare size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
          <span className={styles.verb}>{from}</span>
          <span className={styles.text}>{item.text}</span>
        </div>
      );
    }
    case "response": {
      const segments = splitFences(item.text);
      const code = segments.find((segment) => segment.code);
      const prose = segments.find((segment) => !segment.code)?.text.trim();
      return (
        <div className={styles.step}>
          {prose ? (
            <div className={styles.head}>
              <Bot size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
              <span className={styles.text}>{prose}</span>
            </div>
          ) : null}
          {code ? <Code text={code.text} /> : null}
        </div>
      );
    }
    case "error":
      return (
        <div className={`${styles.step} ${styles.head} ${styles.error}`}>
          <CircleAlert size={13} strokeWidth={1.9} aria-hidden="true" />
          <span className={styles.text}>{item.text}</span>
        </div>
      );
    case "event": {
      const entry = item.entry;
      if (entry.kind === "reasoning") {
        return (
          <div className={`${styles.step} ${styles.head} ${styles.thinking}`}>
            <Brain size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
            <span className={styles.text}>{entry.text}</span>
          </div>
        );
      }
      if (entry.kind === "plan") {
        return (
          <div className={`${styles.step} ${styles.head}`}>
            <ListChecks size={13} strokeWidth={1.9} className={styles.icon} aria-hidden="true" />
            <span className={styles.verb}>Plan</span>
            <span className={styles.target}>
              {entry.completed} of {entry.total} steps
            </span>
          </div>
        );
      }
      return null;
    }
    default:
      return null;
  }
}

/** The steps worth a line on the card: reasoning, plans and the agent's own words, not every bookkeeping event. */
const shown = (item: FeedItem) =>
  item.type !== "status" &&
  item.type !== "approval" &&
  (item.type !== "event" || item.entry.kind === "reasoning" || item.entry.kind === "plan");

/**
 * What the Agent is doing, on the card front: its last steps as a structured log (thinking, tools, code), newest at
 * the bottom. It is read-only: input stays in the chat, and the real terminal of a terminal-mode Agent is
 * `TerminalView` (ADR 0006).
 */
export function MiniTerminal({ agent }: { agent: AgentDto }) {
  const { state } = useAgents();
  // A live Agent's card reads once even while it is idle, so it shows what came before; it polls only while
  // output may come. A card of a stopped Agent reads nothing.
  useAgentOutput(agent, { intervalMs: CARD_POLL_MS, readWhenIdle: isProducingOutput(agent.state) });
  const items = buildFeed(state.output[agent.agent_id]?.lines ?? []).filter(shown).slice(-VISIBLE_ITEMS);
  // Only a live Agent's output is read, so only there does an empty box mean "nothing yet".
  const live = agent.state === "STARTING" || agent.state === "READY" || agent.state === "BUSY";

  return (
    <div className={styles.terminal} role="log" aria-live="off" aria-label={`${agent.display_name} output`}>
      {items.map((item) => (
        <Step key={item.key} item={item} />
      ))}
      {live && items.length === 0 ? <div className={styles.empty}>Waiting for its first step</div> : null}
    </div>
  );
}
