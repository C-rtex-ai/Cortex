import { useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useTasks } from "../state/TasksProvider";
import { MAX_TITLE_CHARS, titleOf } from "../taskView";
import { trapFocus, useModalFocus } from "./AddAgentDialog";
import addStyles from "./AddAgentDialog.module.css";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./NewTaskDialog.module.css";

/**
 * The New task dialog of the Tasks screen, laid out like a tracker's new issue: the project, a title, a description.
 * It makes an Objective with one Task, which no Agent is assigned to: the dispatcher gives it to any eligible Agent of
 * the project. Ctrl+Enter creates it.
 */
export function NewTaskDialog({ onClose }: { onClose: () => void }) {
  const { state } = useAgents();
  const { createObjective } = useTasks();
  const titleId = useId();
  const titleInput = useRef<HTMLInputElement>(null);
  const { projects } = state;
  const selected = state.agents.find((agent) => agent.agent_id === state.selectedId);
  // The project of the selected Agent, else the first one.
  const [projectId, setProjectId] = useState(selected?.project_id ?? projects[0]?.project_id ?? "");
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  useModalFocus(titleInput, busy, onClose);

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
      await createObjective({ project_id: projectId, title: name, tasks: [{ key: "task", title: name, description: text }] });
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
            onChange={(event) => setProjectId(event.target.value)}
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
        {error ? <ErrorNotice error={error} onDismiss={() => setError(null)} /> : null}
        <div className={styles.footer}>
          <span className={styles.hint}>An agent of the project takes it · Ctrl+Enter to create</span>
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
