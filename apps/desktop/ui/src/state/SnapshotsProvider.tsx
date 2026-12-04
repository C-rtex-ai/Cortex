import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, RestoredProjectDto, SnapshotDto } from "../api/types";

interface SnapshotsApi {
  /** The latest snapshot of each project that has one, newest first; `null` until the first read. */
  snapshots: SnapshotDto[] | null;
  /** Why the last read failed. */
  error: ErrorDto | null;
  /** Reads them now. Its identity never changes. */
  refresh(): Promise<void>;
  /** Puts every project back as its snapshot had it (the state it had is snapshotted first). Rejects with the Core's error. */
  restore(): Promise<RestoredProjectDto[]>;
}

const SnapshotsContext = createContext<SnapshotsApi | null>(null);

export function useSnapshots(): SnapshotsApi {
  const api = useContext(SnapshotsContext);
  if (!api) throw new Error("useSnapshots must be used inside <SnapshotsProvider>");
  return api;
}

/** Holds what the Core says about snapshots (ADR 0043). Nothing is read until the restore dialog asks. */
export function SnapshotsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshots, setSnapshots] = useState<SnapshotDto[] | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);

  const refresh = useCallback(async () => {
    try {
      setSnapshots(await client.listSnapshots());
      setError(null);
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  }, [client]);

  const restore = useCallback(async () => {
    try {
      return await client.restoreSnapshots();
    } finally {
      // The restore leaves a snapshot of the state it replaced: the next press undoes it.
      await refresh();
    }
  }, [client, refresh]);

  const api = useMemo<SnapshotsApi>(
    () => ({ snapshots, error, refresh, restore }),
    [snapshots, error, refresh, restore],
  );
  return <SnapshotsContext.Provider value={api}>{children}</SnapshotsContext.Provider>;
}
