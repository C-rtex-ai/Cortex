import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, UsageDto } from "../api/types";

/** How often the cache of the usage monitor is read while every CLI has an answer. */
export const USAGE_POLL_MS = 30_000;
/** How often while a CLI has none yet or is being read: the answer arrives within seconds. */
export const USAGE_BUSY_POLL_MS = 2_000;

interface UsageApi {
  /** The monitor's last answer; `null` until the first one arrives. */
  usage: UsageDto | null;
  /** Why the last read failed; `usage` is then the previous answer, if any. */
  error: ErrorDto | null;
  /** The person asked for a new read and it has not answered yet. */
  refreshing: boolean;
  /** Reads every CLI again now. Never rejects. */
  refresh(): Promise<void>;
}

const UsageContext = createContext<UsageApi | null>(null);

/** The usage monitor, or `null` outside its provider: the topbar then shows nothing instead of failing. */
export function useOptionalUsage(): UsageApi | null {
  return useContext(UsageContext);
}

/**
 * Holds what the usage monitor of the host says (ADR 0042). The monitor keeps the cache and reads the CLIs in the
 * background; this only asks for the cache: at once when mounted and when the window comes back into view, then every
 * 30 seconds, or every 2 while a CLI has no answer yet. A hidden window asks for nothing. Reads never overlap.
 */
export function UsageProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<{ usage: UsageDto | null; error: ErrorDto | null }>({
    usage: null,
    error: null,
  });
  const [refreshing, setRefreshing] = useState(false);
  const mounted = useRef(true);
  const reading = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);

  const read = useCallback(
    async (force: boolean) => {
      // A click is never dropped because a poll is on its way.
      if (reading.current && !force) return;
      reading.current = true;
      if (force) setRefreshing(true);
      try {
        const usage = await (force ? client.refreshUsage() : client.usageSnapshot());
        if (mounted.current) setSnapshot({ usage, error: null });
      } catch (reason) {
        if (mounted.current) setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
      } finally {
        reading.current = false;
        if (mounted.current && force) setRefreshing(false);
      }
    },
    [client],
  );

  useEffect(() => {
    void read(false);
    const onVisible = () => {
      if (document.visibilityState === "visible") void read(false);
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [read]);

  // One timer per answer: each read, which replaces `snapshot`, schedules the next.
  useEffect(() => {
    const waiting =
      snapshot.usage === null || snapshot.usage.runtimes.some((r) => r.status === "checking" || r.refreshing);
    const timer = setTimeout(
      () => {
        if (document.visibilityState !== "hidden") void read(false);
      },
      waiting ? USAGE_BUSY_POLL_MS : USAGE_POLL_MS,
    );
    return () => clearTimeout(timer);
  }, [snapshot, read]);

  const refresh = useCallback(() => read(true), [read]);

  return (
    <UsageContext.Provider value={{ usage: snapshot.usage, error: snapshot.error, refreshing, refresh }}>
      {children}
    </UsageContext.Provider>
  );
}
