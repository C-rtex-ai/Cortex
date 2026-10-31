import { useRef, useState, type KeyboardEvent, type PointerEvent, type ReactNode } from "react";

import type { AgentDto, ProjectDto } from "../api/types";
import { clampCardSize, type CardSize } from "../cardSize";
import { NOT_AVAILABLE } from "../notAvailable";
import { plainError } from "../plainError";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { agentActions, isReplying } from "../agentActions";
import { workView, type PhaseTone } from "../workPhase";
import { AgentControls, BUSY_REASON } from "./AgentControls";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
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
}

export function AgentCard({ agent, project, selected, onSelect, size, onResize, onResizeEnd }: AgentCardProps) {
  const [flipped, setFlipped] = useState(false);
  const [editing, setEditing] = useState(false);
  const [confirmingRemove, setConfirmingRemove] = useState(false);
  const { state, dismissCommandError, removeAgent, startAgent } = useAgents();
  const { processes } = useProcesses();
  const failure = agent.last_failure;
  // A command started on the back does not select the card, so its error is shown there too.
  const commandError = state.commandError[agent.agent_id];
  // What the front says went wrong: the refusal of the last command (a Start from here is not selected, so no console
  // shows it) or else the Agent's own last failure. A conflict is not a failure, so it stays off the front.
  const refusal = commandError && !plainError(commandError).warning ? commandError : null;
  const plainFailure = refusal ? plainError(refusal) : failure ? plainError(failure) : null;
  const pid = processes?.find((process) => process.owner.agent_id === agent.agent_id)?.pid;
  const projectName = project?.name ?? "—";
  const runtime = runtimeLabel(agent.runtime_id, state.runtimes);
  // The design's task line: no Task exists yet, so it carries what the Core does know.
  const shownState = isReplying(agent, state.work[agent.agent_id] ?? agent.work)
    ? `${agent.state} · replying`
    : agent.state;
  const taskLine = `${shownState} · ${runtime} · ${projectName} · ${agent.interaction}`;
  const question = agent.interaction === "terminal" && agent.terminal_prompt ? agent.terminal_prompt : null;
  const { canStart, canEdit, canRemove } = agentActions(agent.state);
  const { phase, progress } = workView(agent, state.work[agent.agent_id]);
  const pending = state.pending[agent.agent_id] ?? [];
  const removing = pending.includes("remove");
  // Confirm needs the Core's state to allow the removal and no other command of this Agent in flight.
  const removeBlocked = canRemove ? (pending.length > 0 ? BUSY_REASON : undefined) : "Stop the agent to remove it.";

  const stopSelection = (event: { stopPropagation: () => void }) => event.stopPropagation();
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
  const faceClass = (extra: string) => `${styles.face} ${extra} ${selected ? styles.selected : ""}`;

  return (
    <div className={styles.slot} style={{ height: size.height }}>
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
            <Button size="sm" className={canStart ? undefined : styles.flip} onClick={flip}>
              Stats
            </Button>
          </div>
          <div className={styles.task} title={taskLine}>
            {taskLine}
          </div>
          {plainFailure ? (
            // What happened and what to do, in plain words; the code and the Core's text are on the back (QA-006).
            <div className={styles.failure} title={`${plainFailure.title} ${plainFailure.next}`}>
              <span className={styles.failureMessage}>{plainFailure.title}</span>
              <span className={styles.failureNext}>{plainFailure.next}</span>
            </div>
          ) : null}
          {question ? (
            <div className={styles.question} role="status">
              Waiting for you in the terminal: trust this folder?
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
            <Row label="last failure" value={failure ? plainError(failure).title : "—"} />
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
      <ResizeCorner size={size} onResize={onResize} onResizeEnd={onResizeEnd} />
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
