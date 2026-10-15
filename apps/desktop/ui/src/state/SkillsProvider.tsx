import { createContext, useCallback, useContext, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, SkillDto, SkillsDto } from "../api/types";

interface SkillsApi {
  /** The Core's last answer; `null` until the first one arrives. Its `effective` is that of `agentId`, once read. */
  skills: SkillsDto | null;
  /** Why the last read failed; the answer above is then the previous one, if any. */
  error: ErrorDto | null;
  /** The Agent whose effective set is read along with the skills; `null` while none is chosen. */
  agentId: string | null;
  /** Lists the skills now (the Core scans the folders on each call); resolves when that read is done. Its identity never changes. */
  refresh(): Promise<void>;
  /** Chooses the Agent whose effective set is shown (`null` for none) and reads again. */
  selectAgent(agentId: string | null): Promise<void>;
  /** Enabling approves the content listed for `skill`. Lists again afterwards (also when it fails) and rejects with an `ErrorDto`. */
  setEnabled(skill: SkillDto, enabled: boolean): Promise<void>;
}

const SkillsContext = createContext<SkillsApi | null>(null);

export function useSkills(): SkillsApi {
  const api = useContext(SkillsContext);
  if (!api) throw new Error("useSkills must be used inside <SkillsProvider>");
  return api;
}

interface Snapshot {
  skills: SkillsDto | null;
  error: ErrorDto | null;
}

/**
 * Holds what the Core says about skills. The Core announces no event for them and scans the disk on every read, so
 * nothing is read until the Skills screen asks (opening it, Rescan, a change). Reads never overlap; one requested
 * meanwhile coalesces into a single further read, which uses the Agent chosen by then.
 */
export function SkillsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [snapshot, setSnapshot] = useState<Snapshot>({ skills: null, error: null });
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
          setSnapshot({ skills: await client.listSkills(chosen.current), error: null });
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

  const setEnabled = useCallback(
    async (skill: SkillDto, enabled: boolean) => {
      try {
        await client.setSkillEnabled(skill.skill_id, enabled, skill.fingerprint);
      } catch (reason) {
        throw toErrorDto(reason);
      } finally {
        void refresh();
      }
    },
    [client, refresh],
  );

  const api = useMemo<SkillsApi>(
    () => ({ ...snapshot, agentId, refresh, selectAgent, setEnabled }),
    [snapshot, agentId, refresh, selectAgent, setEnabled],
  );

  return <SkillsContext.Provider value={api}>{children}</SkillsContext.Provider>;
}
