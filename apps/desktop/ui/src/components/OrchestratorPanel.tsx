import { useEffect, useRef, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName, lastAttempt, taskDetail } from "../taskView";
import { Button } from "./Button";
import { Composer } from "./Composer";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./OrchestratorPanel.module.css";
import { TaskStatus } from "./TaskStatus";

/** The Core's limit for a Task title; the first line of the instruction is cut to it. */
const MAX_TITLE_CHARS = 200;

/** Control characters (a tab included), which the Core refuses in a title. */
const CONTROL = /[\u0000-\u001f\u007f-\u009f]+/g;

/**
 * The title of the Objective and its Task: the first line of the instruction that is not blank, with control
 * characters turned into spaces. The description keeps the text as typed.
 */
function titleOf(text: string): string {
  const line = text.split(/\r?\n/).find((candidate) => candidate.trim() !== "") ?? "";
  return Array.from(line.replace(CONTROL, " ").trim()).slice(0, MAX_TITLE_CHARS).join("").trimEnd();
}

/** Header status of the Orchestrator tab: "ready", or how many Tasks are executing now. */
export function OrchestratorStatus() {
  const { objectives, error } = useTasks();
  const running = (objectives ?? []).reduce(
    (total, objective) => total + objective.tasks.filter((task) => task.status === "RUNNING").length,
    0,
  );
  const label = objectives === null ? (error ? "unavailable" : "loading") : running > 0 ? `${running} running` : "ready";
  return (
    <span className={styles.status}>
      <span className={`${styles.dot} ${objectives !== null ? styles.ready : ""}`} aria-hidden="true" />
      {label}
    </span>
  );
}

function TaskEntry({ objective, task }: { objective: ObjectiveDto; task: TaskDto }) {
  const { state } = useAgents();
  const detail = taskDetail(task);
  const attempt = lastAttempt(task);
  // A Task made from one instruction has the title of its Objective: saying it twice adds nothing.
  const showTitle = objective.tasks.length > 1 || task.title !== objective.title;
  return (
    <div className={styles.task}>
      <div className={styles.taskHead}>
        {showTitle ? (
          <span className={styles.taskTitle} title={task.title}>
            {task.title}
          </span>
        ) : null}
        <TaskStatus status={task.status} />
        {task.status === "RUNNING" && attempt ? (
          <span className={styles.meta}>on {agentName(attempt.agent_id, state.agents, state.loaded)}</span>
        ) : null}
      </div>
      {detail?.kind === "result" ? (
        <div className={styles.result}>
          {detail.text}
          {detail.truncated ? <span className={styles.meta}> (truncated)</span> : null}
        </div>
      ) : detail ? (
        <p
          className={`${styles.note} ${task.status === "FAILED" ? styles.failure : ""}`}
          title={detail.code}
        >
          {detail.text}
        </p>
      ) : null}
    </div>
  );
}

/**
 * The Orchestrator tab: the Objectives the Core holds, oldest first, each with its Tasks and what they report,
 * and the field that turns an instruction into a new Objective with one Task for an Agent to take.
 */
export function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void }) {
  const { state } = useAgents();
  const { objectives, error: readError, cancelling, createObjective, cancelObjective } = useTasks();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  const list = useRef<HTMLDivElement>(null);

  // The newest Objective is at the bottom: keep it in view when one is added.
  const count = objectives?.length ?? 0;
  useEffect(() => {
    const element = list.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [count]);

  // The Task goes to the project of the selected Agent; alone, a single project is not ambiguous.
  const projectId = agent ? agent.project_id : state.projects.length === 1 ? state.projects[0].project_id : null;
  // The Task is not assigned to the selected Agent: any eligible Agent of the project may take it.
  const project = state.projects.find((candidate) => candidate.project_id === projectId);
  const unresolved = !state.loaded
    ? "Waiting for the agents and projects from the Core"
    : state.projects.length === 0
      ? "No project yet. Add an agent first"
      : "Select an agent to choose the project of the task";
  const empty = draft.trim() === "";

  const send = async () => {
    if (projectId === null || empty || sending) return;
    const text = draft.trim();
    const title = titleOf(text);
    setSending(true);
    setError(null);
    try {
      await createObjective({
        project_id: projectId,
        title,
        tasks: [{ key: "task", title, description: text }],
      });
      setDraft("");
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setSending(false);
    }
  };

  const cancel = async (objective: ObjectiveDto) => {
    setError(null);
    try {
      await cancelObjective(objective.objective_id);
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const notice = error ?? (objectives === null ? readError : null);

  return (
    <div className={styles.orchestrator}>
      <div ref={list} className={styles.list} role="log" aria-label="Orchestrator messages" aria-live="off">
        {objectives === null ? (
          notice ? null : <p className={styles.empty}>Loading…</p>
        ) : objectives.length === 0 ? (
          <p className={styles.empty}>No instructions yet. Describe a task below.</p>
        ) : (
          objectives.map((objective) => (
            <div
              key={objective.objective_id}
              role="group"
              aria-label={`Objective ${objective.title}`}
              className={styles.objective}
            >
              <div className={styles.head}>
                <span className={styles.title} title={objective.title}>
                  {objective.title}
                </span>
                <TaskStatus status={objective.status} />
                {objective.status === "RUNNING" ? (
                  <Button
                    size="sm"
                    aria-label={`Cancel objective ${objective.title}`}
                    disabled={cancelling.has(objective.objective_id)}
                    title={cancelling.has(objective.objective_id) ? "Cancelling…" : undefined}
                    onClick={() => void cancel(objective)}
                  >
                    Cancel
                  </Button>
                ) : null}
              </div>
              {objective.tasks.map((task) => (
                <TaskEntry key={task.task_id} objective={objective} task={task} />
              ))}
            </div>
          ))
        )}
      </div>
      {notice ? (
        <div className={styles.notice}>
          <ErrorNotice error={notice} onDismiss={error ? () => setError(null) : undefined} />
        </div>
      ) : null}
      <Composer
        context={project ? `project ${project.name}` : "workspace"}
        label="Instruction for the orchestrator"
        placeholder="Instruct the orchestrator"
        value={draft}
        onChange={setDraft}
        onSubmit={() => void send()}
        inputDisabled={projectId === null}
        inputTitle={projectId === null ? unresolved : undefined}
        sendDisabled={projectId === null || empty || sending}
        sendTitle={projectId === null ? unresolved : empty ? "Type an instruction first" : undefined}
      />
    </div>
  );
}
