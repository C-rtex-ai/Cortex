import { ArrowRightLeft, Check, ChevronLeft, RotateCcw, SendHorizontal, Trash2, XCircle } from "lucide-react";
import { useState, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { taskAgents, taskReadiness } from "../newTask";
import { useAgents } from "../state/AgentsProvider";
import { useGroup } from "../state/GroupProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import {
  hasEvidence,
  isApprovable,
  isOpenTask,
  isReassignable,
  lastAttempt,
  routedAttempts,
  taskDetail,
  taskLinks,
} from "../taskView";
import logoUrl from "../assets/logo.png";
import { AgentAvatar } from "./Avatar";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import { Markdown } from "./Markdown";
import { RoutingDecision, WaitingExclusions } from "./RoutingDecision";
import { TaskEvidence } from "./TaskEvidence";
import { FolderCheck, ReadinessNotes, TaskApproval, WorktreeNote, changesFolder, taskProgress, waitingApprovals } from "./TaskFollowUp";
import { TaskStatusIcon } from "./TaskStatus";
import styles from "./TaskPage.module.css";

/** The waits for an Agent that could run the task but is not free: starting it or fixing its CLI ends them. */
const AGENT_WAITS = new Set(["waiting.agent_unavailable", "waiting.no_available_agent"]);
const WHEN = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
const when = (at: string) => WHEN.format(new Date(at));

const STATUS_WORD: Record<TaskDto["status"], string> = {
  CREATED: "Backlog",
  READY: "Ready",
  RUNNING: "In progress",
  BLOCKED: "In review",
  COMPLETED: "Done",
  FAILED: "Failed",
  CANCELLED: "Cancelled",
};

interface Activity {
  key: string;
  at: string;
  who: { name: string; agent?: AgentDto };
  text: ReactNode;
  comment: boolean;
}

function Person({ who, size = 24 }: { who: Activity["who"]; size?: number }) {
  return who.agent ? (
    <AgentAvatar agent={who.agent} size={size} />
  ) : (
    <span className={styles.you} style={{ width: size, height: size }} aria-hidden="true">
      {who.name === "Cortex" ? <img src={logoUrl} alt="" width={size - 8} height={size - 8} /> : who.name.slice(0, 1)}
    </span>
  );
}

/**
 * A task on its own page, the way an issue tracker opens an issue: the title and what it asks on the left with what
 * happened and the comments under it; status, who works on it, who asked, when and what kind on the right.
 */
export function TaskPage({
  objective,
  task,
  taskKey,
  parentKey,
  onBack,
  onRemove,
}: {
  objective: ObjectiveDto;
  task: TaskDto;
  taskKey: string;
  parentKey: string | null;
  onBack: () => void;
  onRemove: () => void;
}) {
  const { cancelling, cancelTask, approveTask, retryTask, reassignTask } = useTasks();
  const { state } = useAgents();
  const { setup } = useRuntimeSetup();
  const { approvals, decide: decideApproval } = useSettings();
  const group = useGroup();
  const [actionError, setActionError] = useState<ErrorDto | null>(null);
  const [moving, setMoving] = useState<string | null>(null);
  const [comment, setComment] = useState("");
  const busy = cancelling.has(task.task_id);
  const agentOf = (agentId: string | null) => state.agents.find((agent) => agent.agent_id === agentId);
  const last = lastAttempt(task);
  const assignee = agentOf(last?.agent_id ?? task.assigned_agent_id);
  const project = state.projects.find((candidate) => candidate.project_id === objective.project_id);
  const orchestrator = state.agents.find((agent) => agent.role === "orchestrator" && agent.project_id === objective.project_id);
  // A plan from the main chat is the orchestrator's; a task made with New task is the person's.
  const author: Activity["who"] = objective.conversation_id && orchestrator ? { name: orchestrator.display_name, agent: orchestrator } : { name: "You" };
  const detail = taskDetail(task);
  const progress = taskProgress(task, state.agents, state.work);
  const waiting = waitingApprovals(task, approvals);
  const links = objective.tasks.length > 1 ? taskLinks(objective).get(task.task_id) : undefined;
  const notes =
    (task.status === "READY" || task.status === "CREATED") && task.waiting && AGENT_WAITS.has(task.waiting.code)
      ? taskReadiness(task.assigned_agent_id ?? "", taskAgents(objective.project_id, state.agents), state.runtimes, setup)
      : [];

  const run = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };

  // What happened, oldest first: the task was made, each attempt began and ended, and what was said about it.
  const activity: Activity[] = [
    { key: "created", at: task.created_at, who: author, text: "created the task", comment: false },
    ...task.attempts.flatMap((attempt): Activity[] => {
      const agent = agentOf(attempt.agent_id);
      const who = { name: agent?.display_name ?? "An agent", agent };
      const items: Activity[] = [{ key: `${attempt.execution_id}-start`, at: attempt.started_at, who, text: "started working on it", comment: false }];
      if (attempt.finished_at)
        items.push({
          key: `${attempt.execution_id}-end`,
          at: attempt.finished_at,
          who,
          text: attempt.outcome === "COMPLETED" ? "finished it" : `stopped: ${(attempt.outcome ?? "ended").toLowerCase()}${attempt.cause ? ` · ${attempt.cause.message}` : ""}`,
          comment: false,
        });
      return items;
    }),
    ...group.posts
      .filter((post) => post.references.some((reference) => reference.kind === "task" && reference.task_id === task.task_id))
      .map((post): Activity => ({
        key: `post-${post.sequence}`,
        at: post.at,
        who: { name: post.author_kind === "user" ? "You" : post.author_name, agent: agentOf(post.author_agent_id) },
        text: <Markdown text={post.text} />,
        comment: true,
      })),
  ].sort((a, b) => Number(b.key === "created") - Number(a.key === "created") || a.at.localeCompare(b.at));

  const send = async () => {
    const text = comment.trim();
    if (!text) return;
    if (await group.post(text, [{ kind: "task", task_id: task.task_id }])) setComment("");
  };

  return (
    <div className={styles.page}>
      <nav className={styles.crumbs} aria-label="Breadcrumb">
        <button type="button" className={styles.back} onClick={onBack}>
          <ChevronLeft size={15} aria-hidden="true" />
          Tasks
        </button>
        <span className={styles.sep}>/</span>
        {parentKey ? (
          <>
            <span className={styles.crumb}>{parentKey}</span>
            <span className={styles.sep}>/</span>
          </>
        ) : null}
        <span className={styles.crumbKey}>{taskKey}</span>
      </nav>

      <div className={styles.body}>
        <main className={styles.main}>
          <h1 className={styles.title}>{task.title}</h1>
          <div className={styles.description}>
            {task.description.trim() ? <Markdown text={task.description} /> : <p className={styles.muted}>No description.</p>}
          </div>

          {actionError ? <ErrorNotice error={actionError} onDismiss={() => setActionError(null)} /> : null}

          <div className={styles.actions}>
            {isApprovable(task) ? (
              <Button variant="primary" size="sm" disabled={busy} aria-label={`Approve task ${task.title}`} onClick={() => void run(() => approveTask(task.task_id, last?.execution_id))}>
                <Check size={14} aria-hidden="true" />
                Approve
              </Button>
            ) : null}
            {task.status === "BLOCKED" ? (
              <Button size="sm" disabled={busy} aria-label={`Retry task ${task.title}`} onClick={() => void run(() => retryTask(task.task_id, last?.execution_id))}>
                <RotateCcw size={14} aria-hidden="true" />
                Retry
              </Button>
            ) : null}
            {isReassignable(task) ? (
              <Button size="sm" disabled={busy} aria-label={`Move task ${task.title} to another agent`} aria-expanded={moving !== null} onClick={() => setMoving(moving === null ? (task.assigned_agent_id ?? "") : null)}>
                <ArrowRightLeft size={14} aria-hidden="true" />
                Move
              </Button>
            ) : null}
            {isOpenTask(task) ? (
              <Button size="sm" disabled={busy} aria-label={`Cancel task ${task.title}`} onClick={() => void run(() => cancelTask(task.task_id))}>
                <XCircle size={14} aria-hidden="true" />
                Cancel
              </Button>
            ) : null}
            <Button size="sm" className={styles.remove} onClick={onRemove}>
              <Trash2 size={14} aria-hidden="true" />
              Remove
            </Button>
          </div>

          {moving !== null ? (
            <div className={styles.move}>
              <select className={styles.select} aria-label={`Agent for task ${task.title}`} value={moving} onChange={(event) => setMoving(event.target.value)}>
                <option value="">Any eligible agent</option>
                {state.agents
                  .filter((agent) => agent.project_id === objective.project_id)
                  .map((agent) => (
                    <option key={agent.agent_id} value={agent.agent_id}>
                      {agent.display_name}
                    </option>
                  ))}
              </select>
              <Button
                size="sm"
                disabled={busy}
                aria-label={`Confirm the move of task ${task.title}`}
                onClick={() =>
                  void run(async () => {
                    await reassignTask(task.task_id, moving === "" ? null : moving, last?.execution_id);
                    setMoving(null);
                  })
                }
              >
                Confirm
              </Button>
            </div>
          ) : null}

          {progress ? <p className={styles.progress}>{progress}</p> : null}
          {waiting.map((approval) => (
            <TaskApproval key={approval.approval_id} approval={approval} onDecide={(id, allow) => run(() => decideApproval(id, allow))} />
          ))}
          {notes.length > 0 ? <ReadinessNotes notes={notes} disabled={busy} /> : null}
          {detail ? (
            <div className={`${styles.callout} ${task.status === "FAILED" || task.status === "BLOCKED" ? styles.calloutBad : ""}`}>
              {detail.text}
              {detail.truncated ? <span className={styles.muted}> (truncated)</span> : null}
              {detail.raw !== undefined ? (
                <Details>
                  <Fact label="Code">{detail.code}</Fact>
                  <Fact label="Message">{detail.raw}</Fact>
                </Details>
              ) : null}
            </div>
          ) : null}
          {hasEvidence(task) ? <TaskEvidence task={task} agents={state.agents} /> : null}
          {changesFolder(task) ? <FolderCheck projectId={objective.project_id} /> : null}
          <WorktreeNote task={task} />
          {detail?.kind === "waiting" && task.waiting && task.waiting.excluded.length > 0 ? (
            <WaitingExclusions excluded={task.waiting.excluded} agents={state.agents} />
          ) : null}
          {routedAttempts(task).map(({ attempt, routing }) => (
            <RoutingDecision key={attempt.execution_id} attempt={attempt} routing={routing} context={{ agents: state.agents, runtimes: state.runtimes }} />
          ))}

          <section className={styles.activity} aria-label="Activity">
            <h2 className={styles.sectionTitle}>Activity</h2>
            <ol className={styles.timeline}>
              {activity.map((item) =>
                item.comment ? (
                  <li key={item.key} className={styles.comment}>
                    <Person who={item.who} size={28} />
                    <div className={styles.bubble}>
                      <div className={styles.commentHead}>
                        <strong>{item.who.name}</strong>
                        <span className={styles.muted}>{when(item.at)}</span>
                      </div>
                      <div className={styles.commentText}>{item.text}</div>
                    </div>
                  </li>
                ) : (
                  <li key={item.key} className={styles.event}>
                    <Person who={item.who} size={20} />
                    <span>
                      <strong>{item.who.name}</strong> {item.text}
                    </span>
                    <span className={styles.muted}>· {when(item.at)}</span>
                  </li>
                ),
              )}
            </ol>
            <div className={styles.composer}>
              <textarea
                className={styles.input}
                placeholder="Leave a comment… the agents in Chats see it too"
                aria-label="Comment"
                rows={2}
                value={comment}
                onChange={(event) => setComment(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) void send();
                }}
              />
              <Button size="sm" variant="primary" disabled={comment.trim() === ""} onClick={() => void send()}>
                <SendHorizontal size={14} aria-hidden="true" />
                Comment
              </Button>
            </div>
          </section>
        </main>

        <aside className={styles.side} aria-label="Properties">
          <dl className={styles.props}>
            <dt>Status</dt>
            <dd>
              <TaskStatusIcon status={task.status} />
              {STATUS_WORD[task.status]}
            </dd>
            <dt>Assignee</dt>
            <dd>
              {assignee ? (
                <>
                  <AgentAvatar agent={assignee} size={20} />
                  {assignee.display_name}
                </>
              ) : (
                <span className={styles.muted}>Automatic</span>
              )}
            </dd>
            <dt>Author</dt>
            <dd>
              <Person who={author} size={20} />
              {author.name}
            </dd>
            <dt>Created</dt>
            <dd>{when(task.created_at)}</dd>
            <dt>Category</dt>
            <dd>
              <span className={styles.tag}>{task.type || "task"}</span>
            </dd>
            {task.priority ? (
              <>
                <dt>Priority</dt>
                <dd className={styles.capital}>{task.priority.toLowerCase()}</dd>
              </>
            ) : null}
            <dt>Project</dt>
            <dd>{project?.name ?? "—"}</dd>
            {parentKey ? (
              <>
                <dt>Parent</dt>
                <dd title={objective.title}>
                  <span className={styles.crumb}>{parentKey}</span> {objective.title}
                </dd>
              </>
            ) : null}
            {links && links.after.length > 0 ? (
              <>
                <dt>Waits for</dt>
                <dd className={styles.stack}>
                  {links.after.map((other) => (
                    <span key={other.task_id} className={styles.dep}>
                      <TaskStatusIcon status={other.status} size={12} />
                      {other.title}
                    </span>
                  ))}
                </dd>
              </>
            ) : null}
            {links && links.unblocks.length > 0 ? (
              <>
                <dt>Unblocks</dt>
                <dd className={styles.stack}>
                  {links.unblocks.map((other) => (
                    <span key={other.task_id} className={styles.dep}>
                      <TaskStatusIcon status={other.status} size={12} />
                      {other.title}
                    </span>
                  ))}
                </dd>
              </>
            ) : null}
          </dl>
        </aside>
      </div>
    </div>
  );
}
