import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, ProcessDto } from "../api/types";

/**
 * What can change the list: a process that starts or ends, and an Agent that
 * changes state (its Session, and so its process, comes and goes with it).
 */
const REFRESH_EVENTS = new Set([
  "process.started",
  "process.exited",
  "process.crashed",
  "process.killed",
  "agent.state_changed",
]);

interface ProcessesApi {
  /** The Core's last answer; `null` until the first one arrives. */
  processes: ProcessDto[] | null;
  /** Why the last read failed; the list above is then the previous answer, if any. */
  error: ErrorDto | null;
  /** Reads the list now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
}

const ProcessesContext = createContext<ProcessesApi | null>(null);

export function useProcesses(): ProcessesApi {
  const api = useContext(ProcessesContext);
  if (!api) throw new Error("useProcesses must be used inside <ProcessesProvider>");
  return api;
}

/**
 * Keeps the Core's process list current without polling: it is read once when
 * mounted and again after every event that can change it. Reads never overlap;
 * one requested meanwhile coalesces into a single further read.
 */
export function ProcessesProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<{ processes: ProcessDto[] | null; error: ErrorDto | null }>({
    processes: null,
    error: null,
  });
  const reading = useRef<{ again: boolean } | null>(null);

  const refresh = useCallback(async () => {
    if (reading.current) {
      reading.current.again = true;
      return;
    }
    const read = { again: false };
    reading.current = read;
    try {
      do {
        read.again = false;
        try {
          setSnapshot({ processes: await client.listProcesses(), error: null });
        } catch (reason) {
          setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        }
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [client]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void refresh();
    client
      .onEvent((event) => {
        if (REFRESH_EVENTS.has(event.event_type)) void refresh();
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else unlisten = cancel;
        },
        (reason) => {
          if (!disposed) setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, refresh]);

  const api = useMemo<ProcessesApi>(() => ({ ...snapshot, refresh }), [snapshot, refresh]);

  return <ProcessesContext.Provider value={api}>{children}</ProcessesContext.Provider>;
}
