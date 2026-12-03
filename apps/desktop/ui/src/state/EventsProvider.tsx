import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { CortexEventDto, ErrorDto } from "../api/types";

/** How many events the window keeps. Older ones are dropped; the log on disk keeps everything (Diagnostics). */
export const EVENT_LIMIT = 200;

/** Longest `reason` kept; a reason is a short phrase of the Core, never a task's text. */
const REASON_MAX_CHARS = 200;

/**
 * An event as the Events page shows it. Only the type, the instant, the correlation id, the ids of the agent and the
 * task, and the few diagnostic fields below are kept: the rest of the payload is not stored, so nothing it carries
 * (text of a task or a message, a summary of a command) ends up here.
 */
export interface RecordedEvent {
  /** Order of arrival in this window; a stable key. */
  seq: number;
  type: string;
  timestamp: string;
  correlationId: string;
  agentId: string | null;
  taskId: string | null;
  /** The state it left and the state it entered (`agent.state_changed`, `task.*`). */
  from: string | null;
  to: string | null;
  /** The Core's short reason for the change. */
  reason: string | null;
  /** The stable error code: `cause_code` of a Task, `failure_code` of an Agent. */
  code: string | null;
  /** The exit code of a process. */
  exitCode: number | null;
  /** The topic of a message between agents (`message.sent`). */
  topic: string | null;
  /** The agent that wrote a message to another and the agent that reads it (`message.sent`); the Agents page draws it. */
  senderId: string | null;
  readerId: string | null;
  /** The group post a `group.posted` event stored: its correlation ties the deliveries and reads to it (WIT-61). */
  postSequence: number | null;
  /** A failed turn, classified (`agent.error_reported`, WIT-58); the runtime's own message is not kept. */
  error: RecordedError | null;
}

export interface RecordedError {
  /** `rate_limited`, `usage_limit`, `context_window`, `authentication`, `provider_unavailable`, `timeout`, ... */
  kind: string;
  httpStatus: number | null;
  providerCode: string | null;
  model: string | null;
  /** What Cortex does next: `retry`, `switch_model`, `other_runtime` or `none`. */
  recovery: string | null;
  nextModel: string | null;
}

function recordedError(payload: Record<string, unknown>): RecordedError | null {
  const kind = optionalId(payload.error_kind);
  if (!kind) return null;
  return {
    kind,
    httpStatus: typeof payload.http_status === "number" ? payload.http_status : null,
    providerCode: optionalId(payload.provider_code),
    model: optionalId(payload.model),
    recovery: optionalId(payload.recovery),
    nextModel: optionalId(payload.next_model),
  };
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
          from: optionalId(event.payload.from),
          to: optionalId(event.payload.to),
          reason: optionalId(event.payload.reason)?.slice(0, REASON_MAX_CHARS) ?? null,
          code: optionalId(event.payload.cause_code) ?? optionalId(event.payload.failure_code),
          exitCode: typeof event.payload.exit_code === "number" ? event.payload.exit_code : null,
          topic: optionalId(event.payload.topic),
          senderId:
            event.event_type === "message.sent" ? optionalId(Object(event.payload.sender).agent_id) : null,
          readerId:
            event.event_type === "message.sent" || event.event_type === "message.acked"
              ? optionalId(event.payload.reader_agent_id)
              : null,
          postSequence:
            event.event_type === "group.posted" && typeof event.payload.sequence === "number"
              ? event.payload.sequence
              : null,
          error: event.event_type === "agent.error_reported" ? recordedError(event.payload) : null,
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
