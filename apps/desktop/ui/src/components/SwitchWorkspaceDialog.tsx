import { useCallback, useEffect, useId, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";

import { agentActions } from "../agentActions";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, WorkspacesDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useWorkspace } from "../state/WorkspaceProvider";
import { Field, trapFocus, useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import dialogStyles from "./AddAgentDialog.module.css";
import styles from "./SwitchWorkspaceDialog.module.css";

/**
 * Moves the Core to another workspace (ADR 0017). Each workspace keeps its own Agents, so the recent ones are the way
 * back to them. The running Agents stop first, and the button says so. After a switch the views reload; after one
 * that did not reach its target the dialog opens again with why.
 */
export function SwitchWorkspaceDialog({ onClose }: { onClose: () => void }) {
  const { state } = useAgents();
  const { listWorkspaces, switchWorkspace, pickWorkspaceFolder, failure, dismissFailure } = useWorkspace();
  const titleId = useId();
  const pathInput = useRef<HTMLInputElement>(null);
  const [path, setPath] = useState("");
  const [workspaces, setWorkspaces] = useState<WorkspacesDto | null>(null);
  const [listError, setListError] = useState<ErrorDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [switching, setSwitching] = useState(false);
  const running = state.agents.filter((agent) => agentActions(agent.state).canStop).length;

  useEffect(() => {
    let cancelled = false;
    listWorkspaces().then(
      (answer) => {
        if (!cancelled) setWorkspaces(answer);
      },
      (reason: unknown) => {
        if (!cancelled) setListError(toErrorDto(reason));
      },
    );
    return () => {
      cancelled = true;
    };
  }, [listWorkspaces]);

  const close = useCallback(() => {
    dismissFailure();
    onClose();
  }, [dismissFailure, onClose]);
  useModalFocus(pathInput, switching, close);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    const target = path.trim();
    if (switching || target === "") return;
    setSwitching(true);
    setError(null);
    dismissFailure();
    try {
      // On success the views reload and this dialog goes with them.
      await switchWorkspace(target);
    } catch (reason) {
      setError(toErrorDto(reason));
      setSwitching(false);
    }
  };

  // The chosen folder only fills the field: the switch still waits for the button, since it stops the running Agents.
  const browse = async () => {
    setError(null);
    try {
      const folder = await pickWorkspaceFolder();
      if (folder !== null) setPath(folder);
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const recent = workspaces?.recent ?? [];
  return createPortal(
    <div className={dialogStyles.backdrop}>
      {/* The backdrop covers the title bar: this strip keeps the window draggable. */}
      <div className={dialogStyles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={dialogStyles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        onSubmit={submit}
        onKeyDown={trapFocus}
      >
        <h2 id={titleId} className={dialogStyles.title}>
          Switch workspace
        </h2>

        {failure ? (
          <div className={styles.failure}>
            <p className={styles.note}>
              Could not open <span className={styles.path}>{failure.target}</span>. This workspace runs again.
            </p>
            <ErrorNotice error={failure.error} />
          </div>
        ) : null}

        {recent.length > 0 ? (
          <div className={dialogStyles.field}>
            <span className={dialogStyles.label} id={`${titleId}-recent`}>
              Recent
            </span>
            <ul className={styles.recent} aria-labelledby={`${titleId}-recent`}>
              {recent.map((workspace) => (
                <li key={workspace.path}>
                  <button
                    type="button"
                    className={styles.workspace}
                    title={workspace.path}
                    aria-pressed={path === workspace.path}
                    disabled={switching}
                    onClick={() => setPath(workspace.path)}
                  >
                    {workspace.path_display}
                  </button>
                </li>
              ))}
            </ul>
          </div>
        ) : null}
        {listError ? <ErrorNotice error={listError} /> : null}

        <Field label="Folder" hint="Each workspace keeps its own agents, projects and settings. A new folder starts empty.">
          {(control) => (
            <div className={styles.folder}>
              <input
                {...control}
                ref={pathInput}
                className={`${dialogStyles.input} ${dialogStyles.mono}`}
                type="text"
                spellCheck={false}
                autoComplete="off"
                placeholder="D:\Cortex\client-a"
                value={path}
                disabled={switching}
                onChange={(event) => setPath(event.target.value)}
              />
              <Button onClick={browse} disabled={switching}>
                Browse…
              </Button>
            </div>
          )}
        </Field>

        {workspaces && !workspaces.remembered ? (
          <p className={styles.note}>CORTEX_DATA_DIR is set: the next start opens that folder again.</p>
        ) : null}
        {running > 0 ? (
          <p className={styles.attention} role="status">
            {running === 1 ? "1 running agent stops" : `${running} running agents stop`}. They stay in this
            workspace.
          </p>
        ) : null}
        {error ? <ErrorNotice error={error} /> : null}

        <div className={dialogStyles.buttons}>
          <Button onClick={close} disabled={switching}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" disabled={switching || path.trim() === ""}>
            {switching ? "Switching…" : running > 0 ? "Stop agents and switch" : "Switch"}
          </Button>
        </div>
      </form>
    </div>,
    document.body,
  );
}
