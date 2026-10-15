import { useId, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, InteractionMode } from "../api/types";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { Field, INTERACTION_HINTS, trapFocus, useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./AddAgentDialog.module.css";

/**
 * Edits the interaction mode of an Agent without a live session (ADR 0006); the
 * name and the runtime are fixed. It renders into `document.body`: the card's
 * flip transform would otherwise anchor and clip it. The Core decides whether the
 * change is allowed and its error is shown here as it is.
 */
export function EditAgentDialog({ agent, onClose }: { agent: AgentDto; onClose: () => void }) {
  const { state, updateAgent } = useAgents();
  const titleId = useId();
  const interactionSelect = useRef<HTMLSelectElement>(null);
  const [interaction, setInteraction] = useState<InteractionMode>(agent.interaction);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [saving, setSaving] = useState(false);
  const runtime = state.runtimes.find((candidate) => candidate.runtime_id === agent.runtime_id);
  const hasTerminal = runtime?.capabilities.includes("interactive_terminal") === true;
  const noTerminal = `${runtimeLabel(agent.runtime_id, state.runtimes)} has no interactive terminal.`;

  useModalFocus(interactionSelect, saving, onClose);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (saving || interaction === agent.interaction) return;
    setSaving(true);
    setError(null);
    try {
      await updateAgent(agent.agent_id, { interaction });
      onClose();
    } catch (reason) {
      setError(toErrorDto(reason));
      setSaving(false);
    }
  };

  return createPortal(
    <div className={styles.backdrop}>
      {/* The backdrop covers the title bar: this strip keeps the window draggable. */}
      <div className={styles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        onSubmit={save}
        onKeyDown={trapFocus}
      >
        <h2 id={titleId} className={styles.title}>
          Edit agent
        </h2>

        <Field label="Name">
          {(control) => (
            <input
              {...control}
              className={`${styles.input} ${styles.readonly}`}
              type="text"
              readOnly
              value={agent.display_name}
            />
          )}
        </Field>

        <Field label="Interaction" hint={INTERACTION_HINTS[interaction]}>
          {(control) => (
            <select
              {...control}
              ref={interactionSelect}
              className={styles.input}
              value={interaction}
              onChange={(event) => setInteraction(event.target.value as InteractionMode)}
            >
              <option value="structured">Structured</option>
              <option value="terminal" disabled={!hasTerminal} title={hasTerminal ? undefined : noTerminal}>
                Terminal
              </option>
            </select>
          )}
        </Field>

        {error ? <ErrorNotice error={error} /> : null}

        <div className={styles.buttons}>
          <Button onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" disabled={saving || interaction === agent.interaction}>
            {saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </form>
    </div>,
    document.body,
  );
}
