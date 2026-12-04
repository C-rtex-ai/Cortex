import { useId, useLayoutEffect, useMemo, useRef, useState, type MouseEvent, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { ApprovalDto, ErrorDto } from "../api/types";
import { accentOf, clock, fileName, splitFences, type FeedItem, type ToolItem } from "../feed";
import { plainApprovalReason } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useSettings } from "../state/SettingsProvider";
import { shortId } from "./AgentCard";
import { Button } from "./Button";
import { ContextMenu, useContextMenu } from "./ContextMenu";
import { ErrorNotice } from "./ErrorNotice";
import { Markdown } from "./Markdown";
import {
  CopyButton,
  correctionOf,
  messageHost,
  messageMenu,
  quote,
  REACTION_CHOICES,
  Reactions,
  Receipt,
  useReactions,
  type ReceiptState,
} from "./MessageKit";
import { StateIndicator } from "./StateIndicator";
import { VoicePlayer } from "./VoicePlayer";
import styles from "./Feed.module.css";

/** How close to the end counts as "following" the feed. */
const FOLLOW_THRESHOLD_PX = 24;
/** The feed draws this many items from the end; "Show earlier" adds as many again. */
const WINDOW = 200;
const ACCENTS = [styles.a0, styles.a1, styles.a2, styles.a3];

const accentClass = (agentId: string) => ACCENTS[accentOf(agentId, ACCENTS.length)];

function Time({ at }: { at: string | null }) {
  const text = clock(at);
  if (!text || !at) return null;
  return (
    <time className={styles.time} dateTime={at} title={new Date(at).toLocaleString()}>
      {text}
    </time>
  );
}

/** Text as written (the person's own, and diagnostics): lines, and fenced code as a preformatted block. */
function RichText({ text }: { text: string }) {
  return (
    <>
      {splitFences(text).map((segment, index) =>
        segment.code ? (
          <pre key={index} className={styles.code}>
            {segment.text}
          </pre>
        ) : (
          segment.text.split("\n").map((line, row) => (
            <div key={`${index}-${row}`} className={styles.line}>
              {line === "" ? " " : line}
            </div>
          ))
        ),
      )}
    </>
  );
}

/** An Agent by the name the Core lists now, else the one the entry recorded, else its short id. */
function Peer({ agentId, name }: { agentId: string; name: string | null }) {
  const { state } = useAgents();
  const label = state.agents.find((agent) => agent.agent_id === agentId)?.display_name ?? name ?? shortId(agentId);
  return (
    <span className={`${styles.peer} ${accentClass(agentId)}`}>
      <span className={styles.peerDot} aria-hidden="true" />
      {label}
    </span>
  );
}

/** A disclosure the keyboard and a screen reader can operate: the header is the button. */
function Expandable({
  label,
  mark,
  at,
  children,
}: {
  label: ReactNode;
  mark?: ReactNode;
  at?: string | null;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  return (
    <div className={styles.expandable}>
      <div className={styles.head}>
        <button
          type="button"
          className={styles.toggle}
          aria-expanded={open}
          aria-controls={open ? bodyId : undefined}
          onClick={() => setOpen((value) => !value)}
        >
          {label}
        </button>
        {mark}
        {at !== undefined ? <Time at={at} /> : null}
      </div>
      {open ? (
        <div id={bodyId} className={styles.body}>
          {children}
        </div>
      ) : null}
    </div>
  );
}

function ToolMark({ state }: { state: ToolItem["state"] }) {
  if (state === "running") {
    return (
      <span className={styles.mark}>
        <span className={styles.spinner} aria-hidden="true" />
        running
      </span>
    );
  }
  if (state === "ok") return <span className={styles.okDot} role="img" aria-label="completed" title="completed" />;
  return <span className={`${styles.mark} ${styles.bad}`}>{state}</span>;
}

/** What a tool call is called: the kind alone unless the CLI named something. */
function toolLabel(tool: ToolItem): { verb: string; subject: string | null; title?: string } {
  const target = tool.target;
  switch (tool.tool) {
    case "read":
      return { verb: "Read", subject: target && fileName(target), title: target ?? undefined };
    case "edit":
      return { verb: "Edit", subject: target && fileName(target), title: target ?? undefined };
    case "search":
      return { verb: "Search", subject: target };
    case "fetch":
      return { verb: "Fetch", subject: target };
    case "execute":
      return { verb: "Run", subject: target };
    case "plan":
      return { verb: tool.name ?? "Plan", subject: target };
    default:
      return { verb: tool.name ?? "Tool", subject: target };
  }
}

function ToolDetails({ tool }: { tool: ToolItem }) {
  if (tool.tool === "execute") {
    // The command and what it printed, as a terminal shows them.
    return (
      <pre className={styles.terminal}>
        {tool.target ? <span className={styles.prompt}>{`$ ${tool.target}\n`}</span> : null}
        {tool.output ?? (tool.target ? "" : "No command or output reported.")}
      </pre>
    );
  }
  const nothing = !tool.target && !tool.output && !tool.name;
  return (
    <>
      {tool.name ? <div className={styles.fact}>{tool.name}</div> : null}
      {tool.target ? <div className={styles.fact}>{tool.target}</div> : null}
      {tool.output ? <pre className={styles.terminal}>{tool.output}</pre> : null}
      {nothing ? <div className={styles.fact}>No details reported.</div> : null}
    </>
  );
}

function ToolRow({ tool, withTime = true }: { tool: ToolItem; withTime?: boolean }) {
  const { verb, subject, title } = toolLabel(tool);
  return (
    <Expandable
      label={
        <>
          <span className={styles.verb}>{verb}</span>
          {subject ? (
            <span className={styles.subject} title={title ?? subject}>
              {subject}
            </span>
          ) : null}
        </>
      }
      mark={<ToolMark state={tool.state} />}
      at={withTime ? tool.at : undefined}
    >
      <ToolDetails tool={tool} />
    </Expandable>
  );
}

function ApprovalCard({ approval }: { approval: ApprovalDto }) {
  const { decide } = useSettings();
  const [deciding, setDeciding] = useState(false);
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const answer = async (allow: boolean) => {
    setDeciding(true);
    setFailure(null);
    try {
      await decide(approval.approval_id, allow);
    } catch (reason) {
      setFailure(toErrorDto(reason));
      setDeciding(false);
    }
  };
  return (
    <div role="group" aria-label={`Permission ${approval.tool} ${approval.summary}`} className={styles.approval}>
      <div className={styles.head}>
        <span className={styles.verb}>Permission requested</span>
        <span className={`${styles.mark} ${approval.risk === "high" ? styles.bad : ""}`}>{approval.risk} risk</span>
        <Time at={approval.requested_at} />
      </div>
      <div className={styles.fact} title={approval.summary}>
        {approval.tool} {approval.summary}
      </div>
      <div className={styles.meta}>{plainApprovalReason(approval.reason)}</div>
      {failure ? <ErrorNotice error={failure} onDismiss={() => setFailure(null)} /> : null}
      <div className={styles.actions}>
        <Button size="sm" variant="primary" disabled={deciding} onClick={() => void answer(true)}>
          Allow
        </Button>
        <Button size="sm" disabled={deciding} onClick={() => void answer(false)}>
          Deny
        </Button>
      </div>
    </div>
  );
}

function Event({ item }: { item: Extract<FeedItem, { type: "event" }> }) {
  const { entry } = item;
  switch (entry.kind) {
    case "plan":
      return (
        <div className={styles.note}>
          <span className={styles.verb}>Plan</span> {entry.completed} of {entry.total} steps done
          <Time at={item.at} />
        </div>
      );
    case "reasoning":
      return (
        <Expandable
          label={<span className={styles.verb}>Reasoning</span>}
          mark={<span className={styles.mark}>reported by the model</span>}
          at={item.at}
        >
          <Markdown text={entry.text} />
        </Expandable>
      );
    case "denied":
      return (
        <div className={styles.note}>
          <span className={`${styles.verb} ${styles.bad}`}>Permission denied</span>
          <Time at={item.at} />
        </div>
      );
    case "turn":
      return (
        <div className={styles.note}>
          <span className={`${styles.verb} ${entry.outcome === "failed" ? styles.bad : ""}`}>
            {entry.outcome === "failed" ? "Turn failed" : "Turn completed"}
          </span>
          {entry.cause ? <span className={styles.meta}> {entry.cause.replace(/_/g, " ")}</span> : null}
          <Time at={item.at} />
          {entry.message ? (
            <div className={`${styles.block} ${styles.text}`}>
              {entry.outcome === "failed" ? <RichText text={entry.message} /> : <Markdown text={entry.message} />}
            </div>
          ) : null}
        </div>
      );
    case "delegation": {
      const peer = <Peer agentId={entry.peer.agent_id} name={entry.peer.name} />;
      return (
        <div className={styles.note}>
          {entry.phase === "created" ? (
            entry.direction === "out" ? (
              <>
                <span className={styles.verb}>Delegated</span> to {peer}
              </>
            ) : (
              <>
                {peer} <span className={styles.verb}>delegated</span> a task to this agent
              </>
            )
          ) : entry.direction === "out" ? (
            <>
              {peer} <span className={styles.verb}>finished</span> the delegated task
            </>
          ) : (
            <>
              <span className={styles.verb}>Finished</span> the task from {peer}
            </>
          )}
          {entry.outcome ? <span className={styles.meta}> {entry.outcome}</span> : null}
          <Time at={item.at} />
          {entry.title ? <div className={`${styles.block} ${styles.meta}`}>{entry.title}</div> : null}
        </div>
      );
    }
  }
}

/** What a chat adds to a message (WIT-61): its ticks, its edit mark, its reactions and its right-click menu. */
interface ChatMarks {
  receipt?: ReceiptState;
  edited: boolean;
  reactions: string[];
  onReact: (emoji: string) => void;
  onMenu: (event: MouseEvent<HTMLElement>) => void;
}

function Item({ item, agentId, marks }: { item: FeedItem; agentId: string; marks?: ChatMarks }) {
  switch (item.type) {
    case "message": {
      const { from } = item;
      if (from.type === "user") {
        return (
          <div className={`${styles.userRow} ${messageHost}`}>
            {marks ? <CopyButton text={item.text} /> : null}
            <div className={styles.bubble} onContextMenu={marks?.onMenu}>
              <RichText text={item.text} />
              {item.voice ? (
                <div className={styles.voice}>
                  <VoicePlayer clip={item.voice} />
                </div>
              ) : null}
              {marks ? <Reactions list={marks.reactions} onToggle={marks.onReact} /> : null}
              <span className={styles.foot}>
                {marks?.edited ? <span className={styles.edited}>edited</span> : null}
                <Time at={item.at} />
                {marks?.receipt ? <Receipt state={marks.receipt} /> : null}
              </span>
            </div>
          </div>
        );
      }
      return (
        <div className={`${styles.agentRow} ${messageHost}`}>
          <div className={`${styles.incoming} ${from.type === "agent" ? accentClass(from.agent_id) : ""}`} onContextMenu={marks?.onMenu}>
            <div className={styles.head}>
              {from.type === "agent" ? (
                <Peer agentId={from.agent_id} name={from.name} />
              ) : (
                <span className={styles.verb}>Task{from.title ? `: ${from.title}` : ""}</span>
              )}
              <Time at={item.at} />
            </div>
            <Markdown text={item.text} />
            {marks ? <Reactions list={marks.reactions} onToggle={marks.onReact} /> : null}
          </div>
          {marks ? <CopyButton text={item.text} /> : null}
        </div>
      );
    }
    case "response":
      return (
        <div className={`${styles.agentRow} ${messageHost}`}>
          <div className={`${styles.response} ${accentClass(agentId)}`} onContextMenu={marks?.onMenu}>
            <Markdown text={item.text} />
            {marks ? <Reactions list={marks.reactions} onToggle={marks.onReact} /> : null}
            <span className={styles.foot}>
              <Time at={item.at} />
            </span>
          </div>
          {marks ? <CopyButton text={item.text} /> : null}
        </div>
      );
    case "error":
      // One tag for the block; the lines are the diagnostic text.
      return (
        <div className={styles.stderr}>
          <span className={styles.tag}>stderr</span>
          <RichText text={item.text} />
        </div>
      );
    case "tool":
      return <ToolRow tool={item} />;
    case "tools":
      return (
        <Expandable label={<span className={styles.verb}>{item.label}</span>} mark={<ToolMark state={item.state} />} at={item.at}>
          <div className={styles.nested}>
            {item.tools.map((tool) => (
              <ToolRow key={tool.key} tool={tool} withTime={false} />
            ))}
          </div>
        </Expandable>
      );
    case "event":
      return <Event item={item} />;
    case "status":
      return (
        <div className={styles.note}>
          <span className={styles.meta}>State </span>
          <StateIndicator state={item.state} label />
          <Time at={item.at} />
        </div>
      );
    case "approval":
      return <ApprovalCard approval={item.approval} />;
  }
}

/** A direct chat's own: what it can tell of the Agent and what its menu does. */
export interface FeedChat {
  /** The Agent takes instructions now: what is sent reaches it. */
  alive: boolean;
  /** It answers now. */
  working: boolean;
  onReply: (quoted: string) => void;
  /** Edits the person's latest message; absent while nothing can be sent. */
  onEdit?: (text: string) => void;
}

type UserMessage = Extract<FeedItem, { type: "message" }>;
const fromUser = (item: FeedItem): item is UserMessage => item.type === "message" && item.from.type === "user";

/** The person's corrections ("edit and tell") applied to the message before them, and not shown on their own. */
function applyCorrections(items: FeedItem[]): { items: FeedItem[]; edited: Set<string> } {
  const out: FeedItem[] = [];
  const edited = new Set<string>();
  let last = -1;
  for (const item of items) {
    if (fromUser(item)) {
      const fix = correctionOf(item.text);
      if (fix && fix.sequence === null && last >= 0) {
        out[last] = { ...(out[last] as UserMessage), text: fix.text };
        edited.add(out[last].key);
        continue;
      }
      last = out.length;
    }
    out.push(item);
  }
  return { items: out, edited };
}

/** The ticks of each of the person's messages, read from what followed it. */
function receipts(items: FeedItem[], alive: boolean, working: boolean): Map<string, ReceiptState> {
  const out = new Map<string, ReceiptState>();
  const mine = items.flatMap((item, index) => (fromUser(item) ? [index] : []));
  mine.forEach((start, order) => {
    const end = mine[order + 1] ?? items.length;
    const after = items.slice(start + 1, end);
    const latest = end === items.length;
    const answered = after.some((item) => item.type === "response");
    const taken = answered || after.some((item) => item.type !== "status") || (latest && working);
    out.set(
      items[start].key,
      answered && (!latest || !working) ? "executed" : taken ? "read" : alive ? "delivered" : "sent",
    );
  });
  return out;
}

interface FeedProps {
  items: FeedItem[];
  /** The Agent whose feed it is: its replies take its accent. */
  agentId: string;
  /** Output lines the Core let go of before the first one held. */
  dropped: number;
  emptyText: string;
  /** Given in a direct chat: the messages take ticks, a copy button and a right-click menu (WIT-61). */
  chat?: FeedChat;
}

/**
 * The chronological feed of one Agent. It follows the end only while the reader is there; scrolled up, it stays put
 * and counts what came since. Long sessions draw the last items only.
 */
/** Rows of process (commands, tool calls, thinking) drawn as the feed draws them, for the `working…` popover. */
export function ProcessList({ items, agentId }: { items: FeedItem[]; agentId: string }) {
  return (
    <div className={styles.process}>
      {items.map((item) => (
        <div key={item.key} className={styles.item} data-type={item.type}>
          {/* Here the thinking is what is looked for: it shows open. */}
          {item.type === "event" && item.entry.kind === "reasoning" ? (
            <div className={styles.note}>
              <span className={styles.verb}>Thinking</span>
              <div className={styles.block}>
                <Markdown text={item.entry.text} />
              </div>
            </div>
          ) : (
            <Item item={item} agentId={agentId} />
          )}
        </div>
      ))}
    </div>
  );
}

export function Feed({ items: given, agentId, dropped, emptyText, chat }: FeedProps) {
  const { items, edited } = useMemo(() => (chat ? applyCorrections(given) : { items: given, edited: new Set<string>() }), [given, chat]);
  const ticks = useMemo(() => (chat ? receipts(items, chat.alive, chat.working) : null), [items, chat]);
  const reactions = useReactions();
  const menu = useContextMenu<FeedItem>();
  let lastMine: string | undefined;
  for (const item of items) if (fromUser(item)) lastMine = item.key;
  const opened = menu.open?.target;
  const said = opened && (opened.type === "message" || opened.type === "response") ? opened : null;
  const reactionId = (item: FeedItem) => `${agentId}:${item.key}:${item.at ?? ""}`;
  const marksOf = (item: FeedItem): ChatMarks | undefined =>
    chat && (item.type === "message" || item.type === "response")
      ? {
          receipt: ticks?.get(item.key),
          edited: edited.has(item.key),
          reactions: reactions.of(reactionId(item)),
          onReact: (emoji) => reactions.toggle(reactionId(item), emoji),
          onMenu: (event) => menu.openAt(event, item),
        }
      : undefined;
  const container = useRef<HTMLDivElement>(null);
  const following = useRef(true);
  // How many items had been seen when the reader last was at the end.
  const [seen, setSeen] = useState(items.length);
  const [shown, setShown] = useState(WINDOW);
  const visible = items.length > shown ? items.slice(-shown) : items;
  const unseen = Math.max(0, items.length - seen);

  const onScroll = () => {
    const el = container.current;
    if (!el) return;
    following.current = el.scrollHeight - el.scrollTop - el.clientHeight < FOLLOW_THRESHOLD_PX;
    if (following.current) setSeen(items.length);
  };

  useLayoutEffect(() => {
    const el = container.current;
    if (el && following.current) {
      el.scrollTop = el.scrollHeight;
      setSeen(items.length);
    }
  }, [items]);

  const jumpToEnd = () => {
    const el = container.current;
    if (el) el.scrollTop = el.scrollHeight;
    following.current = true;
    setSeen(items.length);
  };

  return (
    <div className={styles.wrap}>
      {/* The feed grows twice a second: announcing it would drown a screen reader. */}
      <div
        ref={container}
        className={styles.feed}
        role="log"
        aria-label="Agent output"
        aria-live="off"
        tabIndex={0}
        onScroll={onScroll}
      >
        {dropped > 0 ? (
          <p className={styles.dropped}>
            {dropped === 1 ? "1 earlier line was dropped" : `${dropped} earlier lines were dropped`}
          </p>
        ) : null}
        {visible.length < items.length ? (
          <Button size="sm" className={styles.earlier} onClick={() => setShown((count) => count + WINDOW)}>
            {`Show earlier (${items.length - visible.length})`}
          </Button>
        ) : null}
        {items.length === 0 ? <p className={styles.empty}>{emptyText}</p> : null}
        {visible.map((item) => (
          <div key={item.key} className={styles.item} data-type={item.type}>
            <Item item={item} agentId={agentId} marks={marksOf(item)} />
          </div>
        ))}
      </div>
      {chat && menu.open && said ? (
        <ContextMenu
          key={menu.open.id}
          anchor={menu.open.at}
          label="Message"
          onClose={menu.close}
          reactions={{
            choices: REACTION_CHOICES,
            chosen: reactions.of(reactionId(said)),
            onPick: (emoji) => reactions.toggle(reactionId(said), emoji),
          }}
          items={messageMenu({
            text: said.text,
            onReply: () => chat.onReply(quote(said.text)),
            onEdit: chat.onEdit && said.key === lastMine ? () => chat.onEdit?.(said.text) : undefined,
          })}
        />
      ) : null}
      {unseen > 0 ? (
        <button type="button" className={styles.pill} title="Jump to the latest" onClick={jumpToEnd}>
          {unseen} new
        </button>
      ) : null}
    </div>
  );
}
