import {
  Bot,
  CircleAlert,
  Cpu,
  GitBranch,
  ListChecks,
  MessageSquare,
  Settings2,
  ShieldCheck,
  Sparkles,
  Webhook,
  type LucideIcon,
} from "lucide-react";
import { useEffect, useState } from "react";

import { useAgents } from "../state/AgentsProvider";
import { useEvents, type RecordedEvent } from "../state/EventsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName } from "../taskView";
import { formatAge } from "../usageFormat";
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
  "group.posted": "Group message",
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

/** Announcements that only say something moved on: they would bury what happened (WIT-61). */
const QUIET = new Set(["agent.progress_changed", "agent.phase_changed", "message.acked", "agent.terminal_prompt"]);

/** The picture of each kind of event, by the part of its type before the dot. */
const ICONS: Record<string, LucideIcon> = {
  agent: Bot,
  process: Cpu,
  task: ListChecks,
  objective: ListChecks,
  verification: ListChecks,
  handoff: GitBranch,
  approval: ShieldCheck,
  mcp: ShieldCheck,
  message: MessageSquare,
  group: MessageSquare,
  collaboration: MessageSquare,
  delegation: MessageSquare,
  hook: Webhook,
  settings: Settings2,
};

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
  const [troubleOnly, setTroubleOnly] = useState(false);
  // The ages ("2 min ago") move on by themselves.
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 30_000);
    return () => clearInterval(timer);
  }, []);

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

  // One row for a run of the same thing about the same subject, with how many times it happened.
  const rows: { event: RecordedEvent; times: number }[] = [];
  for (const event of events) {
    if (QUIET.has(event.type) || (troubleOnly && !isTrouble(event))) continue;
    const last = rows[rows.length - 1];
    if (last && last.event.type === event.type && last.event.agentId === event.agentId && last.event.taskId === event.taskId)
      last.times += 1;
    else rows.push({ event, times: 1 });
  }
  const problems = events.filter(isTrouble).length;

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      <div className={styles.filters} role="tablist" aria-label="Show">
        <button type="button" role="tab" aria-selected={!troubleOnly} className={styles.filter} onClick={() => setTroubleOnly(false)}>
          Everything
        </button>
        <button type="button" role="tab" aria-selected={troubleOnly} className={styles.filter} onClick={() => setTroubleOnly(true)}>
          Problems{problems > 0 ? <span className={styles.badge}>{problems}</span> : null}
        </button>
      </div>
      {rows.length === 0 ? (
        <div className={styles.empty}>
          <Sparkles size={20} strokeWidth={1.6} aria-hidden="true" />
          <p>
            {error
              ? "This window cannot hear the Core's events."
              : troubleOnly
                ? "No problems."
                : "Quiet for now. What agents and tasks do shows up here."}
          </p>
        </div>
      ) : (
        <ul className={styles.list} aria-label="Events">
          {rows.map(({ event, times }) => {
            const trouble = isTrouble(event);
            const Icon = trouble ? CircleAlert : (ICONS[event.type.split(".")[0]] ?? Sparkles);
            const about = subject(event);
            const detail = facts(event);
            return (
              <li key={event.seq} className={styles.row} data-trouble={trouble || undefined}>
                <span className={styles.icon}>
                  <Icon size={15} strokeWidth={1.8} aria-hidden="true" />
                </span>
                <span className={styles.text}>
                  <span className={styles.what}>
                    {LABELS[event.type] ?? event.type}
                    {times > 1 ? <span className={styles.times}>×{times}</span> : null}
                  </span>
                  {about || detail ? (
                    <span className={styles.subject} title={[about, detail].filter(Boolean).join(" · ")}>
                      {[about, detail].filter(Boolean).join(" · ")}
                    </span>
                  ) : null}
                </span>
                <time className={styles.time} dateTime={event.timestamp} title={new Date(event.timestamp).toLocaleString()}>
                  {formatAge(event.timestamp, now) ?? ""}
                </time>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
