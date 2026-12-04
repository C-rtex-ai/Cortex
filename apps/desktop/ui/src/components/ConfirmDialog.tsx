import { useId, useRef, useState, type FormEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";

import { trapFocus, useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import addStyles from "./AddAgentDialog.module.css";
import styles from "./ConfirmDialog.module.css";

interface ConfirmDialogProps {
  title: string;
  children: ReactNode;
  confirmLabel: string;
  /** What the confirm button says while `onConfirm` runs. */
  busyLabel: string;
  /** Draws the confirm button as destructive; the action cannot be undone. */
  destructive?: boolean;
  /** Keeps the confirm button off, while what the question is about is not known yet or there is nothing to do. */
  confirmDisabled?: boolean;
  /** Resolves once the action is done; the dialog then closes itself through `onClose`. */
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}

/**
 * A focused question before something that cannot be undone, in the same dialog as the rest of the window: it
 * renders into `document.body` (the card's flip transform would otherwise anchor and clip it), traps the focus, and
 * Escape or Cancel answers no. Cancel has the focus when it opens, so an Enter pressed by habit does not confirm.
 * While the action runs neither button nor Escape can interrupt it.
 */
export function ConfirmDialog({
  title,
  children,
  confirmLabel,
  busyLabel,
  destructive = false,
  confirmDisabled = false,
  onConfirm,
  onClose,
}: ConfirmDialogProps) {
  const titleId = useId();
  const bodyId = useId();
  const cancel = useRef<HTMLButtonElement>(null);
  const [busy, setBusy] = useState(false);

  useModalFocus(cancel, busy, onClose);

  const confirm = async (event: FormEvent) => {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    try {
      await onConfirm();
    } finally {
      onClose();
    }
  };

  return createPortal(
    <div className={addStyles.backdrop}>
      {/* The backdrop covers the title bar: this strip keeps the window draggable. */}
      <div className={addStyles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={`${addStyles.dialog} ${styles.dialog}`}
        role="alertdialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={bodyId}
        noValidate
        onSubmit={confirm}
        onKeyDown={trapFocus}
        // The card under the dialog is in the same React tree: a click here must not select it.
        onClick={(event) => event.stopPropagation()}
      >
        <h2 id={titleId} className={addStyles.title}>
          {title}
        </h2>
        <div id={bodyId} className={styles.body}>
          {children}
        </div>
        <div className={addStyles.buttons}>
          <Button ref={cancel} onClick={onClose} disabled={busy}>
            Cancel
          </Button>
          <Button
            type="submit"
            className={destructive ? styles.destructive : undefined}
            disabled={busy || confirmDisabled}
          >
            {busy ? busyLabel : confirmLabel}
          </Button>
        </div>
      </form>
    </div>,
    document.body,
  );
}
