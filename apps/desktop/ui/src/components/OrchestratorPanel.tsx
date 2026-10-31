import { useEffect, useRef, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ConversationDto, ErrorDto, ObjectiveDto, TaskDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useTasks } from "../state/TasksProvider";
import { agentName, lastAttempt, taskDetail } from "../taskView";
import { Button } from "./Button";
import { CollaborationSection } from "./CollaborationSection";
import { Composer } from "./Composer";
import { Details, Fact } from "./Details";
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

/** What a pause did and why, in a line: "Paused · running turns interrupted · lunch". */
function pauseLine(objective: ObjectiveDto): string {
  const { policy, reason } = objective.flow;
  return [
    "Paused",
    policy === "interrupt" ? "running turns interrupted" : "running attempts end by themselves",
    reason,
  ]
    .filter(Boolean)
    .join(" · ");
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
        <>
          <p className={`${styles.note} ${task.status === "FAILED" ? styles.failure : ""}`}>{detail.text}</p>
          {detail.raw !== undefined ? (
            <Details>
              <Fact label="Code">{detail.code}</Fact>
              <Fact label="Message">{detail.raw}</Fact>
            </Details>
          ) : null}
        </>
      ) : null}
    </div>
  );
}

/** The chats the Core holds, newest first; the current one is marked, and an earlier one opens read-only. */
function ConversationHistory({
  conversations,
  objectives,
  currentId,
  onOpen,
}: {
  conversations: ConversationDto[] | null;
  objectives: ObjectiveDto[] | null;
  currentId: string | null;
  onOpen: (conversationId: string) => void;
}) {
  if (conversations === null) return <p className={styles.empty}>Loading…</p>;
  if (conversations.length === 0) return <p className={styles.empty}>No conversations yet.</p>;
  return (
    <ul className={styles.history} aria-label="Conversations">
      {[...conversations].reverse().map((conversation) => {
        const given = (objectives ?? []).filter((objective) => objective.conversation_id === conversation.conversation_id);
        const current = conversation.conversation_id === currentId;
        return (
          <li key={conversation.conversation_id}>
            <button
              type="button"
              className={styles.historyItem}
              aria-current={current ? "true" : undefined}
              onClick={() => onOpen(conversation.conversation_id)}
            >
              <span className={styles.title}>{given.length > 0 ? given[0].title : "Empty conversation"}</span>
              <span className={styles.meta}>
                {new Date(conversation.created_at).toLocaleString()} · {given.length}{" "}
                {given.length === 1 ? "instruction" : "instructions"}
                {current ? " · current" : ""}
              </span>
            </button>
          </li>
        );
      })}
    </ul>
  );
}

/**
 * The Orchestrator tab: the Objectives of the current conversation, oldest first, each with its Tasks and what they
 * report, and the field that turns an instruction into a new Objective with one Task for an Agent to take. The
 * History lists the earlier conversations; one opened there is read-only.
 */
export function OrchestratorPanel({ draft, setDraft }: { draft: string; setDraft: (draft: string) => void }) {
  const { state } = useAgents();
  const {
    objectives,
    conversations,
    conversation,
    error: readError,
    cancelling,
    createObjective,
    cancelObjective,
    pauseObjective,
    resumeObjective,
    startConversation,
  } = useTasks();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId);
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [history, setHistory] = useState(false);
  // The conversation opened from the History; null is the current one.
  const [viewing, setViewing] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const currentId = conversations && conversations.length > 0 ? conversations[conversations.length - 1].conversation_id : null;
  const shown = viewing === null ? conversation : (objectives ?? []).filter((objective) => objective.conversation_id === viewing);

  // The newest Objective is at the bottom: keep it in view when one is added.
  const count = shown?.length ?? 0;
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
  // An earlier conversation is read-only: a new instruction goes to the current one.
  const blocked =
    viewing !== null
      ? "Earlier conversations are read-only. Start a new conversation to send"
      : projectId === null
        ? unresolved
        : null;

  const send = async () => {
    if (projectId === null || blocked !== null || empty || sending) return;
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

  // A new conversation is the current one from now on, so the History and any earlier view are left.
  const startNew = async () => {
    setError(null);
    try {
      await startConversation();
      setViewing(null);
      setHistory(false);
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const open = (conversationId: string) => {
    setViewing(conversationId === currentId ? null : conversationId);
    setHistory(false);
  };

  /** Runs a decision about an Objective (cancel, pause, resume); a refusal shows under the list. */
  const decide = async (action: () => Promise<void>) => {
    setError(null);
    try {
      await action();
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const notice = error ?? (conversation === null ? readError : null);

  return (
    <div className={styles.orchestrator}>
      <div className={styles.toolbar}>
        {viewing !== null ? (
          <Button size="sm" onClick={() => setViewing(null)}>
            Back to current
          </Button>
        ) : null}
        <Button size="sm" aria-pressed={history} onClick={() => setHistory((open) => !open)}>
          History
        </Button>
        <Button size="sm" disabled={!conversation?.length || sending} onClick={() => void startNew()}>
          New conversation
        </Button>
      </div>
      <CollaborationSection />
      <div ref={list} className={styles.list} role="log" aria-label="Orchestrator messages" aria-live="off">
        {history ? (
          <ConversationHistory
            conversations={conversations}
            objectives={objectives}
            currentId={currentId}
            onOpen={open}
          />
        ) : shown === null ? (
          notice ? null : <p className={styles.empty}>Loading…</p>
        ) : shown.length === 0 ? (
          <p className={styles.empty}>No instructions yet. Describe a task below.</p>
        ) : (
          shown.map((objective) => (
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
                {objective.status === "PAUSED" ? (
                  <Button
                    size="sm"
                    aria-label={`Resume objective ${objective.title}`}
                    disabled={cancelling.has(objective.objective_id)}
                    onClick={() => void decide(() => resumeObjective(objective.objective_id))}
                  >
                    Resume
                  </Button>
                ) : null}
                {objective.status === "RUNNING" ? (
                  <Button
                    size="sm"
                    aria-label={`Pause objective ${objective.title}`}
                    title="Nothing new starts; running attempts end by themselves"
                    disabled={cancelling.has(objective.objective_id)}
                    onClick={() => void decide(() => pauseObjective(objective.objective_id))}
                  >
                    Pause
                  </Button>
                ) : null}
                {objective.status === "RUNNING" ||
                (objective.status === "PAUSED" && objective.flow.policy === "drain") ? (
                  <Button
                    size="sm"
                    aria-label={`Pause objective ${objective.title} and interrupt its running turns`}
                    title="Nothing new starts and the running turns are interrupted"
                    disabled={cancelling.has(objective.objective_id)}
                    onClick={() => void decide(() => pauseObjective(objective.objective_id, "interrupt"))}
                  >
                    Interrupt
                  </Button>
                ) : null}
                {objective.status === "RUNNING" || objective.status === "PAUSED" ? (
                  <Button
                    size="sm"
                    aria-label={`Cancel objective ${objective.title}`}
                    disabled={cancelling.has(objective.objective_id)}
                    title={cancelling.has(objective.objective_id) ? "Cancelling…" : undefined}
                    onClick={() => void decide(() => cancelObjective(objective.objective_id))}
                  >
                    Cancel
                  </Button>
                ) : null}
              </div>
              {objective.flow.state === "PAUSED" ? (
                <p className={styles.note} title={`generation ${objective.flow.generation}`}>
                  {pauseLine(objective)}
                </p>
              ) : null}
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
        inputDisabled={blocked !== null}
        inputTitle={blocked ?? undefined}
        sendDisabled={blocked !== null || empty || sending}
        sendTitle={blocked ?? (empty ? "Type an instruction first" : undefined)}
      />
    </div>
  );
}
