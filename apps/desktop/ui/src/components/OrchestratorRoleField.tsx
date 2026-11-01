import { useId } from "react";

import styles from "./AddAgentDialog.module.css";

/**
 * The orchestrator option of the Add and Edit dialogs (ADR 0035). An orchestrator coordinates other agents and has no
 * tool to read, change or run anything in the project, so it needs a runtime that can keep it to that
 * (`orchestrator_role`) and the structured mode; the option is off, with the reason, where it cannot be had.
 */
export function OrchestratorRoleField({
  checked,
  onChange,
  capable,
  runtimeName,
  disabled = false,
}: {
  /** What the person chose; it counts only where the runtime `capable` of it. */
  checked: boolean;
  onChange: (checked: boolean) => void;
  capable: boolean;
  runtimeName: string;
  disabled?: boolean;
}) {
  const hintId = useId();
  return (
    <div className={styles.field}>
      <label className={styles.check}>
        <input
          type="checkbox"
          checked={checked && capable}
          disabled={!capable || disabled}
          aria-describedby={hintId}
          onChange={(event) => onChange(event.target.checked)}
        />
        <span>Set orchestrator role</span>
      </label>
      <p id={hintId} className={styles.hint}>
        {capable
          ? "Coordinates other agents: it creates and configures them and exchanges messages, but has no tool to read, change or run anything in the project. Structured mode only."
          : `${runtimeName} cannot host an orchestrator.`}
      </p>
    </div>
  );
}
