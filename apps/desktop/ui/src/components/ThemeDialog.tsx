import { useId, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { THEMES, applyTheme, storedTheme, type ThemeId } from "../theme";
import { trapFocus, useModalFocus } from "./AddAgentDialog";
import addStyles from "./AddAgentDialog.module.css";
import { Button } from "./Button";
import styles from "./ThemeDialog.module.css";

/**
 * An abstract Cortex window drawn with the tokens of `theme` (its `data-theme` scopes them): a sidebar, a header,
 * agent cards with their status, and the side panel. No screenshot: it is the real palette on light blocks.
 */
export function ThemePreview({ theme }: { theme: ThemeId }) {
  return (
    <span className={styles.preview} data-theme={theme} aria-hidden="true">
      <span className={styles.sidebar}>
        <span className={styles.brand} />
        <span className={`${styles.nav} ${styles.navOn}`} />
        <span className={styles.nav} />
        <span className={styles.nav} />
        <span className={styles.nav} />
      </span>
      <span className={styles.main}>
        <span className={styles.header}>
          <span className={styles.heading} />
          <span className={styles.action} />
        </span>
        <span className={styles.agents}>
          {["ok", "ok", "busy", "fail"].map((status, index) => (
            <span key={index} className={styles.agent}>
              <span className={styles.status} data-status={status} />
              <span className={styles.line} />
              <span className={`${styles.line} ${styles.short}`} />
            </span>
          ))}
        </span>
      </span>
      <span className={styles.panel}>
        <span className={styles.line} />
        <span className={`${styles.line} ${styles.short}`} />
        <span className={styles.input} />
      </span>
    </span>
  );
}

/**
 * The theme picker: a card per theme, each with a preview drawn in its own tokens. A click applies the theme to the
 * whole window at once and keeps it; the dialog stays open to try others. Escape, Close or a click outside closes it.
 */
export function ThemeDialog({ onClose }: { onClose: () => void }) {
  const [active, setActive] = useState<ThemeId>(storedTheme);
  const titleId = useId();
  const current = useRef<HTMLButtonElement>(null);
  useModalFocus(current, false, onClose);

  const choose = (id: ThemeId) => {
    applyTheme(id);
    setActive(id);
  };

  return createPortal(
    <div
      className={addStyles.backdrop}
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className={addStyles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={`${addStyles.dialog} ${styles.dialog}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        noValidate
        onSubmit={(event) => event.preventDefault()}
        onKeyDown={trapFocus}
      >
        <div className={styles.head}>
          <h2 id={titleId} className={addStyles.title}>
            Theme
          </h2>
          <Button onClick={onClose}>Close</Button>
        </div>
        <ul className={styles.grid} aria-label="Themes">
          {THEMES.map((theme) => (
            <li key={theme.id}>
              <button
                ref={theme.id === active ? current : undefined}
                type="button"
                className={styles.card}
                aria-pressed={theme.id === active}
                onClick={() => choose(theme.id)}
              >
                <ThemePreview theme={theme.id} />
                <span className={styles.name}>{theme.name}</span>
              </button>
            </li>
          ))}
        </ul>
      </form>
    </div>,
    document.body,
  );
}
