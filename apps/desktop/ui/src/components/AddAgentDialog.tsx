import {
  useEffect,
  useId,
  useRef,
  useState,
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  type RefObject,
} from "react";

import { toErrorDto } from "../api/errors";
import { ORCHESTRATOR_ROLE_CAPABILITY, type ErrorDto, type InteractionMode } from "../api/types";
import {
  DEFAULT_RUNTIME_ID,
  modelLabel,
  resolveModelName,
  runtimeHasTerminal,
  runtimeLabel,
  runtimeModelHint,
} from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { OrchestratorRoleField } from "./OrchestratorRoleField";
import styles from "./AddAgentDialog.module.css";

/** The Model list's entry for a name typed by hand; it cannot be a model name itself. */
const OTHER_MODEL = "__other__";

const NEW_PROJECT_VALUE = "";
/** The longest name the Core takes (`display_name`). */
const MAX_NAME_CHARS = 64;
/** What each interaction mode gives the operator (ADR 0006). */
export const INTERACTION_HINTS: Record<InteractionMode, string> = {
  structured: "A console in the right panel: send instructions and read the structured output.",
  terminal: "The runtime's own terminal in the agent's card, with its own input. Console instructions are typed into it.",
};
const FOCUSABLE = "button, input, select, textarea";

interface FieldControlProps {
  id: string;
  "aria-describedby": string | undefined;
  "aria-invalid": true | undefined;
}

export function Field({
  label,
  hint,
  error,
  children,
}: {
  label: string;
  hint?: string;
  error?: string;
  children: (control: FieldControlProps) => ReactNode;
}) {
  const id = useId();
  const noteId = `${id}-note`;
  const note = error ?? hint;
  return (
    <div className={styles.field}>
      <label className={styles.label} htmlFor={id}>
        {label}
      </label>
      {children({
        id,
        "aria-describedby": note ? noteId : undefined,
        "aria-invalid": error ? true : undefined,
      })}
      {note ? (
        <p id={noteId} className={error ? styles.error : styles.hint}>
          {note}
        </p>
      ) : null}
    </div>
  );
}

/** Focus enters the dialog on `initial` and returns to what had it; Escape closes the dialog unless it is `busy`. */
export function useModalFocus(initial: RefObject<HTMLElement | null>, busy: boolean, onClose: () => void) {
  useEffect(() => {
    const opener = document.activeElement;
    initial.current?.focus();
    return () => {
      if (opener instanceof HTMLElement) opener.focus();
    };
  }, [initial]);

  useEffect(() => {
    const closeOnEscape = (event: globalThis.KeyboardEvent) => {
      if (event.key === "Escape" && !busy) onClose();
    };
    document.addEventListener("keydown", closeOnEscape);
    return () => document.removeEventListener("keydown", closeOnEscape);
  }, [busy, onClose]);
}

/** Keeps Tab inside the dialog form it is set on. */
export function trapFocus(event: KeyboardEvent<HTMLFormElement>) {
  if (event.key === "Tab") {
    const focusable = Array.from(event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
      (element) => !(element as HTMLButtonElement).disabled,
    );
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  }
}

export function AddAgentDialog({ onClose, initialRuntimeId = DEFAULT_RUNTIME_ID }: { onClose: () => void; initialRuntimeId?: string }) {
  const { state, createProject, createAgent, listRuntimeModels } = useAgents();
  const { projects } = state;
  const titleId = useId();
  const nameInput = useRef<HTMLInputElement>(null);
  const projectNameInput = useRef<HTMLInputElement>(null);
  const rootPathInput = useRef<HTMLInputElement>(null);

  const [name, setName] = useState("");
  /** The chosen Project's id, or `null` for a new one. */
  const [projectId, setProjectId] = useState<string | null>(projects[0]?.project_id ?? null);
  const [projectName, setProjectName] = useState("");
  const [rootPath, setRootPath] = useState("");
  const [runtimeId, setRuntimeId] = useState(initialRuntimeId);
  const [preferred, setInteraction] = useState<InteractionMode>("terminal");
  const [orchestratorChosen, setOrchestratorChosen] = useState(false);
  const [model, setModel] = useState("");
  // "Other…" in the Model list: the name typed is resolved by resolveModelName when the Agent is created.
  const [otherModel, setOtherModel] = useState(false);
  const [typedModel, setTypedModel] = useState("");
  // The runtime the Core lists for the choice; the default when it is not listed (the Core then refuses it).
  const runtimes = state.runtimes;
  const runtime = runtimes.find((candidate) => candidate.runtime_id === runtimeId) ?? runtimes[0];
  const chosenRuntimeId = runtime?.runtime_id ?? DEFAULT_RUNTIME_ID;
  const terminalAvailable = runtimeHasTerminal(runtime);
  /** The role counts only where the runtime can keep an orchestrator to coordinating (ADR 0035). */
  const canOrchestrate = runtime?.capabilities.includes(ORCHESTRATOR_ROLE_CAPABILITY) === true;
  const orchestrator = orchestratorChosen && canOrchestrate;
  /**
   * Terminal is the default; a runtime without an interactive terminal cannot keep it, so the choice falls back to
   * structured. An orchestrator is always structured: a terminal is the CLI's own interface, which Cortex cannot restrict.
   */
  const interaction: InteractionMode =
    !orchestrator && preferred === "terminal" && terminalAvailable ? "terminal" : "structured";
  /** The names the runtime offers, tagged with the runtime they were listed for, so a stale answer is never shown. */
  const [modelList, setModelList] = useState<{ runtimeId: string; names: string[]; error?: ErrorDto }>({
    runtimeId: "",
    names: [],
  });
  const modelsReady = modelList.runtimeId === chosenRuntimeId;
  const names = modelsReady ? modelList.names : [];
  const chosenModel = otherModel ? resolveModelName(typedModel, names, chosenRuntimeId) : model;
  const modelHint = !modelsReady
    ? "Loading the models of this runtime…"
    : modelList.error
      ? modelList.error.message
      : names.length > 0
        ? runtimeModelHint(chosenRuntimeId, runtimes)
        : "This runtime offers no model list here: its default is used.";
  const [problems, setProblems] = useState<{ name?: string; projectName?: string; rootPath?: string }>({});
  const [error, setError] = useState<ErrorDto | null>(null);
  const [submitting, setSubmitting] = useState(false);
  // Interaction and Model have defaults that suit a first agent: they are asked about only when someone opens them.
  const [advanced, setAdvanced] = useState(false);
  const advancedId = useId();

  useModalFocus(nameInput, submitting, onClose);

  useEffect(() => {
    let current = true;
    listRuntimeModels(chosenRuntimeId).then(
      (found) => {
        if (current) setModelList({ runtimeId: chosenRuntimeId, names: found });
      },
      (reason) => {
        if (current) setModelList({ runtimeId: chosenRuntimeId, names: [], error: toErrorDto(reason) });
      },
    );
    return () => {
      current = false;
    };
  // Asked again when the Core's runtime list arrives: a dialog opened before it would otherwise keep the first answer.
  }, [chosenRuntimeId, listRuntimeModels, runtimes]);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (submitting) return;
    const found = {
      name: name.trim() === "" ? "Name is required." : undefined,
      projectName: projectId === null && projectName.trim() === "" ? "Project name is required." : undefined,
      rootPath: projectId === null && rootPath.trim() === "" ? "Folder path is required." : undefined,
    };
    setProblems(found);
    const firstInvalid = found.name
      ? nameInput.current
      : found.projectName
        ? projectNameInput.current
        : found.rootPath
          ? rootPathInput.current
          : null;
    if (firstInvalid) {
      firstInvalid.focus();
      return;
    }

    setSubmitting(true);
    setError(null);
    try {
      let targetId = projectId;
      if (targetId === null) {
        const project = await createProject({ name: projectName.trim(), root_path: rootPath.trim() });
        targetId = project.project_id;
        // If creating the Agent fails, a retry must reuse this Project, not create another.
        setProjectId(targetId);
      }
      await createAgent({
        display_name: name.trim(),
        project_id: targetId,
        runtime_id: chosenRuntimeId,
        config: chosenModel === "" ? {} : { model: chosenModel },
        interaction,
        // Only when set: a worker's request is what it always was.
        ...(orchestrator ? { role: "orchestrator" as const } : {}),
      });
      onClose();
    } catch (reason) {
      setError(toErrorDto(reason));
      setSubmitting(false);
    }
  };

  const chooseRuntime = (id: string) => {
    setRuntimeId(id);
    // A model is the runtime's own: the one chosen for another runtime does not carry over.
    setModel("");
    setOtherModel(false);
    setTypedModel("");
  };

  return (
    <div className={styles.backdrop}>
      {/* The backdrop covers the title bar: this strip keeps the window draggable. */}
      <div className={styles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        onSubmit={submit}
        onKeyDown={trapFocus}
      >
        <h2 id={titleId} className={styles.title}>
          Add agent
        </h2>

        {/* The Core's limit, kept while typing instead of refused on submit (QA-007). */}
        <Field label="Name" error={problems.name} hint={`${[...name].length}/${MAX_NAME_CHARS} characters`}>
          {(control) => (
            <input
              {...control}
              ref={nameInput}
              className={styles.input}
              type="text"
              autoComplete="off"
              maxLength={MAX_NAME_CHARS}
              value={name}
              onChange={(event) => setName(event.target.value)}
            />
          )}
        </Field>

        {projects.length > 0 ? (
          <Field label="Project">
            {(control) => (
              <select
                {...control}
                className={styles.input}
                value={projectId ?? NEW_PROJECT_VALUE}
                onChange={(event) => setProjectId(event.target.value === NEW_PROJECT_VALUE ? null : event.target.value)}
              >
                {projects.map((project) => (
                  <option key={project.project_id} value={project.project_id}>
                    {project.name} — {project.root_path}
                  </option>
                ))}
                <option value={NEW_PROJECT_VALUE}>New project…</option>
              </select>
            )}
          </Field>
        ) : null}

        {projectId === null ? (
          <>
            <Field label="Project name" error={problems.projectName}>
              {(control) => (
                <input
                  {...control}
                  ref={projectNameInput}
                  className={styles.input}
                  type="text"
                  autoComplete="off"
                  value={projectName}
                  onChange={(event) => setProjectName(event.target.value)}
                />
              )}
            </Field>
            <Field
              label="Folder path"
              hint="Absolute path of the folder the agent works in."
              error={problems.rootPath}
            >
              {(control) => (
                <input
                  {...control}
                  ref={rootPathInput}
                  className={`${styles.input} ${styles.mono}`}
                  type="text"
                  autoComplete="off"
                  spellCheck={false}
                  value={rootPath}
                  onChange={(event) => setRootPath(event.target.value)}
                />
              )}
            </Field>
          </>
        ) : null}

        <Field
          label="Runtime"
          hint={runtime?.health === "unavailable" ? "Not available now: the agent is created, but starting it fails with the reason on its card." : undefined}
        >
          {(control) => (
            <select
              {...control}
              className={styles.input}
              value={chosenRuntimeId}
              onChange={(event) => chooseRuntime(event.target.value)}
            >
              {runtimes.length > 0 ? (
                runtimes.map((candidate) => (
                  <option key={candidate.runtime_id} value={candidate.runtime_id}>
                    {candidate.health === "unavailable" ? `${candidate.display_name} (unavailable)` : candidate.display_name}
                  </option>
                ))
              ) : (
                <option value={DEFAULT_RUNTIME_ID}>{DEFAULT_RUNTIME_ID}</option>
              )}
            </select>
          )}
        </Field>

        <OrchestratorRoleField
          checked={orchestratorChosen}
          onChange={setOrchestratorChosen}
          capable={canOrchestrate}
          runtimeName={runtimeLabel(chosenRuntimeId, runtimes)}
        />

        <div className={styles.advanced}>
          <button
            type="button"
            className={styles.advancedToggle}
            aria-expanded={advanced}
            aria-controls={advanced ? advancedId : undefined}
            onClick={() => setAdvanced((open) => !open)}
          >
            Advanced options
          </button>
          {advanced ? null : (
            <span className={styles.advancedSummary}>
              {interaction === "terminal" ? "Terminal" : "Structured"} · {chosenModel === "" ? "default model" : chosenModel}
            </span>
          )}
        </div>
        {advanced ? (
          <div id={advancedId} className={styles.advancedFields}>
            <Field label="Interaction" hint={orchestrator ? "An orchestrator runs in the structured mode: it has no terminal." : INTERACTION_HINTS[interaction]}>
              {(control) => (
                <select
                  {...control}
                  className={styles.input}
                  value={interaction}
                  disabled={orchestrator}
                  onChange={(event) => setInteraction(event.target.value as InteractionMode)}
                >
                  <option value="structured">Structured</option>
                  <option value="terminal" disabled={!terminalAvailable}>
                    Terminal
                  </option>
                </select>
              )}
            </Field>

            <Field label="Model" hint={modelHint}>
              {(control) => (
                <select
                  {...control}
                  className={styles.input}
                  value={otherModel ? OTHER_MODEL : model}
                  disabled={!modelsReady}
                  onChange={(event) => {
                    setOtherModel(event.target.value === OTHER_MODEL);
                    if (event.target.value !== OTHER_MODEL) setModel(event.target.value);
                  }}
                >
                  <option value="">Default</option>
                  {names.map((name) => (
                    <option key={name} value={name}>
                      {modelLabel(chosenRuntimeId, name)}
                    </option>
                  ))}
                  <option value={OTHER_MODEL}>Other…</option>
                </select>
              )}
            </Field>
            {otherModel ? (
              <Field
                label="Model name"
                hint={chosenModel === "" ? "Type it as you know it, e.g. fable 5.1: it is corrected." : `Used as ${chosenModel}`}
              >
                {(control) => (
                  <input
                    {...control}
                    className={`${styles.input} ${styles.mono}`}
                    type="text"
                    autoComplete="off"
                    spellCheck={false}
                    placeholder="fable 5.1"
                    value={typedModel}
                    onChange={(event) => setTypedModel(event.target.value)}
                  />
                )}
              </Field>
            ) : null}
          </div>
        ) : null}

        {error ? <ErrorNotice error={error} /> : null}

        <div className={styles.buttons}>
          <Button onClick={onClose} disabled={submitting}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" disabled={submitting}>
            {submitting ? "Creating…" : "Create agent"}
          </Button>
        </div>
      </form>
    </div>
  );
}
