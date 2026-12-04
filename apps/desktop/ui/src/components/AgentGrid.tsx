import { AnimatePresence, MotionConfig, motion, useDragControls, type DragControls } from "motion/react";
import { useEffect, useLayoutEffect, useRef, useState, type PointerEvent, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, RuntimeDto } from "../api/types";
import { cardSizeOf, type CardSize } from "../cardSize";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { useEvents } from "../state/EventsProvider";
import { preferencesUpdate, useSettings } from "../state/SettingsProvider";
import { AgentCard } from "./AgentCard";
import { Button } from "./Button";
import { EmptyAgents } from "./EmptyAgents";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./AgentGrid.module.css";

/** Where the person put each card, by agent id; kept on this computer only. */
export const LAYOUT_KEY = "cortex.agentLayout";
const GAP = 28;
const PADDING = 20;
/** How long a message between two agents keeps its arrow, and the reader beside the writer. */
const LINK_MS = 12_000;
/** The arrow forms first; then the reader comes over to the writer. */
const VISIT_DELAY_MS = 800;
const SPRING = { type: "spring", duration: 0.55, bounce: 0.12 } as const;

interface Cell {
  col: number;
  row: number;
}
type Layout = Record<string, Cell>;

interface Link {
  from: string;
  to: string;
  topic: string | null;
  /** The agent that comes over: the reader of the first message of this exchange. */
  visitor: string;
  started: number;
  last: number;
}

function matches(agent: AgentDto, query: string, runtimes: RuntimeDto[]): boolean {
  const needle = query.trim().toLowerCase();
  if (needle === "") return true;
  return [agent.display_name, agent.agent_id, agent.runtime_id, runtimeLabel(agent.runtime_id, runtimes)].some(
    (field) => field.toLowerCase().includes(needle),
  );
}

function readLayout(): Layout {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(LAYOUT_KEY) ?? "{}");
    return typeof value === "object" && value !== null ? (value as Layout) : {};
  } catch {
    return {};
  }
}

const keyOf = (cell: Cell) => `${cell.col},${cell.row}`;
const adjacent = (a: Cell, b: Cell) => Math.abs(a.col - b.col) + Math.abs(a.row - b.row) === 1;

/** Every card in a cell of its own: the saved cell when it is still free and fits, else the first free one. */
function place(ids: string[], layout: Layout, cols: number): Map<string, Cell> {
  const placed = new Map<string, Cell>();
  const taken = new Set<string>();
  for (const id of ids) {
    const cell = layout[id];
    if (cell && Number.isInteger(cell.col) && Number.isInteger(cell.row) && cell.col < cols && !taken.has(keyOf(cell))) {
      placed.set(id, { col: cell.col, row: cell.row });
      taken.add(keyOf(cell));
    }
  }
  let next = 0;
  for (const id of ids) {
    if (placed.has(id)) continue;
    while (taken.has(`${next % cols},${Math.floor(next / cols)}`)) next += 1;
    const cell = { col: next % cols, row: Math.floor(next / cols) };
    placed.set(id, cell);
    taken.add(keyOf(cell));
  }
  return placed;
}

/** The reader of a live exchange sits beside the writer for a while; it goes back to its own cell afterwards. */
function withVisits(placed: Map<string, Cell>, links: Link[], cols: number, now: number): Map<string, Cell> {
  const cells = new Map(placed);
  for (const link of links) {
    if (now - link.started < VISIT_DELAY_MS) continue;
    const host = link.visitor === link.to ? link.from : link.to;
    const at = cells.get(host);
    const own = cells.get(link.visitor);
    if (!at || !own || adjacent(at, own)) continue;
    const taken = new Set([...cells].filter(([id]) => id !== link.visitor).map(([, cell]) => keyOf(cell)));
    const spot = [
      { col: at.col + 1, row: at.row },
      { col: at.col - 1, row: at.row },
      { col: at.col, row: at.row + 1 },
      { col: at.col, row: at.row - 1 },
    ].find((cell) => cell.col >= 0 && cell.col < cols && cell.row >= 0 && !taken.has(keyOf(cell)));
    if (spot) cells.set(link.visitor, spot);
  }
  return cells;
}

/** The messages agents write to each other, as they arrive in this window, one exchange per pair. */
function useLinks(visible: Set<string>): { links: Link[]; now: number } {
  const { events } = useEvents();
  const [links, setLinks] = useState<Link[]>([]);
  const [now, setNow] = useState(() => Date.now());
  const seen = useRef<number | null>(null);

  useEffect(() => {
    const newest = events[0]?.seq ?? 0;
    // What was there before this page opened is history: only messages from now on are drawn.
    const since = seen.current ?? newest;
    seen.current = Math.max(since, newest);
    const fresh = events
      .filter((event) => event.seq > since && event.type === "message.sent" && event.senderId && event.readerId)
      .reverse();
    if (fresh.length === 0) return;
    const at = Date.now();
    setNow(at);
    setLinks((held) => {
      let next = held.filter((link) => at - link.last < LINK_MS);
      for (const event of fresh) {
        const from = event.senderId as string;
        const to = event.readerId as string;
        if (from === to) continue;
        const same = next.find((link) => (link.from === from && link.to === to) || (link.from === to && link.to === from));
        next = next.filter((link) => link !== same);
        next.push(
          same
            ? { ...same, from, to, topic: event.topic, last: at }
            : { from, to, topic: event.topic, visitor: to, started: at, last: at },
        );
      }
      return next;
    });
  }, [events]);

  // Wake up at the next moment something changes: a visit starts or an exchange ends.
  useEffect(() => {
    const moments = links.flatMap((link) => [link.started + VISIT_DELAY_MS, link.last + LINK_MS]).filter((t) => t > now);
    if (moments.length === 0) return;
    const timer = setTimeout(() => setNow(Date.now()), Math.min(...moments) - now + 10);
    return () => clearTimeout(timer);
  }, [links, now]);

  return { links: links.filter((link) => now - link.last < LINK_MS && visible.has(link.from) && visible.has(link.to)), now };
}

interface ArrowProps {
  link: Link;
  from: Cell;
  to: Cell;
  size: CardSize;
  names: Map<string, string>;
}

/** A message on its way: a curve that draws itself from the writer to the reader, an arrowhead and a moving dot. */
function Arrow({ link, from, to, size, names }: ArrowProps) {
  const center = (cell: Cell) => ({
    x: cell.col * (size.width + GAP) + size.width / 2,
    y: cell.row * (size.height + GAP) + size.height / 2,
  });
  const a = center(from);
  const b = center(to);
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  // Leave each card at its edge, along the line between the two centres.
  const edge = (sign: number) => {
    const scale = Math.min(Math.abs((size.width / 2 + 4) / (dx || 1e-6)), Math.abs((size.height / 2 + 4) / (dy || 1e-6)));
    return sign > 0 ? { x: a.x + dx * scale, y: a.y + dy * scale } : { x: b.x - dx * scale, y: b.y - dy * scale };
  };
  const start = edge(1);
  const end = edge(-1);
  const length = Math.hypot(end.x - start.x, end.y - start.y) || 1;
  const bend = Math.min(60, length * 0.25);
  const control = {
    x: (start.x + end.x) / 2 - ((end.y - start.y) / length) * bend,
    y: (start.y + end.y) / 2 + ((end.x - start.x) / length) * bend,
  };
  const d = `M ${start.x} ${start.y} Q ${control.x} ${control.y} ${end.x} ${end.y}`;
  const angle = (Math.atan2(end.y - control.y, end.x - control.x) * 180) / Math.PI;
  const label = `${names.get(link.from) ?? "Agent"} → ${names.get(link.to) ?? "agent"}${link.topic ? ` · ${link.topic}` : ""}`;

  return (
    <motion.g initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0, transition: { duration: 0.25 } }}>
      <title>{label}</title>
      <motion.path
        className={styles.linkHit}
        initial={{ d }}
        animate={{ d }}
        transition={SPRING}
      />
      <motion.path
        className={styles.link}
        initial={{ d, pathLength: 0 }}
        animate={{ d, pathLength: 1 }}
        transition={{ d: SPRING, pathLength: { duration: 0.7, ease: [0.23, 1, 0.32, 1] } }}
      />
      <motion.path
        className={styles.head}
        d="M -9 -5.5 L 0 0 L -9 5.5"
        initial={{ x: end.x, y: end.y, rotate: angle, opacity: 0 }}
        animate={{ x: end.x, y: end.y, rotate: angle, opacity: 1 }}
        transition={{ default: SPRING, opacity: { delay: 0.55, duration: 0.2 } }}
      />
      <motion.circle r={3.5} className={styles.dot} initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={{ delay: 0.7 }}>
        <animateMotion dur="1.6s" repeatCount="indefinite" path={d} />
      </motion.circle>
    </motion.g>
  );
}

function Tile({
  cell,
  draggable,
  onDrop,
  children,
}: {
  cell: Cell;
  draggable: boolean;
  onDrop: (point: { x: number; y: number }) => void;
  children: (grab: (event: PointerEvent<HTMLElement>) => void) => ReactNode;
}) {
  const controls: DragControls = useDragControls();
  const [dragging, setDragging] = useState(false);
  const grab = (event: PointerEvent<HTMLElement>) => {
    // Buttons on the header keep their click; only the header itself moves the card.
    if (!draggable || (event.target instanceof Element && event.target.closest("button, a, input"))) return;
    controls.start(event);
  };
  return (
    <motion.div
      layout
      transition={SPRING}
      drag={draggable}
      dragListener={false}
      dragControls={controls}
      dragMomentum={false}
      dragSnapToOrigin
      onDragStart={() => setDragging(true)}
      onDragEnd={(event) => {
        setDragging(false);
        if ("clientX" in event) onDrop({ x: event.clientX, y: event.clientY });
      }}
      className={`${styles.tile} ${dragging ? styles.dragging : ""}`}
      style={{ gridColumn: cell.col + 1, gridRow: cell.row + 1 }}
    >
      {children(grab)}
    </motion.div>
  );
}

export function AgentGrid({ query, onAdd }: { query: string; onAdd: () => void }) {
  const { state, selectAgent, dismissSyncError, reload } = useAgents();
  const { preferences, savePreferences } = useSettings();
  // A drag shows its size here until the Core has saved it; then the saved size is what every card shows.
  const [draft, setDraft] = useState<CardSize | null>(null);
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [layout, setLayout] = useState<Layout>(readLayout);
  const [width, setWidth] = useState(0);
  const areaRef = useRef<HTMLDivElement>(null);
  const boardRef = useRef<HTMLDivElement>(null);
  const size = draft ?? cardSizeOf(preferences);
  const visible = state.agents.filter((agent) => matches(agent, query, state.runtimes));
  const filtering = query.trim() !== "";
  const { links, now } = useLinks(new Set(visible.map((agent) => agent.agent_id)));

  useLayoutEffect(() => {
    const area = areaRef.current;
    if (!area) return;
    const measure = () => setWidth(area.clientWidth - PADDING * 2);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(area);
    return () => observer.disconnect();
  }, []);

  const cols = Math.max(1, Math.floor((width + GAP) / (size.width + GAP)));
  const ids = visible.map((agent) => agent.agent_id);
  // While a filter narrows the list the cards close up; the saved places come back with the whole list.
  const placed = place(ids, filtering ? {} : layout, cols);
  const cells = withVisits(placed, links, cols, now);
  const names = new Map(state.agents.map((agent) => [agent.agent_id, agent.display_name]));
  const ordered = [...visible].sort((a, b) => {
    const ca = cells.get(a.agent_id) as Cell;
    const cb = cells.get(b.agent_id) as Cell;
    return ca.row - cb.row || ca.col - cb.col;
  });
  const rows = Math.max(1, ...[...cells.values()].map((cell) => cell.row + 1));

  const drop = (agentId: string, point: { x: number; y: number }) => {
    const board = boardRef.current?.getBoundingClientRect();
    if (!board) return;
    const target = {
      col: Math.min(cols - 1, Math.max(0, Math.floor((point.x - board.left + GAP / 2) / (size.width + GAP)))),
      row: Math.max(0, Math.floor((point.y - board.top + GAP / 2) / (size.height + GAP))),
    };
    const from = placed.get(agentId);
    if (!from || keyOf(from) === keyOf(target)) return;
    const next: Layout = Object.fromEntries(placed);
    // A card dropped on another trades places with it.
    const other = [...placed].find(([, cell]) => keyOf(cell) === keyOf(target))?.[0];
    if (other) next[other] = from;
    next[agentId] = target;
    setLayout(next);
    localStorage.setItem(LAYOUT_KEY, JSON.stringify(next));
  };

  const resizeEnd = async (next: CardSize) => {
    setFailure(null);
    try {
      if (preferences) {
        await savePreferences(preferencesUpdate(preferences, { card_width: next.width, card_height: next.height }));
      }
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setDraft(null);
    }
  };

  let content;
  if (state.loadError) {
    content = (
      <div className={styles.message}>
        <ErrorNotice error={state.loadError} />
        <div>
          <Button onClick={reload}>Retry</Button>
        </div>
      </div>
    );
  } else if (!state.loaded) {
    content = <p className={styles.empty} data-loading>Loading agents…</p>;
  } else if (state.agents.length === 0) {
    content = <EmptyAgents onAdd={onAdd} />;
  } else if (visible.length === 0) {
    content = <p className={styles.empty}>No agents match the filter.</p>;
  } else {
    content = (
      <MotionConfig reducedMotion="user">
        <div
          ref={boardRef}
          className={styles.board}
          style={{
            gridTemplateColumns: `repeat(${cols}, ${size.width}px)`,
            gridTemplateRows: `repeat(${rows}, ${size.height}px)`,
            gap: GAP,
          }}
        >
          {ordered.map((agent) => (
            <Tile
              key={agent.agent_id}
              cell={cells.get(agent.agent_id) as Cell}
              draggable={!filtering}
              onDrop={(point) => drop(agent.agent_id, point)}
            >
              {(grab) => (
                <AgentCard
                  agent={agent}
                  project={state.projects.find((project) => project.project_id === agent.project_id)}
                  selected={state.selectedId === agent.agent_id}
                  onSelect={() => selectAgent(agent.agent_id)}
                  size={size}
                  onResize={setDraft}
                  onResizeEnd={(next) => void resizeEnd(next)}
                  onGrab={filtering ? undefined : grab}
                />
              )}
            </Tile>
          ))}
          <svg className={styles.links} aria-hidden="true">
            <AnimatePresence>
              {links.map((link) => {
                const from = cells.get(link.from);
                const to = cells.get(link.to);
                return from && to ? (
                  <Arrow key={[link.from, link.to].sort().join("|")} link={link} from={from} to={to} size={size} names={names} />
                ) : null;
              })}
            </AnimatePresence>
          </svg>
        </div>
      </MotionConfig>
    );
  }

  return (
    <div className={styles.area} ref={areaRef}>
      {state.syncError ? (
        <div className={styles.sync}>
          <ErrorNotice error={state.syncError} onDismiss={dismissSyncError} />
        </div>
      ) : null}
      {failure ? (
        <div className={styles.sync}>
          <ErrorNotice error={failure} onDismiss={() => setFailure(null)} />
        </div>
      ) : null}
      {content}
    </div>
  );
}
