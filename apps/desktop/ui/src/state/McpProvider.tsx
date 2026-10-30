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
import type { ConnectedClientDto, ErrorDto, PendingAuthorizationDto } from "../api/types";

/** What can change the requests or the clients (docs/adr/0009-mcp-acesso-remoto-oauth.md). */
const REFRESH_EVENTS = new Set(["mcp.authorization_requested", "mcp.authorization_decided", "mcp.client_revoked"]);

interface McpApi {
  /** The Core's last answer; `null` until the first one arrives. */
  pending: PendingAuthorizationDto[] | null;
  /** The Core's last answer; `null` until the first one arrives. */
  clients: ConnectedClientDto[] | null;
  /** Why the last read failed; the lists above are then the previous answers, if any. */
  error: ErrorDto | null;
  /** Reads both lists now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /**
   * Approves (with the code of the browser page) or denies a request, then refreshes (also when it fails, since a
   * request that is gone must leave the list). A wrong code rejects with `oauth.code_mismatch` and the request stays.
   */
  decide(requestId: string, approve: boolean, userCode?: string): Promise<void>;
  /** Takes a client's access away, then refreshes (also when it fails). */
  revoke(clientId: string): Promise<void>;
  /** The client, for the user token's calls (SEC-002), which no event announces. */
  client: CortexClient;
}

const McpContext = createContext<McpApi | null>(null);

export function useMcp(): McpApi {
  const api = useContext(McpContext);
  if (!api) throw new Error("useMcp must be used inside <McpProvider>");
  return api;
}

interface Snapshot {
  pending: PendingAuthorizationDto[] | null;
  clients: ConnectedClientDto[] | null;
  error: ErrorDto | null;
}

/**
 * Keeps the pending authorization requests and the connected clients current
 * without polling: both are read once when mounted and again after every
 * `mcp.*` event. It lives above the screens because the sidebar shows the
 * pending count from any of them. Reads never overlap; one requested meanwhile
 * coalesces into a single further read.
 */
export function McpProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<Snapshot>({ pending: null, clients: null, error: null });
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
        const [pending, clients] = await Promise.allSettled([
          client.listPendingAuthorizations(),
          client.listMcpClients(),
        ]);
        setSnapshot((held) => ({
          pending: pending.status === "fulfilled" ? pending.value : held.pending,
          clients: clients.status === "fulfilled" ? clients.value : held.clients,
          error:
            pending.status === "rejected"
              ? toErrorDto(pending.reason)
              : clients.status === "rejected"
                ? toErrorDto(clients.reason)
                : null,
        }));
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

  const decide = useCallback(
    async (requestId: string, approve: boolean, userCode?: string) => {
      try {
        await client.decideAuthorization(requestId, approve, userCode);
        // Decided: the row goes now, without waiting for the read below.
        setSnapshot((held) => ({
          ...held,
          pending: held.pending && held.pending.filter((request) => request.request_id !== requestId),
        }));
      } finally {
        void refresh();
      }
    },
    [client, refresh],
  );

  const revoke = useCallback(
    async (clientId: string) => {
      try {
        await client.revokeMcpClient(clientId);
        setSnapshot((held) => ({
          ...held,
          clients: held.clients && held.clients.filter((connected) => connected.client_id !== clientId),
        }));
      } finally {
        void refresh();
      }
    },
    [client, refresh],
  );

  const api = useMemo<McpApi>(
    () => ({ ...snapshot, refresh, decide, revoke, client }),
    [snapshot, refresh, decide, revoke, client],
  );

  return <McpContext.Provider value={api}>{children}</McpContext.Provider>;
}
