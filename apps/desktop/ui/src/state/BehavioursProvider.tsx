import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { BehavioursDto, ErrorDto } from "../api/types";

interface BehavioursApi {
  /** The Core's last answer; `null` until the first one arrives. Its `effective` is that of `agentId`, once read. */
  behaviours: BehavioursDto | null;
  /** Why the last read failed; the answer above is then the previous one, if any. */
  error: ErrorDto | null;
  /** The Agent whose effective values are read along with the behaviours; `null` while none is chosen. */
  agentId: string | null;
  /** Reads now; resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /** Chooses the Agent whose effective values are shown (`null` for none) and reads again. */
  selectAgent(agentId: string | null): Promise<void>;
  /** Turns a behaviour on or off; rejects with the Core's error. */
  setEnabled(name: string, enabled: boolean): Promise<void>;
  /** Adds or replaces a behaviour; rejects with `behavior.invalid` and the problem. */
  save(entry: Record<string, unknown>): Promise<void>;
  remove(name: string): Promise<void>;
}

const BehavioursContext = createContext<BehavioursApi | null>(null);

export function useBehaviours(): BehavioursApi {
  const api = useContext(BehavioursContext);
  if (!api) throw new Error("useBehaviours must be used inside <BehavioursProvider>");
  return api;
}

/**
 * Holds what the Core says about behaviours. They change only with a restart and the Core announces nothing, so
 * nothing is read until the Behaviours screen asks (opening it, Refresh, another Agent). Reads never overlap; one
 * requested meanwhile coalesces into a single further read, which uses the Agent chosen by then.
 */
export function BehavioursProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<{ behaviours: BehavioursDto | null; error: ErrorDto | null }>({
    behaviours: null,
    error: null,
  });
  const [agentId, setAgentId] = useState<string | null>(null);
  const chosen = useRef<string | null>(null);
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
          setSnapshot({ behaviours: await client.listBehaviours(chosen.current), error: null });
        } catch (reason) {
          setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        }
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [client]);

  const selectAgent = useCallback(
    (next: string | null) => {
      chosen.current = next;
      setAgentId(next);
      return refresh();
    },
    [refresh],
  );

  // An edit answers with the whole list as it now stands.
  const edit = useCallback(async (change: Promise<BehavioursDto>) => {
    const behaviours = await change;
    setSnapshot({ behaviours, error: null });
  }, []);
  const setEnabled = useCallback(
    (name: string, enabled: boolean) => edit(client.setBehaviourEnabled(name, enabled)),
    [client, edit],
  );
  const save = useCallback((entry: Record<string, unknown>) => edit(client.saveBehaviour(entry)), [client, edit]);
  const remove = useCallback((name: string) => edit(client.removeBehaviour(name)), [client, edit]);

  const api = useMemo<BehavioursApi>(
    () => ({ ...snapshot, agentId, refresh, selectAgent, setEnabled, save, remove }),
    [snapshot, agentId, refresh, selectAgent, setEnabled, save, remove],
  );
  return <BehavioursContext.Provider value={api}>{children}</BehavioursContext.Provider>;
}
