import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { ErrorDto, FileMatchDto, GroupPostDto, ReferenceInput, VoiceClipDto } from "../api/types";

/** Posts the window keeps; the Core keeps its own history (the newest 300). */
export const GROUP_POSTS_KEPT = 300;

interface GroupApi {
  /** Oldest first: what the window read since it opened, starting with the newest posts the Core had. */
  posts: GroupPostDto[];
  /** `false` until the first read ends (well or not): an empty list before then is not an empty group. */
  loaded: boolean;
  /** Why the last read or post failed. */
  error: ErrorDto | null;
  /**
   * Posts as the person, with the files and tasks it points at and the voice clip it was dictated from; resolves
   * `false` when the Core refused it (the reason is in `error`).
   */
  post(text: string, references?: ReferenceInput[], voice?: VoiceClipDto): Promise<boolean>;
  /** The project files a message of Chats can point at (`@`), best matches first; none when the read fails. */
  searchFiles(query: string): Promise<FileMatchDto[]>;
  dismissError(): void;
}

const GroupContext = createContext<GroupApi | null>(null);

export function useGroup(): GroupApi {
  const api = useContext(GroupContext);
  if (!api) throw new Error("useGroup must be used inside <GroupProvider>");
  return api;
}

/**
 * Keeps the main group (WIT-47) live without polling: the newest posts when the window opens, then the posts after the
 * last one each time the Core says one was stored (`group.posted`). Reads never overlap; one asked meanwhile runs once
 * after it.
 */
export function GroupProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [posts, setPosts] = useState<GroupPostDto[]>([]);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [loaded, setLoaded] = useState(false);
  const last = useRef<number | undefined>(undefined);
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
          const page = await client.readGroup(last.current);
          if (page.posts.length > 0) {
            last.current = page.posts[page.posts.length - 1].sequence;
            setPosts((held) => [...held, ...page.posts].slice(-GROUP_POSTS_KEPT));
          }
          // A long gap is read page by page.
          if (page.more) read.again = true;
        } catch (reason) {
          setError(toErrorDto(reason));
        }
      } while (read.again);
    } finally {
      reading.current = null;
      setLoaded(true);
    }
  }, [client]);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    client
      .onEvent((event) => {
        if (event.event_type === "group.posted") void refresh();
      })
      .then(
        (cancel) => {
          // Under StrictMode the cleanup can run before the subscription resolves.
          if (disposed) cancel();
          else {
            unlisten = cancel;
            void refresh();
          }
        },
        (reason) => {
          if (!disposed) setError(toErrorDto(reason));
        },
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, refresh]);

  const post = useCallback(
    async (text: string, references?: ReferenceInput[], voice?: VoiceClipDto) => {
      try {
        if (voice) await client.postToGroup(text, references ?? [], voice);
        else await client.postToGroup(text, references?.length ? references : undefined);
        setError(null);
        // The event brings it too; reading now shows it even if the event is late.
        void refresh();
        return true;
      } catch (reason) {
        setError(toErrorDto(reason));
        return false;
      }
    },
    [client, refresh],
  );
  const dismissError = useCallback(() => setError(null), []);
  const searchFiles = useCallback(
    // A failed search only means no suggestions: the field stays usable.
    (query: string) => client.searchProjectFiles(query).catch(() => []),
    [client],
  );

  const api = useMemo<GroupApi>(
    () => ({ posts, loaded, error, post, searchFiles, dismissError }),
    [posts, loaded, error, post, searchFiles, dismissError],
  );
  return <GroupContext.Provider value={api}>{children}</GroupContext.Provider>;
}
