import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { SpeechStatusDto } from "../api/types";

/** How often the window reads the install of Whisper while it runs. */
const INSTALL_POLL_MS = 1000;

export interface VoiceApi {
  client: CortexClient;
  /** How dictation works now; `null` until first read. */
  status: SpeechStatusDto | null;
  refreshStatus(): Promise<SpeechStatusDto | null>;
  /** Starts installing local Whisper; `status` follows it. */
  installWhisper(): Promise<void>;
  /** A URL the window plays clip `id` from, read once per clip. */
  clipUrl(id: string): Promise<string>;
}

const VoiceContext = createContext<VoiceApi | null>(null);

export function useVoice(): VoiceApi {
  const api = useContext(VoiceContext);
  if (!api) throw new Error("useVoice must be used inside VoiceProvider");
  return api;
}

/** Voice messages (WIT-48): the speech engine's status, the install of Whisper, and the clips the chats play. */
export function VoiceProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [status, setStatus] = useState<SpeechStatusDto | null>(null);
  const urls = useRef(new Map<string, Promise<string>>());

  const refreshStatus = useCallback(async () => {
    try {
      const read = await client.speechStatus();
      setStatus(read);
      return read;
    } catch {
      return null;
    }
  }, [client]);

  useEffect(() => {
    void refreshStatus();
  }, [refreshStatus]);

  const installing = status?.installing ?? false;
  useEffect(() => {
    if (!installing) return;
    const timer = setInterval(() => void refreshStatus(), INSTALL_POLL_MS);
    return () => clearInterval(timer);
  }, [installing, refreshStatus]);

  const installWhisper = useCallback(async () => {
    try {
      await client.installWhisper();
    } finally {
      await refreshStatus();
    }
  }, [client, refreshStatus]);

  const clipUrl = useCallback(
    (id: string) => {
      let url = urls.current.get(id);
      if (!url) {
        url = client.readVoiceClip(id).then((bytes) => URL.createObjectURL(new Blob([bytes], { type: "audio/webm" })));
        // A failed read is tried again on the next play.
        url.catch(() => urls.current.delete(id));
        urls.current.set(id, url);
      }
      return url.catch((reason: unknown) => {
        throw toErrorDto(reason);
      });
    },
    [client],
  );

  useEffect(() => {
    const kept = urls.current;
    return () => {
      for (const url of kept.values()) void url.then((address) => URL.revokeObjectURL(address), () => undefined);
      kept.clear();
    };
  }, []);

  const api = useMemo<VoiceApi>(
    () => ({ client, status, refreshStatus, installWhisper, clipUrl }),
    [client, status, refreshStatus, installWhisper, clipUrl],
  );
  return <VoiceContext.Provider value={api}>{children}</VoiceContext.Provider>;
}
