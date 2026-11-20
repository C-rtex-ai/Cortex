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
};

/** Local date and time of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTime(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

const isTrouble = (type: string) => /\.(failed|crashed|blocked)$/.test(type);

/**
 * The Events page: what the Core announced to this window since it opened, newest first. Nothing is persisted and the
 * payload of an event is not kept, so this is a view of "what just happened", not a record: the log on disk is the record.
 */
export function EventsView() {
  const { events, error } = useEvents();
  const { state } = useAgents();
  const { objectives } = useTasks();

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
      {events.length === 0 ? (
        <p className={styles.empty}>
          {error
            ? "This window cannot hear the Core's events, so none show here."
            : "No events yet. They appear here as agents, tasks and permissions change."}
        </p>
      ) : (
        <ul className={styles.list} aria-label="Events">
          {events.map((event) => (
            <li key={event.seq} className={styles.row}>
              <span className={styles.time} title={event.timestamp}>
                {formatTime(event.timestamp)}
              </span>
              <span className={`${styles.what} ${isTrouble(event.type) ? styles.trouble : ""}`}>
                {LABELS[event.type] ?? event.type}
              </span>
              <span className={styles.subject} title={subject(event)}>
                {subject(event)}
              </span>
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
