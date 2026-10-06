import type { KeyboardEvent } from "react";

import { Button } from "./Button";
import styles from "./Composer.module.css";

interface ComposerProps {
  /** What the instruction is about, e.g. an Agent or the workspace. */
  context: string;
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  /** Enter (without Shift) and the Send button; the owner decides whether anything is sent. */
  onSubmit: () => void;
  inputDisabled: boolean;
  /** Why the field is disabled, when it is. */
  inputTitle?: string;
  sendDisabled: boolean;
  sendTitle?: string;
}

/** The footer of the right panel: context line, instruction field and Send (design: Orchestrator). */
export function Composer({
  context,
  label,
  placeholder,
  value,
  onChange,
  onSubmit,
  inputDisabled,
  inputTitle,
  sendDisabled,
  sendTitle,
}: ComposerProps) {
  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.key === "Enter" && !event.shiftKey && !event.nativeEvent.isComposing) {
      event.preventDefault();
      onSubmit();
    }
  };

  return (
    <div className={styles.composer}>
      <div className={styles.context}>context: {context}</div>
      <textarea
        className={styles.input}
        rows={3}
        aria-label={label}
        placeholder={placeholder}
        disabled={inputDisabled}
        title={inputTitle}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={onKeyDown}
      />
      <div className={styles.send}>
        <span className={styles.hint}>Enter to send</span>
        <Button variant="primary" disabled={sendDisabled} title={sendTitle} onClick={onSubmit}>
          Send
        </Button>
      </div>
    </div>
  );
}
