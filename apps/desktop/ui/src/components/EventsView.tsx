import { useId, useState } from "react";

import { useAgents } from "../state/AgentsProvider";
import { EVENT_LIMIT, useEvents, type RecordedEvent } from "../state/EventsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName } from "../taskView";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./EventsView.module.css";

/** What each event the window receives says, in plain words. A type not listed shows as it is. */
const LABELS: Record<string, string> = {
  "agent.created": "Agent created",
  "agent.state_changed": "Agent state changed",
  "agent.removed": "Agent removed",
  "agent.phase_changed": "Agent phase changed",
  "agent.progress_changed": "Agent progress updated",
  "agent.terminal_prompt": "Agent terminal prompt",
  "process.started": "Process started",
  "process.exited": "Process exited",
  "process.crashed": "Process crashed",
  "process.killed": "Process killed",
  "task.created": "Task created",
  "task.ready": "Task ready",
  "task.started": "Task started",
  "task.completed": "Task completed",
  "task.failed": "Task failed",
  "task.cancelled": "Task cancelled",
  "task.blocked": "Task blocked",
  "task.reassigned": "Task moved to another agent",
  "task.integrated": "Task integrated",
  "handoff.published": "Task result handed over",
  "objective.paused": "Objective paused",
  "objective.resumed": "Objective resumed",
  "objective.cancelled": "Objective cancelled",
  "verification.started": "Check started",
  "verification.finished": "Check finished",
  "approval.requested": "Permission requested",
  "approval.decided": "Permission decided",
  "settings.changed": "Settings changed",
  "mcp.authorization_requested": "MCP client asked to connect",
  "mcp.authorization_decided": "MCP request decided",
  "mcp.client_revoked": "MCP client revoked",
  "hook.executed": "Hook ran",
  "hook.failed": "Hook failed",
  "collaboration.changed": "Collaboration changed",
  "collaboration.woke": "Collaboration woke an agent",
  "collaboration.wake_held": "Collaboration wake held back",
  "delegation.created": "Delegation created",
  "delegation.finished": "Delegation finished",
  "message.sent": "Message sent",
  "message.acked": "Message acknowledged",
  "message.expired": "Message expired",
  "agent.error_reported": "Agent error",
  "graph.status_changed": "Code graph updated",
};

/** What Cortex did after a failed turn, in plain words (WIT-58). */
const RECOVERY: Record<string, string> = {
  retry: "retried under the task's policy",
  switch_model: "retried on another model",
  other_runtime: "moved to another runtime",
  switch_account: "moved to another account",
  none: "not retried",
};

/** "rate_limited · HTTP 429 · rate_limit_error · model opus · retried on another model (sonnet)". */
function errorFacts(event: RecordedEvent): string | null {
  const error = event.error;
  if (!error) return null;
  const recovery = error.recovery ? RECOVERY[error.recovery] ?? error.recovery : null;
  return [
    error.kind,
    error.httpStatus !== null ? `HTTP ${error.httpStatus}` : null,
    error.providerCode,
    error.model ? `model ${error.model}` : null,
    recovery && error.nextModel ? `${recovery} (${error.nextModel})` : recovery,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/** Local date and time of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTime(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

/** States an event can move something into that mean it needs a look. */
const TROUBLE_STATES = new Set(["FAILED", "CRASHED", "BLOCKED"]);

/** A failure, a crash or a block: by its type, by the state it moved into, or a message raised as a blocker. */
const isTrouble = (event: RecordedEvent) =>
  /\.(failed|crashed|blocked)$/.test(event.type) ||
  (event.to !== null && TROUBLE_STATES.has(event.to)) ||
  event.topic === "blocker" ||
  event.error !== null;

/** "READY → BUSY · process exited · exit 1": the diagnostic fields the event carried, in reading order. */
function facts(event: RecordedEvent): string {
  return [
    event.from && event.to ? `${event.from} → ${event.to}` : null,
    event.topic ? `topic ${event.topic}` : null,
    errorFacts(event),
    event.reason,
    event.code,
    event.exitCode !== null ? `exit ${event.exitCode}` : null,
  ]
    .filter((part): part is string => part !== null)
    .join(" · ");
}

/**
 * The Events page: what the Core announced to this window since it opened, newest first. Nothing is persisted and the
 * payload of an event is not kept, so this is a view of "what just happened", not a record: the log on disk is the record.
 */
export function EventsView() {
  const { events, error } = useEvents();
  const { state } = useAgents();
  const { objectives } = useTasks();
  const [agentFilter, setAgentFilter] = useState("");
  const [troubleOnly, setTroubleOnly] = useState(false);
  const agentFieldId = useId();
  // The agents the held events name, so the filter offers only what can match.
  const named = [...new Set(events.map((event) => event.agentId).filter((id): id is string => id !== null))];
  const shown = events.filter(
    (event) => (agentFilter === "" || event.agentId === agentFilter) && (!troubleOnly || isTrouble(event)),
  );

  const taskTitle = (taskId: string): string | null => {
    for (const objective of objectives ?? []) {
      const task = objective.tasks.find((candidate) => candidate.task_id === taskId);
      if (task) return task.title;
    }
    return null;
  };

  /** "alpha · Fix the slug": the agent and the task the event is about, when the window still knows them. */
  const subject = (event: RecordedEvent): string => {
    const agent = event.agentId ? agentName(event.agentId, state.agents, state.loaded) : null;
    const task = event.taskId ? taskTitle(event.taskId) : null;
    return [agent, task].filter((part): part is string => part !== null).join(" · ");
  };

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      {events.length > 0 ? (
        <div className={styles.filters} role="group" aria-label="Filter events">
          <label htmlFor={agentFieldId}>Agent</label>
          <select id={agentFieldId} value={agentFilter} onChange={(event) => setAgentFilter(event.target.value)}>
            <option value="">All agents</option>
            {named.map((id) => (
              <option key={id} value={id}>
                {agentName(id, state.agents, state.loaded)}
              </option>
            ))}
          </select>
          <label className={styles.check}>
            <input type="checkbox" checked={troubleOnly} onChange={(event) => setTroubleOnly(event.target.checked)} />
            Problems only
          </label>
          <span className={styles.count}>
            {shown.length === events.length ? null : `${shown.length} of ${events.length} shown`}
          </span>
        </div>
      ) : null}
      {events.length > 0 && shown.length === 0 ? (
        <p className={styles.empty}>No event matches these filters.</p>
      ) : null}
      {events.length === 0 ? (
        <p className={styles.empty}>
          {error
            ? "This window cannot hear the Core's events, so none show here."
            : "No events yet. They appear here as agents, tasks and permissions change."}
        </p>
      ) : (
        <ul className={styles.list} aria-label="Events">
          {shown.map((event) => (
            <li key={event.seq} className={styles.row}>
              <span className={styles.time} title={event.timestamp}>
                {formatTime(event.timestamp)}
              </span>
              <span className={`${styles.what} ${isTrouble(event) ? styles.trouble : ""}`}>
                {LABELS[event.type] ?? event.type}
              </span>
              <span className={styles.subject} title={subject(event)}>
                {subject(event)}
              </span>
              {facts(event) ? <span className={styles.facts}>{facts(event)}</span> : null}
              <div className={styles.details}>
                <Details>
                  <Fact label="Event">{event.type}</Fact>
                  <Fact label="Correlation ID">{event.correlationId}</Fact>
                </Details>
              </div>
            </li>
          ))}
        </ul>
      )}
      <p className={styles.note}>
        {`Only what arrived while this window was open, the latest ${EVENT_LIMIT}. The log has the full record: Settings › General › Diagnostics › Open logs folder.`}
      </p>
    </div>
  );
}
