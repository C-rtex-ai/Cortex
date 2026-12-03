import { Check, ChevronRight, ExternalLink, RotateCcw, Trash2, XCircle } from "lucide-react";
import { useState, type KeyboardEvent, type MouseEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { accentOf } from "../feed";
import { useAgents } from "../state/AgentsProvider";
import { useTasks } from "../state/TasksProvider";
import {
  TASK_GROUPS,
  isApprovable,
  isOpenTask,
  lastAttempt,
  objectiveGroup,
  taskGroup,
  taskKeys,
  type TaskGroup,
} from "../taskView";
import { AgentAvatar } from "./Avatar";
import { ConfirmDialog } from "./ConfirmDialog";
import { ContextMenu, useContextMenu, type MenuItem } from "./ContextMenu";
import { ErrorNotice } from "./ErrorNotice";
import { TaskPage } from "./TaskPage";
import { TaskStatusIcon } from "./TaskStatus";
import styles from "./TaskTable.module.css";

/** The tasks the person took off the list, kept on this computer. */
export const HIDDEN_TASKS_KEY = "cortex.hiddenTasks";
const PROJECT_COLORS = ["var(--info)", "var(--violet)", "var(--teal)", "var(--rose)", "var(--warning)", "var(--healthy)"];
const DAY = new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" });

function readHidden(): Set<string> {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(HIDDEN_TASKS_KEY) ?? "[]");
    return new Set(Array.isArray(value) ? value.filter((id): id is string => typeof id === "string") : []);
  } catch {
    return new Set();
  }
}

/** One line of the list: a Task, or an Objective whose Tasks sit under it. */
interface Entry {
  objective: ObjectiveDto;
  task: TaskDto | null;
  children: TaskDto[];
  group: TaskGroup;
}

/** The Tasks screen: every Task in four groups, the way an issue tracker lists issues; a click opens its page. */
export function TaskTable() {
  const { objectives, error, cancelling, cancelTask, cancelObjective, approveTask, retryTask } = useTasks();
  const { state } = useAgents();
  const [actionError, setActionError] = useState<ErrorDto | null>(null);
  const [projectFilter, setProjectFilter] = useState("");
  const [openTaskId, setOpenTaskId] = useState<string | null>(null);
  const [hidden, setHidden] = useState<Set<string>>(readHidden);
  const [folded, setFolded] = useState<Set<string>>(() => new Set());
  const [removing, setRemoving] = useState<{ ids: string[]; title: string; cancel: () => Promise<void> } | null>(null);
  const menu = useContextMenu<{ objective: ObjectiveDto; task: TaskDto | null }>();

  const manyProjects = state.projects.length > 1;
  const shownProject = manyProjects && state.projects.some((project) => project.project_id === projectFilter) ? projectFilter : "";
  const all = objectives ?? [];
  const keys = taskKeys(all, state.projects);
  const projectColor = (projectId: string) => PROJECT_COLORS[accentOf(projectId, PROJECT_COLORS.length)];

  const hide = (ids: string[]) => {
    const next = new Set(hidden);
    ids.forEach((id) => next.add(id));
    setHidden(next);
    localStorage.setItem(HIDDEN_TASKS_KEY, JSON.stringify([...next]));
  };

  /** Runs a decision; a refusal shows above the list. */
  const run = async (action: () => Promise<void>) => {
    setActionError(null);
    try {
      await action();
    } catch (reason) {
      setActionError(toErrorDto(reason));
    }
  };

  /** Removes from the list at once when nothing runs; an open task is cancelled first, after asking. */
  const askRemove = (objective: ObjectiveDto, task: TaskDto | null) => {
    const ids = task ? [task.task_id] : [objective.objective_id, ...objective.tasks.map((child) => child.task_id)];
    const open = task ? isOpenTask(task) : objective.tasks.some(isOpenTask);
    if (!open) {
      hide(ids);
      return;
    }
    setRemoving({
      ids,
      title: task?.title ?? objective.title,
      cancel: () => (task ? cancelTask(task.task_id) : cancelObjective(objective.objective_id)),
    });
  };

  // An open page wins over the list while its task is still there.
  const opened = all.flatMap((objective) => objective.tasks.map((task) => ({ objective, task }))).find(({ task }) => task.task_id === openTaskId);
  if (opened) {
    return (
      <TaskPage
        objective={opened.objective}
        task={opened.task}
        taskKey={keys.get(opened.task.task_id) ?? ""}
        parentKey={opened.objective.tasks.length > 1 ? (keys.get(opened.objective.objective_id) ?? null) : null}
        onBack={() => setOpenTaskId(null)}
        onRemove={() => {
          askRemove(opened.objective, opened.task);
          if (!isOpenTask(opened.task)) setOpenTaskId(null);
        }}
      />
    );
  }

  const entries: Entry[] = all
    .filter((objective) => (shownProject === "" || objective.project_id === shownProject) && !hidden.has(objective.objective_id))
    .flatMap((objective): Entry[] => {
      const children = objective.tasks.filter((task) => !hidden.has(task.task_id));
      if (children.length === 0) return [];
      if (objective.tasks.length === 1) return [{ objective, task: children[0], children: [], group: taskGroup(children[0]) }];
      return [{ objective, task: null, children, group: objectiveGroup({ ...objective, tasks: children }) }];
    })
    .sort((a, b) => (b.task?.created_at ?? b.objective.created_at).localeCompare(a.task?.created_at ?? a.objective.created_at));

  const menuItems = (objective: ObjectiveDto, task: TaskDto | null): MenuItem[] => {
    const items: MenuItem[] = [];
    if (task) items.push({ label: "Open", icon: <ExternalLink size={14} />, onSelect: () => setOpenTaskId(task.task_id) });
    if (task && isApprovable(task))
      items.push({ label: "Approve", icon: <Check size={14} />, onSelect: () => void run(() => approveTask(task.task_id, lastAttempt(task)?.execution_id)) });
    if (task?.status === "BLOCKED")
      items.push({ label: "Retry", icon: <RotateCcw size={14} />, onSelect: () => void run(() => retryTask(task.task_id, lastAttempt(task)?.execution_id)) });
    const open = task ? isOpenTask(task) : objective.tasks.some(isOpenTask);
    if (open)
      items.push({
        label: "Cancel",
        icon: <XCircle size={14} />,
        onSelect: () => void run(() => (task ? cancelTask(task.task_id) : cancelObjective(objective.objective_id))),
      });
    items.push({ label: "Remove", icon: <Trash2 size={14} />, destructive: true, onSelect: () => askRemove(objective, task) });
    return items;
  };

  const row = (objective: ObjectiveDto, task: TaskDto | null, children: TaskDto[], nested = false) => {
    const id = task?.task_id ?? objective.objective_id;
    const title = task?.title ?? objective.title;
    const parent = task === null;
    const isFolded = folded.has(id);
    const assignee = task ? state.agents.find((agent) => agent.agent_id === (lastAttempt(task)?.agent_id ?? task.assigned_agent_id)) : undefined;
    const activate = () => {
      if (task) setOpenTaskId(task.task_id);
      else setFolded((held) => {
        const next = new Set(held);
        if (!next.delete(id)) next.add(id);
        return next;
      });
    };
    const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.target !== event.currentTarget || (event.key !== "Enter" && event.key !== " ")) return;
      event.preventDefault();
      activate();
    };
    const stop = (event: MouseEvent) => event.stopPropagation();
    const done = children.filter((child) => child.status === "COMPLETED").length;
    return (
      <div key={id} className={styles.entry}>
        <div
          role="row"
          tabIndex={0}
          aria-label={title}
          aria-expanded={parent ? !isFolded : undefined}
          className={`${styles.row} ${nested ? styles.nested : ""}`}
          onClick={activate}
          onKeyDown={onKeyDown}
          onContextMenu={(event) => menu.openAt(event, { objective, task })}
        >
          <span className={styles.chevronSlot} aria-hidden="true">
            {parent ? <ChevronRight size={14} className={styles.chevron} data-open={!isFolded || undefined} /> : null}
          </span>
          <TaskStatusIcon status={task?.status ?? objective.status} />
          <span className={styles.key}>
            <span className={styles.dot} style={{ background: projectColor(objective.project_id) }} aria-hidden="true" />
            {keys.get(id)}
          </span>
          <span className={styles.title} title={title}>
            {title}
          </span>
          {parent ? (
            <span className={styles.count} title={`${done} of ${children.length} done`}>
              <span className={styles.countTrack} aria-hidden="true">
                <span style={{ width: `${(done / children.length) * 100}%` }} />
              </span>
              {done}/{children.length}
            </span>
          ) : null}
          <span className={styles.fill} />
          <span className={styles.quick} onClick={stop}>
            {task && isApprovable(task) ? (
              <button
                type="button"
                className={styles.quickButton}
                aria-label={`Approve task ${title}`}
                disabled={cancelling.has(task.task_id)}
                onClick={() => void run(() => approveTask(task.task_id, lastAttempt(task)?.execution_id))}
              >
                <Check size={14} aria-hidden="true" />
                Approve
              </button>
            ) : null}
            <button
              type="button"
              className={`${styles.quickButton} ${styles.removeButton}`}
              aria-label={`Remove task ${title}`}
              title="Remove"
              onClick={() => askRemove(objective, task)}
            >
              <Trash2 size={14} aria-hidden="true" />
            </button>
          </span>
          {assignee ? (
            <span className={styles.assignee} title={assignee.display_name}>
              <AgentAvatar agent={assignee} size={20} />
            </span>
          ) : (
            <span className={styles.assignee} />
          )}
          <span className={styles.date}>{DAY.format(new Date(task?.created_at ?? objective.created_at))}</span>
        </div>
        {parent && !isFolded ? children.map((child) => row(objective, child, [], true)) : null}
      </div>
    );
  };

  let empty: string | null = null;
  if (objectives === null) empty = error ? null : "Loading tasks…";
  else if (entries.length === 0) empty = shownProject === "" ? "No tasks yet. Create one with New task." : "No tasks in this project.";

  return (
    <div className={styles.area}>
      {manyProjects ? (
        <div className={styles.filter} role="tablist" aria-label="Project filter">
          {[{ project_id: "", name: "All projects" }, ...state.projects].map((project) => (
            <button
              key={project.project_id}
              type="button"
              role="tab"
              aria-selected={shownProject === project.project_id}
              className={`${styles.pill} ${shownProject === project.project_id ? styles.pillOn : ""}`}
              onClick={() => setProjectFilter(project.project_id)}
            >
              {project.project_id ? <span className={styles.dot} style={{ background: projectColor(project.project_id) }} aria-hidden="true" /> : null}
              {project.name}
            </button>
          ))}
        </div>
      ) : null}
      {actionError || error ? (
        <div className={styles.notice}>
          <ErrorNotice error={actionError ?? error!} onDismiss={actionError ? () => setActionError(null) : undefined} />
        </div>
      ) : null}
      <div role="table" aria-label="Tasks" className={styles.table}>
        {TASK_GROUPS.map((group) => {
          const inGroup = entries.filter((entry) => entry.group === group.id);
          if (inGroup.length === 0) return null;
          const groupFolded = folded.has(`group:${group.id}`);
          return (
            <section key={group.id} className={styles.group} aria-label={group.label}>
              <button
                type="button"
                className={styles.groupHead}
                aria-expanded={!groupFolded}
                onClick={() =>
                  setFolded((held) => {
                    const next = new Set(held);
                    if (!next.delete(`group:${group.id}`)) next.add(`group:${group.id}`);
                    return next;
                  })
                }
              >
                <ChevronRight size={14} className={styles.chevron} data-open={!groupFolded || undefined} aria-hidden="true" />
                <TaskStatusIcon status={group.id === "progress" ? "RUNNING" : group.id === "review" ? "BLOCKED" : group.id === "backlog" ? "READY" : "COMPLETED"} />
                <span className={styles.groupLabel}>{group.label}</span>
                <span className={styles.groupCount}>{inGroup.length}</span>
              </button>
              {groupFolded ? null : inGroup.map((entry) => row(entry.objective, entry.task, entry.children))}
            </section>
          );
        })}
      </div>
      {empty ? (
        <p className={styles.empty} data-loading={objectives === null || undefined}>
          {empty}
        </p>
      ) : null}
      {menu.open ? (
        <ContextMenu
          key={menu.open.id}
          anchor={menu.open.at}
          label={`Actions for ${menu.open.target.task?.title ?? menu.open.target.objective.title}`}
          items={menuItems(menu.open.target.objective, menu.open.target.task)}
          onClose={menu.close}
        />
      ) : null}
      {removing ? (
        <ConfirmDialog
          title="Cancel and remove?"
          confirmLabel="Cancel and remove"
          busyLabel="Removing…"
          destructive
          onConfirm={async () => {
            await removing.cancel();
            hide(removing.ids);
          }}
          onClose={() => setRemoving(null)}
        >
          “{removing.title}” is still open. Cortex stops it first, then takes it off the list.
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
