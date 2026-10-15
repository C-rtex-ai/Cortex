import { useEffect, useState } from "react";

import type { ErrorDto } from "../api/types";
import logoUrl from "../assets/logo.png";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./Loader.module.css";
import { WindowControls } from "./WindowControls";

/** Shortest time the splash stays up, so a fast start does not flash. */
const MIN_VISIBLE_MS = 450;

export type LoaderState =
  | { kind: "loading"; note?: string }
  | { kind: "ready" }
  | { kind: "failed"; error: ErrorDto };

export function Loader({ state }: { state: LoaderState }) {
  const [started, setStarted] = useState(false);
  const [minElapsed, setMinElapsed] = useState(false);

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
