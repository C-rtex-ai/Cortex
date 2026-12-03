import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, HooksDto } from "../api/types";

/** A hook ran: the latest runs changed. The definitions only change with a restart. */
const REFRESH_EVENTS = new Set(["hook.executed", "hook.failed"]);

interface HooksApi {
  /** The Core's last answer; `null` until the first one arrives. */
  hooks: HooksDto | null;
  /** Why the last read failed; the answer above is then the previous one, if any. */
  error: ErrorDto | null;
  /** Reads now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /** The agent CLIs' own hooks (WIT-61), read and changed in their settings files. Its identity never changes. */
  cli: Pick<CortexClient, "listCliHooks" | "setCliHookEnabled" | "removeCliHook">;
}

const HooksContext = createContext<HooksApi | null>(null);

export function useHooks(): HooksApi {
  const api = useContext(HooksContext);
  if (!api) throw new Error("useHooks must be used inside <HooksProvider>");
  return api;
}

/**
 * Holds what the Core says about hooks without polling: read once when mounted and again after every run the Core
 * announces. Reads never overlap; one requested meanwhile coalesces into a single further read.
 */
export function HooksProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<{ hooks: HooksDto | null; error: ErrorDto | null }>({
    hooks: null,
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
          setSnapshot({ hooks: await client.listHooks(), error: null });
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

  const cli = useMemo<HooksApi["cli"]>(
    () => ({
      listCliHooks: () => client.listCliHooks(),
      setCliHookEnabled: (id, enabled) => client.setCliHookEnabled(id, enabled),
      removeCliHook: (id) => client.removeCliHook(id),
    }),
    [client],
  );
  const api = useMemo<HooksApi>(() => ({ ...snapshot, refresh, cli }), [snapshot, refresh, cli]);
  return <HooksContext.Provider value={api}>{children}</HooksContext.Provider>;
}
