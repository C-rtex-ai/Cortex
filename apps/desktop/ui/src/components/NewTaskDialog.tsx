import { useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { CreateTaskRequest, ErrorDto } from "../api/types";
import { defaultModelLabel, taskAgents, taskModels, taskReadiness, type ReadinessNote } from "../newTask";
import { useAgents } from "../state/AgentsProvider";
import { useRunFix } from "../state/ErrorFixes";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import { MAX_TITLE_CHARS, titleOf } from "../taskView";
import { trapFocus, useModalFocus } from "./AddAgentDialog";
import addStyles from "./AddAgentDialog.module.css";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./NewTaskDialog.module.css";
import { useAgentCommands } from "./useAgentCommands";

/**
 * The New task dialog of the Tasks screen, laid out like a tracker's new issue: the project, a title, a description,
 * then who runs it and on which model. It makes an Objective with one Task. In automatic mode no Agent is assigned:
 * the dispatcher gives it to an eligible Agent of the project and records why. The model is offered only when the
 * Core would use it, and nothing about effort is, since no runtime contract carries one. Ctrl+Enter creates it.
 */
export function NewTaskDialog({ onClose }: { onClose: () => void }) {
  const { state } = useAgents();
  const { createObjective } = useTasks();
  const { settings } = useSettings();
  const { setup } = useRuntimeSetup();
  const runFix = useRunFix();
  const runCommand = useAgentCommands();
  const titleId = useId();
  const titleInput = useRef<HTMLInputElement>(null);
  const { projects } = state;
  const selected = state.agents.find((agent) => agent.agent_id === state.selectedId);
  // The project of the selected Agent, else the first one.
  const [projectId, setProjectId] = useState(selected?.project_id ?? projects[0]?.project_id ?? "");
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  // "" is the automatic mode, or the model Cortex chooses.
  const [agentId, setAgentId] = useState("");
  const [model, setModel] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  useModalFocus(titleInput, busy, onClose);

  const candidates = taskAgents(projectId, state.agents);
  const chosen = candidates.filter((agent) => agentId === "" || agent.agent_id === agentId);
  const models = taskModels(chosen, state.runtimes, settings);
  // A model picked for an Agent that cannot switch is dropped, never sent.
  const sentModel = models?.includes(model) ? model : "";
  const notes = state.loaded ? taskReadiness(agentId, candidates, state.runtimes, setup) : [];
  const runtimeName = (runtimeId: string) =>
    state.runtimes.find((runtime) => runtime.runtime_id === runtimeId)?.display_name ?? runtimeId;

  const fix = (action: NonNullable<ReadinessNote["action"]>) => {
    if (action.kind === "open-runtimes") {
      onClose();
      runFix?.("open-runtimes");
    } else void runCommand(action.kind, action.agent);
  };

  const name = titleOf(title);
  const blocked = !state.loaded
    ? "Waiting for the projects from the Core"
    : projects.length === 0
      ? "No project yet. Add an agent first"
      : name === ""
        ? "Write a title first"
        : null;

  const create = async () => {
    if (blocked !== null || busy) return;
    setBusy(true);
    setError(null);
    try {
      // A Task with no description would give the Agent nothing to read: the title is then the instruction.
      const text = description.trim() === "" ? name : description;
      const task: CreateTaskRequest = { key: "task", title: name, description: text };
      if (agentId !== "") task.assigned_agent_id = agentId;
      if (sentModel !== "") task.model = sentModel;
      await createObjective({ project_id: projectId, title: name, tasks: [task] });
      onClose();
    } catch (reason) {
      setError(toErrorDto(reason));
      setBusy(false);
    }
  };

  const submit = (event: FormEvent) => {
    event.preventDefault();
    void create();
  };
  const createFromKeyboard = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      void create();
    }
  };

  return (
    <div className={addStyles.backdrop}>
      <div className={addStyles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        onSubmit={submit}
        onKeyDown={(event) => {
          trapFocus(event);
          createFromKeyboard(event);
        }}
      >
        <div className={styles.crumbs}>
          <select
            className={styles.project}
            aria-label="Project"
            value={projectId}
            disabled={busy || projects.length === 0}
            onChange={(event) => {
              setProjectId(event.target.value);
              setAgentId("");
            }}
          >
            {projects.map((project) => (
              <option key={project.project_id} value={project.project_id}>
                {project.name}
              </option>
            ))}
          </select>
          <span className={styles.sep} aria-hidden="true">
            ›
          </span>
          <h2 id={titleId} className={styles.heading}>
            New task
          </h2>
        </div>
        <input
          ref={titleInput}
          className={styles.title}
          type="text"
          aria-label="Title"
          placeholder="Task title"
          autoComplete="off"
          maxLength={MAX_TITLE_CHARS}
          value={title}
          disabled={busy}
          onChange={(event) => setTitle(event.target.value)}
        />
        <textarea
          className={styles.description}
          aria-label="Description"
          placeholder="Add a description…"
          rows={7}
          value={description}
          disabled={busy}
          onChange={(event) => setDescription(event.target.value)}
        />
        <div className={styles.options}>
          <label className={styles.option}>
            <span className={styles.label}>Agent</span>
            <select
              className={styles.project}
              aria-label="Agent"
              value={agentId}
              disabled={busy || projects.length === 0}
              onChange={(event) => setAgentId(event.target.value)}
            >
              <option value="">Automatic: Cortex picks a ready agent</option>
              {candidates.map((agent) => (
                <option key={agent.agent_id} value={agent.agent_id}>
                  {`${agent.display_name} · ${runtimeName(agent.runtime_id)} · ${agent.state}`}
                </option>
              ))}
            </select>
          </label>
          {models && settings ? (
            <label className={styles.option}>
              <span className={styles.label}>Model</span>
              <select
                className={styles.project}
                aria-label="Model"
                value={sentModel}
                disabled={busy}
                onChange={(event) => setModel(event.target.value)}
              >
                <option value="">{defaultModelLabel(settings)}</option>
                {models.map((option) => (
                  <option key={option} value={option}>
                    {option}
                  </option>
                ))}
              </select>
            </label>
          ) : null}
        </div>
        {notes.length > 0 ? (
          <ul className={styles.notes} aria-label="Before it can run">
            {notes.map((note) => (
              <li key={note.text} className={styles.note}>
                <span>{note.text}</span>
                {note.action ? (
                  <Button size="sm" disabled={busy} onClick={() => fix(note.action!)}>
                    {note.action.kind === "open-runtimes"
                      ? "Open Runtimes"
                      : `${note.action.kind === "start" ? "Start" : "Resume"} ${note.action.agent.display_name}`}
                  </Button>
                ) : null}
              </li>
            ))}
          </ul>
        ) : null}
        {error ? <ErrorNotice error={error} onDismiss={() => setError(null)} /> : null}
        <div className={styles.footer}>
          <span className={styles.hint}>
            {agentId === "" ? "An agent of the project takes it" : "Only the chosen agent takes it"} · Ctrl+Enter to create
          </span>
          <div className={addStyles.buttons}>
            <Button disabled={busy} onClick={onClose}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={blocked !== null || busy} title={blocked ?? undefined}>
              Create task
            </Button>
          </div>
        </div>
      </form>
    </div>
  );
}
