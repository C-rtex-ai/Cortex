import { useEffect, useRef, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, RestoredProjectDto } from "../api/types";
import { useSnapshots } from "../state/SnapshotsProvider";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./RestoreSnapshotDialog.module.css";

type Outcome = { kind: "done"; projects: RestoredProjectDto[] } | { kind: "failed"; error: ErrorDto };

const REASONS = { session: "before a session", restore: "before a restore" };

function when(iso: string): string {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? iso : date.toLocaleString();
}

/**
 * The question behind the Restore button of the sidebar (ADR 0043): every project goes back as its latest snapshot had
 * it. Restoring first snapshots the state it replaces, so pressing the button again undoes it. The answer stays in the
 * dialog: what came back, what could not.
 */
export function RestoreSnapshotDialog({ onClose }: { onClose: () => void }) {
  const { snapshots, error, refresh, restore } = useSnapshots();
  const [outcome, setOutcome] = useState<Outcome | null>(null);
  // The dialog closes itself once the action ends; here the end shows the outcome instead.
  const showingOutcome = useRef(false);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  if (outcome) {
    return (
      <ConfirmDialog
        key="outcome"
        title={outcome.kind === "done" ? "Workspace restored" : "Could not restore"}
        confirmLabel="Close"
        busyLabel="Closing…"
        onConfirm={() => {}}
        onClose={onClose}
      >
        {outcome.kind === "failed" ? (
          <ErrorNotice error={outcome.error} />
        ) : (
          <ul className={styles.list}>
            {outcome.projects.map((project) => (
              <li key={project.project_id}>
                <strong>{project.project_name}</strong>: {project.restored} restored, {project.removed} removed
                {project.failed.length > 0 ? (
                  <span className={styles.failed}>
                    {" "}
                    · could not replace {project.failed.join(", ")}
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        )}
        {outcome.kind === "done" ? <p>Press Restore again to undo this.</p> : null}
      </ConfirmDialog>
    );
  }

  const none = snapshots !== null && snapshots.length === 0;
  return (
    <ConfirmDialog
      key="ask"
      title="Restore the previous workspace?"
      confirmLabel="Restore"
      busyLabel="Restoring…"
      destructive
      confirmDisabled={snapshots === null || none}
      onConfirm={async () => {
        try {
          setOutcome({ kind: "done", projects: await restore() });
        } catch (reason) {
          setOutcome({ kind: "failed", error: toErrorDto(reason) });
        }
        showingOutcome.current = true;
      }}
      onClose={() => {
        if (showingOutcome.current) {
          showingOutcome.current = false;
          return;
        }
        onClose();
      }}
    >
      {error ? <ErrorNotice error={error} /> : null}
      {snapshots === null && !error ? <p>Looking for snapshots…</p> : null}
      {none ? <p>No snapshot yet. Cortex takes one before the first agent session of each project.</p> : null}
      {snapshots !== null && snapshots.length > 0 ? (
        <>
          <p>Each project goes back to how it was before its latest session:</p>
          <ul className={styles.list}>
            {snapshots.map((snapshot) => (
              <li key={snapshot.project_id}>
                <strong>{snapshot.project_name}</strong>
                <span className={styles.meta}>
                  {" "}
                  · {when(snapshot.taken_at)} · {REASONS[snapshot.reason]} · {snapshot.files} files
                </span>
              </li>
            ))}
          </ul>
          <p>
            Files the agents changed or deleted come back; files they created are deleted. <code>.git</code>, build
            folders and files over 100 MiB are left alone. Stop the agents first.
          </p>
        </>
      ) : null}
    </ConfirmDialog>
  );
}
