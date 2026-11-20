import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { CortexEventDto, ErrorDto } from "../api/types";

/** How many events the window keeps. Older ones are dropped; the log on disk keeps everything (Diagnostics). */
export const EVENT_LIMIT = 200;

/**
 * An event as the Events page shows it. Only the type, the instant, the correlation id and the ids of the agent and the
 * task are kept: the payload is not stored, so nothing it carries (text of a task, a summary of a command) ends up here.
 */
export interface RecordedEvent {
  /** Order of arrival in this window; a stable key. */
  seq: number;
  type: string;
  timestamp: string;
  correlationId: string;
  agentId: string | null;
  taskId: string | null;
}

interface EventsApi {
  /** Newest first, at most `EVENT_LIMIT`. Only what arrived while this window was open. */
  events: RecordedEvent[];
  /** Why the window cannot hear the Core's events; the list above then stops growing. */
  error: ErrorDto | null;
  /** Empties the list of this window. Nothing in the Core changes. */
  clear(): void;
}

const EventsContext = createContext<EventsApi | null>(null);

export function useEvents(): EventsApi {
  const api = useContext(EventsContext);
  if (!api) throw new Error("useEvents must be used inside <EventsProvider>");
  return api;
}

function optionalId(value: unknown): string | null {
  return typeof value === "string" && value !== "" ? value : null;
}

/**
 * Keeps the latest events the Core forwards to the window (the same stream the other providers read), from the moment
 * the window opens. Nothing is read from the Core and nothing is persisted: a reload of the window starts empty.
 */
export function EventsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [events, setEvents] = useState<RecordedEvent[]>([]);
  const [error, setError] = useState<ErrorDto | null>(null);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    let seq = 0;
    client
      .onEvent((event: CortexEventDto) => {
        seq += 1;
        const recorded: RecordedEvent = {
          seq,
          type: event.event_type,
          timestamp: event.timestamp,
          correlationId: event.correlation_id,
          agentId: optionalId(event.payload.agent_id),
          taskId: optionalId(event.payload.task_id),
        };
        setEvents((held) => [recorded, ...held].slice(0, EVENT_LIMIT));
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else unlisten = cancel;
        },
        (reason) => {
          if (!disposed) setError(toErrorDto(reason));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client]);

  const clear = useCallback(() => setEvents([]), []);
  const api = useMemo<EventsApi>(() => ({ events, error, clear }), [events, error, clear]);
  return <EventsContext.Provider value={api}>{children}</EventsContext.Provider>;
}
