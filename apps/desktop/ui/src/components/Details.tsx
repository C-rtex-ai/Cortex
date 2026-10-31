import { useId, useState, type ReactNode } from "react";

import styles from "./Details.module.css";

/**
 * The technical side of a message (codes, ids, the Core's own wording): closed until the person opens it on purpose,
 * and never opened by the app. Nothing inside is rendered while it is closed.
 */
export function Details({ children }: { children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  return (
    <div className={styles.details}>
      <button
        type="button"
        className={styles.toggle}
        aria-expanded={open}
        aria-controls={open ? bodyId : undefined}
        onClick={() => setOpen((value) => !value)}
      >
        {open ? "Hide details" : "Show details"}
      </button>
      {open ? (
        <div id={bodyId} className={styles.body}>
          {children}
        </div>
      ) : null}
    </div>
  );
}

/** One labelled technical value inside <Details>. */
export function Fact({ label, children }: { label: string; children: ReactNode }) {
  return (
    <p className={styles.fact}>
      <span className={styles.label}>{label}</span>
      <span className={styles.value}>{children}</span>
    </p>
  );
}
