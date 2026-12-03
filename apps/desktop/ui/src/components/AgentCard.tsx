import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
} from "react";

import type { AgentDto, ProjectDto } from "../api/types";
import { clampCardSize, type CardSize } from "../cardSize";
import { plainError } from "../plainError";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import type { CommandKind } from "../state/agentsReducer";
import { useProcesses } from "../state/ProcessesProvider";
import { useTasks } from "../state/TasksProvider";
import { hostedTask } from "../taskView";
import { formatDuration } from "../usageFormat";
import { agentActions, agentMenu, isReplying } from "../agentActions";
import { NO_PHASE, workView, type PhaseTone } from "../workPhase";
import { AgentContextMenu } from "./AgentContextMenu";
import { AgentAvatar } from "./Avatar";
import { AgentControls, BUSY_REASON } from "./AgentControls";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { EditAgentDialog } from "./EditAgentDialog";
import { ErrorNotice } from "./ErrorNotice";
import { MiniTerminal } from "./MiniTerminal";
import { StateIndicator } from "./StateIndicator";
import { TerminalView } from "./TerminalView";
import { RemoveAgentDialog } from "./RemoveAgentDialog";
import styles from "./AgentCard.module.css";

export function shortId(agentId: string): string {
  return agentId.slice(-8);
}

/** Local, second-precision rendering of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTimestamp(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

function Row({
  label,
  value,
  title,
}: {
  label: string;
  value: ReactNode;
  title?: string;
}) {
  return (
    <div className={styles.row}>
      <span className={styles.key}>{label}</span>
      <span className={styles.value} title={title}>
        {value}
      </span>
    </div>
  );
}

/** What a command in flight is doing, for the card's status line. `send` is the console's and says so itself. */
const DOING: Partial<Record<CommandKind, string>> = {
  start: "starting…",
  stop: "stopping…",
  restart: "restarting…",
  pause: "pausing…",
  resume: "resuming…",
  remove: "removing…",
};

/** How often a card re-reads the clock while its Task runs; the duration is shown to the minute. */
const DURATION_TICK_MS = 15_000;

/** The time now, re-read every `DURATION_TICK_MS` while `ticking`. */
function useNow(ticking: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!ticking) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), DURATION_TICK_MS);
    return () => clearInterval(timer);
  }, [ticking]);
  return now;
}

/** Task states the card draws as trouble or as done. */
const TASK_TONE: Partial<Record<string, string>> = {
  FAILED: styles.phaseFailure,
  BLOCKED: styles.phaseFailure,
  COMPLETED: styles.phaseHealthy,
};

/**
 * The Task the Agent works on, from the Core's Objectives: its title, its status and how long its attempt has run
 * (from the attempt's own `started_at`, to `finished_at` once it ended). Nothing is drawn when the Agent hosts none.
 */
function TaskLine({ agent }: { agent: AgentDto }) {
  const { objectives } = useTasks();
  const hosted = hostedTask(agent, objectives);
  const running =
    hosted?.attempt !== null &&
    hosted?.attempt !== undefined &&
    hosted.attempt.finished_at === null;
  const now = useNow(running);
  if (!hosted) return null;
  const { task, attempt } = hosted;
  const started = attempt ? Date.parse(attempt.started_at) : NaN;
  const ended = attempt?.finished_at ? Date.parse(attempt.finished_at) : now;
  const duration = Number.isNaN(started)
    ? null
    : formatDuration(Math.max(0, ended - started));
  const status = task.status.toLowerCase();
  return (
    <div
      className={styles.taskTitle}
      title={`${task.title} · ${status}${task.cause ? ` · ${task.cause.message}` : ""}`}
    >
      <span className={styles.taskName}>{task.title}</span>
      <span className={TASK_TONE[task.status] ?? ""}>{status}</span>
      {duration ? (
        <span aria-label={`attempt ran ${duration}`}>{duration}</span>
      ) : null}
    </div>
  );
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
  /** The size every card has; the grid owns it, so a drag here resizes them all. */
  size: CardSize;
  onResize: (size: CardSize) => void;
  onResizeEnd: (size: CardSize) => void;
  /** Starts moving the card on the grid, from a press on its header. */
  onGrab?: (event: PointerEvent<HTMLDivElement>) => void;
}

export function AgentCard({
  agent,
  project,
  selected,
  onSelect,
  size,
  onResize,
  onResizeEnd,
  onGrab,
}: AgentCardProps) {
  const [flipped, setFlipped] = useState(false);
  const [editing, setEditing] = useState(false);
  const [confirmingRemove, setConfirmingRemove] = useState(false);
  /** Where the context menu was asked for; `null` while it is closed. `id` tells one opening from the next. */
  const [menuAt, setMenuAt] = useState<{
    x: number;
    y: number;
    id: number;
  } | null>(null);
  const menuOpenings = useRef(0);
  /** The menu's Remove asks in a dialog; the card back keeps its own two-step button. */
  const [askingRemove, setAskingRemove] = useState(false);
  const {
    state,
    dismissCommandError,
    removeAgent,
    pauseAgent,
    resumeAgent,
    startAgent,
  } = useAgents();
  const { processes } = useProcesses();
  const failure = agent.last_failure;
  // A command started on the back does not select the card, so its error is shown there too.
  const commandError = state.commandError[agent.agent_id];
  // What the front says went wrong: the refusal of the last command (a Start from here is not selected, so no console
  // shows it) or else the Agent's own last failure. A conflict is not a failure, so it stays off the front.
  const refusal =
    commandError && !plainError(commandError).warning ? commandError : null;
  const plainFailure = refusal
    ? plainError(refusal)
    : failure
      ? plainError(failure)
      : null;
  const pid = processes?.find(
    (process) => process.owner.agent_id === agent.agent_id,
  )?.pid;
  const projectName = project?.name ?? "—";
  const runtime = runtimeLabel(agent.runtime_id, state.runtimes);
  // The state line: what the Core knows of the Agent itself; its Task has a line of its own (`TaskLine`).
  const shownState = isReplying(agent, state.work[agent.agent_id] ?? agent.work)
    ? `${agent.state} · replying`
    : agent.state;
  const pending = state.pending[agent.agent_id] ?? [];
  const doing = pending
    .map((command) => DOING[command])
    .find((note) => note !== undefined);
  const orchestrator = agent.role === "orchestrator";
  // The role has its own badge in the header, so the line is the worker's own plus what is in flight.
  const taskLine =
    `${shownState} · ${runtime} · ${projectName} · ${agent.interaction}` +
    (doing ? ` · ${doing}` : "");
  const question =
    agent.interaction === "terminal" && agent.terminal_prompt
      ? agent.terminal_prompt
      : null;
  const { canStart, canEdit, canRemove } = agentActions(agent.state);
  const { phase, progress } = workView(agent, state.work[agent.agent_id]);
  const removing = pending.includes("remove");
  // The card back's first button is the same row as the menu's: Pause, or Resume for a paused agent.
  const [holdRow] = agentMenu(
    agent,
    state.work[agent.agent_id] ?? agent.work,
    pending,
  );
  // Confirm needs the Core's state to allow the removal and no other command of this Agent in flight.
  const removeBlocked = canRemove
    ? pending.length > 0
      ? BUSY_REASON
      : undefined
    : "Stop the agent to remove it.";

  const stopSelection = (event: { stopPropagation: () => void }) =>
    event.stopPropagation();
  const start = (event: { stopPropagation: () => void }) => {
    event.stopPropagation();
    void startAgent(agent.agent_id);
  };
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
  const faceClass = (extra: string) =>
    `${styles.face} ${extra} ${selected ? styles.selected : ""}`;

  /** Cortex's menu instead of the browser's, at the pointer, or at the card for the context-menu key. */
  const openMenu = (event: MouseEvent<HTMLDivElement>) => {
    // A dialog or the menu itself renders in `document.body` but belongs to this card's React tree, so its events
    // arrive here too: only a click on the card itself opens the menu, and a dialog keeps the browser's own.
    if (
      !(event.target instanceof Node) ||
      !event.currentTarget.contains(event.target)
    )
      return;
    event.preventDefault();
    const fromKeyboard = event.clientX === 0 && event.clientY === 0;
    const box = event.currentTarget.getBoundingClientRect();
    const at = fromKeyboard
      ? { x: box.left + 24, y: box.top + 24 }
      : { x: event.clientX, y: event.clientY };
    setMenuAt({ ...at, id: ++menuOpenings.current });
    // The menu acts on the agent under the pointer, which is also the one the console should show.
    onSelect();
  };

  return (
    <div
      className={styles.slot}
      style={{ height: size.height }}
      onContextMenu={openMenu}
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
          <div
            className={`${styles.head} ${onGrab ? styles.grab : ""}`}
            onPointerDown={onGrab}
          >
            <AgentAvatar agent={agent} size={22} />
            <span className={styles.name}>{agent.display_name}</span>
            <StateIndicator state={agent.state} />
            {orchestrator ? (
              <span
                className={styles.role}
                title="Coordinates other agents; it has no tool to read, change or run anything in the project."
              >
                Orchestrator
              </span>
            ) : null}
            <span className={styles.id} title={agent.agent_id}>
              {shortId(agent.agent_id)}
            </span>
            {/* The next step of a new Agent is on the front: Start used to be on the back only. */}
            {canStart ? (
              <Button
                size="sm"
                className={styles.flip}
                disabled={pending.length > 0}
                title={pending.length > 0 ? BUSY_REASON : undefined}
                onClick={start}
              >
                Start
              </Button>
            ) : null}
            <Button
              size="sm"
              className={canStart ? undefined : styles.flip}
              onClick={flip}
            >
              Stats
            </Button>
          </div>
          <div className={styles.task} title={taskLine}>
            {taskLine}
          </div>
          <TaskLine agent={agent} />
          {plainFailure ? (
            // What happened and what to do, in plain words; the code and the Core's text are on the back (QA-006).
            <div
              className={styles.failure}
              title={`${plainFailure.title} ${plainFailure.next}`}
            >
              <span className={styles.failureMessage}>
                {plainFailure.title}
              </span>
              <span className={styles.failureNext}>{plainFailure.next}</span>
            </div>
          ) : null}
          {question ? (
            <div className={styles.question} role="status">
              Waiting for you in the terminal: trust this folder?
            </div>
          ) : null}
          {agent.interaction === "terminal" ? (
            <TerminalView agent={agent} />
          ) : (
            <MiniTerminal agent={agent} />
          )}
          {/* Nothing to say about the phase or the plan: the row stays out instead of showing dashes. */}
          {phase.label === NO_PHASE && !progress.known ? null : (
            <div
              className={styles.progress}
              role="group"
              aria-label={phase.speech}
            >
              <span
                className={`${styles.phase} ${PHASE_TONE_CLASS[phase.tone]}`}
                title={phase.title}
              >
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
                  <span
                    className={styles.fill}
                    style={{ width: `${progress.known.fraction * 100}%` }}
                  />
                </span>
              ) : (
                <span className={styles.track} aria-hidden="true" />
              )}
              <span className={styles.step} title={progress.title}>
                {progress.text}
              </span>
            </div>
          )}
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
            <Row
              label="progress"
              value={progress.text}
              title={progress.title}
            />
            <Row label="pid" value={pid === undefined ? "—" : String(pid)} />
            <Row label="runtime" value={runtime} />
            <Row label="interaction" value={agent.interaction} />
            <Row label="role" value={agent.role} />
            <Row label="project" value={projectName} />
            <Row
              label="workdir"
              value={project?.root_path ?? "—"}
              title={project?.root_path}
            />
            <Row label="model" value={agent.config.model ?? "—"} />
            <Row
              label="created"
              value={formatTimestamp(agent.created_at)}
              title={agent.created_at}
            />
            <Row
              label="updated"
              value={formatTimestamp(agent.updated_at)}
              title={agent.updated_at}
            />
            <Row
              label="last failure"
              value={failure ? plainError(failure).title : "—"}
            />
          </div>
          {failure ? (
            <div className={styles.notice} onClick={stopSelection}>
              <Details>
                <Fact label="Code">{failure.code}</Fact>
                <Fact label="Message">{failure.message}</Fact>
              </Details>
            </div>
          ) : null}
          {flipped && commandError ? (
            <div className={styles.notice} onClick={stopSelection}>
              <ErrorNotice
                error={commandError}
                onDismiss={() => dismissCommandError(agent.agent_id)}
              />
            </div>
          ) : null}
          {/* Clicking an action must not select the card. */}
          <div className={styles.actions} onClick={stopSelection}>
            <Button
              size="sm"
              disabled={!holdRow.enabled}
              title={holdRow.reason}
              onClick={() =>
                void (holdRow.action === "resume"
                  ? resumeAgent(agent.agent_id)
                  : pauseAgent(agent.agent_id))
              }
            >
              {holdRow.label}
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
            {editing ? (
              <EditAgentDialog
                agent={agent}
                onClose={() => setEditing(false)}
              />
            ) : null}
            {askingRemove ? (
              <RemoveAgentDialog
                agent={agent}
                onClose={() => setAskingRemove(false)}
              />
            ) : null}
          </div>
          {/* Removal is final, so the first click only asks; the Core refuses it while a Session may be live. */}
          <div className={styles.removeRow} onClick={stopSelection}>
            {confirmingRemove ? (
              <>
                <span className={styles.confirmText}>Remove agent?</span>
                <Button
                  size="sm"
                  disabled={removing}
                  onClick={() => setConfirmingRemove(false)}
                >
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
      <ResizeCorner size={size} onResize={onResize} onResizeEnd={onResizeEnd} />
      {menuAt ? (
        <AgentContextMenu
          // Every opening is a menu of its own, even at the same place: one still closing must not swallow the next.
          key={menuAt.id}
          agent={agent}
          anchor={menuAt}
          onClose={() => setMenuAt(null)}
          onEdit={() => setEditing(true)}
          onRemove={() => setAskingRemove(true)}
        />
      ) : null}
    </div>
  );
}

interface ResizeCornerProps {
  size: CardSize;
  onResize: (size: CardSize) => void;
  onResizeEnd: (size: CardSize) => void;
}

/**
 * The corner that resizes the cards. The size follows the pointer from where the drag began and is saved when the
 * pointer is released. It sits outside the faces, so a flip never turns it. Keyboard users set the size in Settings.
 */
function ResizeCorner({ size, onResize, onResizeEnd }: ResizeCornerProps) {
  const drag = useRef<{ x: number; y: number; start: CardSize } | null>(null);
  const sizeAt = (event: PointerEvent<HTMLDivElement>) => {
    const origin = drag.current;
    if (!origin) return null;
    return clampCardSize({
      width: origin.start.width + event.clientX - origin.x,
      height: origin.start.height + event.clientY - origin.y,
    });
  };
  const begin = (event: PointerEvent<HTMLDivElement>) => {
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { x: event.clientX, y: event.clientY, start: size };
  };
  const move = (event: PointerEvent<HTMLDivElement>) => {
    const next = sizeAt(event);
    if (next) onResize(next);
  };
  const end = (event: PointerEvent<HTMLDivElement>) => {
    const next = sizeAt(event);
    drag.current = null;
    if (next) onResizeEnd(next);
  };

  return (
    <div
      className={styles.resize}
      aria-hidden="true"
      onPointerDown={begin}
      onPointerMove={move}
      onPointerUp={end}
      onPointerCancel={end}
    />
  );
}
