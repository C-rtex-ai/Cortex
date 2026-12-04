import { useEffect, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./Loader.module.css";
import { WindowControls } from "./WindowControls";

/** Shortest time the splash stays up, so a fast start does not flash. */
const MIN_VISIBLE_MS = 450;

/** The startup errors the host can recover from by moving a file aside, and the button that does it. */
const RESET_LABELS: Partial<Record<string, string>> = {
  "config.invalid": "Reset configuration",
  "storage.corrupt_record": "Move the damaged file aside",
};

export type LoaderState =
  | { kind: "loading"; note?: string }
  | { kind: "ready" }
  | { kind: "failed"; error: ErrorDto };

/**
 * `onReset` is offered when `config.json` kept the Core from starting (QA-010): the Core keeps the file as
 * `config.json.invalid` and starts with default values.
 */
export function Loader({ state, onReset }: { state: LoaderState; onReset?: () => Promise<void> }) {
  const [started, setStarted] = useState(false);
  const [minElapsed, setMinElapsed] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [resetError, setResetError] = useState<ErrorDto | null>(null);

  useEffect(() => {
    // The bar starts one tick after mount so its width transition runs.
    const start = setTimeout(() => setStarted(true), 30);
    const min = setTimeout(() => setMinElapsed(true), MIN_VISIBLE_MS);
    return () => {
      clearTimeout(start);
      clearTimeout(min);
    };
  }, []);

  const hidden = state.kind === "ready" && minElapsed;
  const barClass = state.kind === "ready" ? styles.barReady : started ? styles.barLoading : styles.bar;
  // A damaged record is moved aside like the settings file (QA B-06); the host picks which by the error.
  const resetLabel = state.kind === "failed" ? RESET_LABELS[state.error.code] : undefined;
  const resettable = resetLabel !== undefined && onReset !== undefined;

  const reset = async () => {
    if (!onReset) return;
    setResetting(true);
    setResetError(null);
    try {
      await onReset();
    } catch (reason) {
      setResetError(toErrorDto(reason));
    } finally {
      setResetting(false);
    }
  };

  return (
    <div className={`${styles.overlay} ${hidden ? styles.hidden : ""}`} aria-hidden={hidden}>
      {/* The splash covers the headers: its own title bar keeps the window movable and closable. */}
      <div className={styles.titleBar} data-tauri-drag-region="deep">
        <WindowControls />
      </div>
      <img className={styles.logo} src={logoUrl} alt="Cortex" />
      {state.kind === "failed" ? (
        <div className={styles.failure}>
          <h2 className={styles.failureTitle}>Cortex Core could not start</h2>
          <ErrorNotice error={state.error} />
          {resettable ? (
            <Button variant="primary" disabled={resetting} onClick={() => void reset()}>
              {resetting ? "Resetting…" : resetLabel}
            </Button>
          ) : null}
          {resetError ? <ErrorNotice error={resetError} /> : null}
        </div>
      ) : (
        <>
          <div className={styles.track}>
            <div className={`${styles.barBase} ${barClass}`} />
          </div>
          {state.kind === "loading" && state.note ? <p className={styles.note}>{state.note}</p> : null}
        </>
      )}
    </div>
  );
}
