import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

/**
 * What a message says about: `progress` is a command still running (replaced by its outcome), `success` and `info`
 * pass by themselves, `error` stays longer because it says something the person has to act on.
 */
export type FeedbackTone = "progress" | "success" | "info" | "error";

export interface FeedbackItem {
  id: number;
  tone: FeedbackTone;
  text: string;
  /** A second line: what to do about an error. */
  detail?: string;
}

/** How long a message stays; a `progress` one stays until it is updated or dismissed. */
export const FEEDBACK_LIFETIME_MS: Record<Exclude<FeedbackTone, "progress">, number> = {
  success: 4_000,
  info: 5_000,
  error: 12_000,
};

/** The most messages shown at once: a new one pushes the oldest out, so a burst never covers the window. */
export const FEEDBACK_LIMIT = 4;

interface FeedbackApi {
  items: FeedbackItem[];
  /** Shows a message and returns its id. */
  show(item: Omit<FeedbackItem, "id">): number;
  /** Replaces what a message says, e.g. a progress note by the outcome; ignored once it is gone. */
  update(id: number, item: Omit<FeedbackItem, "id">): void;
  dismiss(id: number): void;
}

const FeedbackContext = createContext<FeedbackApi | null>(null);

export function useFeedback(): FeedbackApi {
  const api = useContext(FeedbackContext);
  if (!api) throw new Error("useFeedback must be used inside <FeedbackProvider>");
  return api;
}

export function FeedbackProvider({ children }: { children: ReactNode }) {
  const [items, setItems] = useState<FeedbackItem[]>([]);
  /** The messages, oldest first: the source of truth, published to `items` after each change. */
  const list = useRef<FeedbackItem[]>([]);
  const nextId = useRef(1);
  const timers = useRef(new Map<number, ReturnType<typeof setTimeout>>());

  const publish = useCallback(() => setItems([...list.current]), []);

  const disarm = useCallback((id: number) => {
    const timer = timers.current.get(id);
    if (timer !== undefined) clearTimeout(timer);
    timers.current.delete(id);
  }, []);

  const dismiss = useCallback(
    (id: number) => {
      disarm(id);
      list.current = list.current.filter((item) => item.id !== id);
      publish();
    },
    [disarm, publish],
  );

  const arm = useCallback(
    (id: number, tone: FeedbackTone) => {
      disarm(id);
      if (tone === "progress") return;
      timers.current.set(
        id,
        setTimeout(() => dismiss(id), FEEDBACK_LIFETIME_MS[tone]),
      );
    },
    [disarm, dismiss],
  );

  const show = useCallback(
    (item: Omit<FeedbackItem, "id">) => {
      const id = nextId.current++;
      list.current.push({ ...item, id });
      while (list.current.length > FEEDBACK_LIMIT) {
        const dropped = list.current.shift();
        if (dropped) disarm(dropped.id);
      }
      publish();
      arm(id, item.tone);
      return id;
    },
    [arm, disarm, publish],
  );

  const update = useCallback(
    (id: number, item: Omit<FeedbackItem, "id">) => {
      const index = list.current.findIndex((candidate) => candidate.id === id);
      // Gone already (dismissed, expired or pushed out): the outcome of a command nobody is waiting on any more.
      if (index < 0) return;
      list.current[index] = { ...item, id };
      publish();
      arm(id, item.tone);
    },
    [arm, publish],
  );

  useEffect(
    () => () => {
      for (const timer of timers.current.values()) clearTimeout(timer);
      timers.current.clear();
    },
    [],
  );

  const api = useMemo<FeedbackApi>(() => ({ items, show, update, dismiss }), [items, show, update, dismiss]);
  return <FeedbackContext.Provider value={api}>{children}</FeedbackContext.Provider>;
}
