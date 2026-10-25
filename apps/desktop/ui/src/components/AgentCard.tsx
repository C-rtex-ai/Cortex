import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";

import type { AgentDto, ProjectDto } from "../api/types";
import { NOT_AVAILABLE } from "../notAvailable";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { agentActions } from "../agentActions";
import { workView, type PhaseTone } from "../workPhase";
import { AgentControls, BUSY_REASON } from "./AgentControls";
import { Button } from "./Button";
import { EditAgentDialog } from "./EditAgentDialog";
import { ErrorNotice } from "./ErrorNotice";
import { MiniTerminal } from "./MiniTerminal";
import { StateIndicator } from "./StateIndicator";
import { TerminalView } from "./TerminalView";
import styles from "./AgentCard.module.css";

export function shortId(agentId: string): string {
  return agentId.slice(-8);
}

/** Local, second-precision rendering of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTimestamp(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

function Row({ label, value, title }: { label: string; value: ReactNode; title?: string }) {
  return (
    <div className={styles.row}>
      <span className={styles.key}>{label}</span>
      <span className={styles.value} title={title}>
        {value}
      </span>
    </div>
  );
}

/** The card's own size: a height in pixels and a width in grid columns. */
interface CardSize {
  height: number;
  span: number;
}

const DEFAULT_SIZE: CardSize = { height: 300, span: 1 };
const MIN_HEIGHT = 220;
const MAX_HEIGHT = 900;
const MAX_SPAN = 3;
const HEIGHT_STEP = 20;
/** The `gap` of the agent grid. */
const GRID_GAP = 12;

const sizeKey = (agentId: string) => `cortex.agentCardSize.${agentId}`;

function clampSize({ height, span }: CardSize, columns: number): CardSize {
  return {
    height: Math.min(MAX_HEIGHT, Math.max(MIN_HEIGHT, Math.round(height))),
    span: Math.min(MAX_SPAN, columns, Math.max(1, Math.round(span))),
  };
}

// Storage is a convenience of this window: when it is missing or holds junk, the card keeps its default size.
function loadSize(agentId: string): CardSize {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(sizeKey(agentId)) ?? "null");
    if (saved && typeof saved === "object") {
      const { height, span } = saved as Record<string, unknown>;
      if (typeof height === "number" && typeof span === "number") return clampSize({ height, span }, MAX_SPAN);
    }
  } catch {
    // Default size.
  }
  return DEFAULT_SIZE;
}

function saveSize(agentId: string, size: CardSize | null) {
  try {
    if (size) localStorage.setItem(sizeKey(agentId), JSON.stringify(size));
    else localStorage.removeItem(sizeKey(agentId));
  } catch {
    // The size lasts until the window closes.
  }
}

const PHASE_TONE_CLASS: Record<PhaseTone, string> = {
  neutral: "",
  healthy: styles.phaseHealthy,
  failure: styles.phaseFailure,
};

interface AgentCardProps {
  agent: AgentDto;
  project: ProjectDto | undefined;
  selected: boolean;
  onSelect: () => void;
  /** Columns the grid has now: a card never spans more. */
  columns: number;
}

export function AgentCard({ agent, project, selected, onSelect, columns }: AgentCardProps) {
  const [flipped, setFlipped] = useState(false);
  const [size, setSize] = useState(() => loadSize(agent.agent_id));
  const slot = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; width: number; column: number; size: CardSize } | null>(null);
  const span = Math.min(size.span, Math.max(1, columns));
  const [editing, setEditing] = useState(false);
  const [confirmingRemove, setConfirmingRemove] = useState(false);
  const { state, dismissCommandError, removeAgent } = useAgents();
  const { processes } = useProcesses();
  const failure = agent.last_failure;
  // A command started on the back does not select the card, so its error is shown there too.
  const commandError = state.commandError[agent.agent_id];
  const pid = processes?.find((process) => process.owner.agent_id === agent.agent_id)?.pid;
  const projectName = project?.name ?? "—";
  const runtime = runtimeLabel(agent.runtime_id, state.runtimes);
  // The design's task line: no Task exists yet, so it carries what the Core does know.
  const taskLine = `${agent.state} · ${runtime} · ${projectName} · ${agent.interaction}`;
  const { canEdit, canRemove } = agentActions(agent.state);
  const { phase, progress } = workView(agent, state.work[agent.agent_id]);
  const pending = state.pending[agent.agent_id] ?? [];
  const removing = pending.includes("remove");
  // Confirm needs the Core's state to allow the removal and no other command of this Agent in flight.
  const removeBlocked = canRemove ? (pending.length > 0 ? BUSY_REASON : undefined) : "Stop the agent to remove it.";

  const stopSelection = (event: { stopPropagation: () => void }) => event.stopPropagation();
  const flip = (event: { stopPropagation: () => void }) => {
    event.stopPropagation();
    setFlipped((value) => !value);
  };
  const selectOnKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect();
    }
  };
  const faceClass = (extra: string) => `${styles.face} ${extra} ${selected ? styles.selected : ""}`;

  const resizeTo = (next: CardSize, save: boolean) => {
    const clamped = clampSize(next, Math.max(1, columns));
    setSize(clamped);
    if (save) saveSize(agent.agent_id, clamped);
  };
  const startResize = (event: PointerEvent<HTMLButtonElement>) => {
    const width = slot.current?.offsetWidth ?? 0;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = {
      x: event.clientX,
      y: event.clientY,
      width,
      column: (width - (span - 1) * GRID_GAP) / span,
      size: { height: size.height, span },
    };
  };
  const moveResize = (event: PointerEvent<HTMLButtonElement>) => {
    const start = drag.current;
    if (!start) return;
    resizeTo(
      {
        height: start.size.height + event.clientY - start.y,
        span: (start.width + event.clientX - start.x + GRID_GAP) / (start.column + GRID_GAP),
      },
      false,
    );
  };
  const endResize = () => {
    if (!drag.current) return;
    drag.current = null;
    saveSize(agent.agent_id, size);
  };
  const resizeOnKey = (event: KeyboardEvent<HTMLButtonElement>) => {
    const steps: Record<string, Partial<CardSize>> = {
      ArrowUp: { height: size.height - HEIGHT_STEP },
      ArrowDown: { height: size.height + HEIGHT_STEP },
      ArrowLeft: { span: span - 1 },
      ArrowRight: { span: span + 1 },
    };
    const step = steps[event.key];
    if (!step) return;
    event.preventDefault();
    resizeTo({ height: size.height, span, ...step }, true);
  };
  const resetSize = () => {
    setSize(DEFAULT_SIZE);
    saveSize(agent.agent_id, null);
  };

  return (
    <div
      ref={slot}
      className={styles.slot}
      style={{ height: size.height, gridColumn: span > 1 ? `span ${span}` : undefined }}
    >
      <div className={`${styles.inner} ${flipped ? styles.flipped : ""}`}>
        <div
          className={faceClass(styles.front)}
          role="group"
          aria-label={agent.display_name}
          aria-current={selected ? "true" : undefined}
          aria-hidden={flipped}
          inert={flipped}
          tabIndex={flipped ? -1 : 0}
          onClick={onSelect}
          onKeyDown={selectOnKey}
        >
          <div className={styles.head}>
            <StateIndicator state={agent.state} />
            <span className={styles.name}>{agent.display_name}</span>
            <span className={styles.id} title={agent.agent_id}>
              {shortId(agent.agent_id)}
            </span>
            <Button size="sm" className={styles.flip} onClick={flip}>
              Stats
            </Button>
          </div>
          <div className={styles.task} title={taskLine}>
            {taskLine}
          </div>
          {failure ? (
            <div className={styles.failure} title={failure.message}>
              <span className={styles.failureMessage}>{failure.message}</span>
              <span className={styles.failureCode}>{failure.code}</span>
            </div>
          ) : null}
          {agent.interaction === "terminal" ? <TerminalView agent={agent} /> : <MiniTerminal agent={agent} />}
          <div className={styles.progress} role="group" aria-label={phase.speech}>
            <span className={`${styles.phase} ${PHASE_TONE_CLASS[phase.tone]}`} title={phase.title}>
              {phase.label}
            </span>
            {progress.known ? (
              <span
                className={styles.track}
                role="progressbar"
                aria-label="Plan progress"
                aria-valuemin={0}
                aria-valuemax={progress.known.total}
                aria-valuenow={progress.known.completed}
                title={progress.title}
              >
                <span className={styles.fill} style={{ width: `${progress.known.fraction * 100}%` }} />
              </span>
            ) : (
              <span className={styles.track} aria-hidden="true" />
            )}
            <span className={styles.step} title={progress.title}>
              {progress.text}
            </span>
          </div>
        </div>
        <div
          className={faceClass(styles.back)}
          role="group"
          aria-label={`${agent.display_name} details`}
          aria-current={selected ? "true" : undefined}
          aria-hidden={!flipped}
          inert={!flipped}
          tabIndex={flipped ? 0 : -1}
          onClick={onSelect}
          onKeyDown={selectOnKey}
        >
          <div className={styles.head}>
            <span className={styles.name}>{agent.display_name}</span>
            <span className={styles.caption}>Stats</span>
            <Button size="sm" className={styles.flip} onClick={flip}>
              Terminal
            </Button>
          </div>
          <div className={styles.stats}>
            <Row label="state" value={agent.state} />
            <Row label="phase" value={phase.label} title={phase.title} />
            <Row label="progress" value={progress.text} title={progress.title} />
            <Row label="pid" value={pid === undefined ? "—" : String(pid)} />
            <Row label="runtime" value={runtime} />
            <Row label="interaction" value={agent.interaction} />
            <Row label="project" value={projectName} />
            <Row label="workdir" value={project?.root_path ?? "—"} title={project?.root_path} />
            <Row label="model" value={agent.config.model ?? "—"} />
            <Row label="created" value={formatTimestamp(agent.created_at)} title={agent.created_at} />
            <Row label="updated" value={formatTimestamp(agent.updated_at)} title={agent.updated_at} />
            <Row label="last failure" value={failure ? failure.code : "—"} />
          </div>
          {flipped && commandError ? (
            <div className={styles.notice} onClick={stopSelection}>
              <ErrorNotice error={commandError} onDismiss={() => dismissCommandError(agent.agent_id)} />
            </div>
          ) : null}
          {/* Clicking an action must not select the card. */}
          <div className={styles.actions} onClick={stopSelection}>
            <Button size="sm" disabled title={NOT_AVAILABLE}>
              Pause
            </Button>
            <AgentControls agent={agent} size="sm" />
            <Button
              size="sm"
              disabled={!canEdit}
              title={canEdit ? undefined : "Stop the agent to edit it."}
              onClick={() => setEditing(true)}
            >
              Edit
            </Button>
            {/* In the React tree, not in the DOM: the dialog's clicks stop here too. */}
            {editing ? <EditAgentDialog agent={agent} onClose={() => setEditing(false)} /> : null}
          </div>
          {/* Removal is final, so the first click only asks; the Core refuses it while a Session may be live. */}
          <div className={styles.removeRow} onClick={stopSelection}>
            {confirmingRemove ? (
              <>
                <span className={styles.confirmText}>Remove agent?</span>
                <Button size="sm" disabled={removing} onClick={() => setConfirmingRemove(false)}>
                  Cancel
                </Button>
                <Button
                  size="sm"
                  className={styles.danger}
                  disabled={removeBlocked !== undefined}
                  title={removeBlocked}
                  onClick={() => void removeAgent(agent.agent_id)}
                >
                  {removing ? "Removing…" : "Confirm remove"}
                </Button>
              </>
            ) : (
              <Button
                size="sm"
                className={styles.danger}
                disabled={!canRemove}
                title={canRemove ? undefined : "Stop the agent to remove it."}
                onClick={() => setConfirmingRemove(true)}
              >
                Remove
              </Button>
            )}
          </div>
        </div>
      </div>
      <button
        type="button"
        className={styles.resize}
        aria-label={`Resize ${agent.display_name}`}
        title="Drag or use the arrow keys to resize; double-click to reset"
        onClick={stopSelection}
        onDoubleClick={resetSize}
        onKeyDown={resizeOnKey}
        onPointerDown={startResize}
        onPointerMove={moveResize}
        onPointerUp={endResize}
        onPointerCancel={endResize}
      />
    </div>
  );
}
