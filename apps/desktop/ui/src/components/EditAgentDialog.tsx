import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";

import { toErrorDto } from "../api/errors";
import { ORCHESTRATOR_ROLE_CAPABILITY, type AgentDto, type ErrorDto, type InteractionMode } from "../api/types";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { Field, INTERACTION_HINTS, trapFocus, useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { OrchestratorRoleField } from "./OrchestratorRoleField";
import styles from "./AddAgentDialog.module.css";

/**
 * Edits the interaction mode and the model of an Agent without a live session (ADR 0006, QUAL-004); the name and the
 * runtime are fixed. It renders into `document.body`: the card's flip transform would otherwise anchor and clip it.
 * The Core decides whether the change is allowed and its error is shown here as it is.
 */
export function EditAgentDialog({ agent, onClose }: { agent: AgentDto; onClose: () => void }) {
  const { state, updateAgent, listRuntimeModels } = useAgents();
  const titleId = useId();
  const interactionSelect = useRef<HTMLSelectElement>(null);
  const [chosenInteraction, setInteraction] = useState<InteractionMode>(agent.interaction);
  const [orchestratorChosen, setOrchestratorChosen] = useState(agent.role === "orchestrator");
  const currentModel = agent.config.model ?? "";
  const [model, setModel] = useState(currentModel);
  /** The names the runtime offers; the current one is kept even if the list no longer has it. */
  const [models, setModels] = useState<string[] | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [saving, setSaving] = useState(false);
  const runtime = state.runtimes.find((candidate) => candidate.runtime_id === agent.runtime_id);
  const hasTerminal = runtime?.capabilities.includes("interactive_terminal") === true;
  const noTerminal = `${runtimeLabel(agent.runtime_id, state.runtimes)} has no interactive terminal.`;
  const orchestrator = orchestratorChosen && runtime?.capabilities.includes(ORCHESTRATOR_ROLE_CAPABILITY) === true;
  /** An orchestrator is always structured (ADR 0035). */
  const interaction: InteractionMode = orchestrator ? "structured" : chosenInteraction;
  const role = orchestrator ? "orchestrator" : "worker";
  const changed = interaction !== agent.interaction || model !== currentModel || role !== agent.role;
  const modelNames = [...new Set([...(models ?? []), ...(currentModel ? [currentModel] : [])])];

  useModalFocus(interactionSelect, saving, onClose);

  useEffect(() => {
    let current = true;
    listRuntimeModels(agent.runtime_id).then(
      (found) => {
        if (current) setModels(found);
      },
      () => {
        if (current) setModels([]);
      },
    );
    return () => {
      current = false;
    };
  }, [agent.runtime_id, listRuntimeModels]);

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (saving || !changed) return;
    setSaving(true);
    setError(null);
    try {
      await updateAgent(agent.agent_id, {
        interaction,
        ...(model === currentModel ? {} : { model }),
        // Only when it changes: an edit of the model alone names no role.
        ...(role === agent.role ? {} : { role }),
      });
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

        <OrchestratorRoleField
          checked={orchestratorChosen}
          onChange={setOrchestratorChosen}
          capable={runtime?.capabilities.includes(ORCHESTRATOR_ROLE_CAPABILITY) === true}
          runtimeName={runtimeLabel(agent.runtime_id, state.runtimes)}
        />

        <Field
          label="Interaction"
          hint={orchestrator ? "An orchestrator runs in the structured mode: it has no terminal." : INTERACTION_HINTS[interaction]}
        >
          {(control) => (
            <select
              {...control}
              ref={interactionSelect}
              className={styles.input}
              value={interaction}
              disabled={orchestrator}
              onChange={(event) => setInteraction(event.target.value as InteractionMode)}
            >
              <option value="structured">Structured</option>
              <option value="terminal" disabled={!hasTerminal} title={hasTerminal ? undefined : noTerminal}>
                Terminal
              </option>
            </select>
          )}
        </Field>

        <Field
          label="Model"
          hint={models === null ? "Loading the models of this runtime…" : "Used from the agent's next start."}
        >
          {(control) => (
            <select
              {...control}
              className={styles.input}
              value={model}
              disabled={models === null}
              onChange={(event) => setModel(event.target.value)}
            >
              <option value="">Default</option>
              {modelNames.map((name) => (
                <option key={name} value={name}>
                  {name}
                </option>
              ))}
            </select>
          )}
        </Field>

        {error ? <ErrorNotice error={error} /> : null}

        <div className={styles.buttons}>
          <Button onClick={onClose} disabled={saving}>
            Cancel
          </Button>
          <Button type="submit" variant="primary" disabled={saving || !changed}>
            {saving ? "Saving…" : "Save"}
          </Button>
        </div>
      </form>
    </div>,
    document.body,
  );
}
