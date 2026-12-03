import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { AgentMessageDto, AgentPairDto, ErrorDto } from "../api/types";

/** The facts that may add to or change a conversation between two agents. */
const MESSAGE_EVENTS = new Set(["message.sent", "message.acked", "message.expired"]);

interface ConversationsApi {
  /** Every pair of agents that wrote to each other, the latest first. */
  pairs: AgentPairDto[];
  /** The two agents whose conversation is open, or `null`. */
  open: [string, string] | null;
  /** What they wrote to each other, oldest first; `null` while it is read. */
  messages: AgentMessageDto[] | null;
  error: ErrorDto | null;
  /** Opens the conversation of `a` and `b` (in either order). */
  show(a: string, b: string): void;
  close(): void;
}

const ConversationsContext = createContext<ConversationsApi | null>(null);

export function useConversations(): ConversationsApi {
  const api = useContext(ConversationsContext);
  if (!api) throw new Error("useConversations must be used inside <ConversationsProvider>");
  return api;
}

const samePair = (pair: [string, string] | null, a: string, b: string) =>
  pair !== null && ((pair[0] === a && pair[1] === b) || (pair[0] === b && pair[1] === a));

/**
 * The private conversations between agents (WIT-58): the pairs that wrote to each other and the one the person opened,
 * kept current by the bus's facts. Nothing is read until the Chats page asks for a conversation, apart from the list.
 */
export function ConversationsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [pairs, setPairs] = useState<AgentPairDto[]>([]);
  const [open, setOpen] = useState<[string, string] | null>(null);
  const [messages, setMessages] = useState<AgentMessageDto[] | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const current = useRef<[string, string] | null>(null);
  const removedAgentIds = useRef(new Set<string>());
  current.current = open;

  const loadPairs = useCallback(async () => {
    try {
      const listed = await client.listAgentConversations();
      setPairs(listed.filter((pair) => pair.agent_ids.every((agentId) => !removedAgentIds.current.has(agentId))));
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  }, [client]);

  const loadConversation = useCallback(
    async (pair: [string, string]) => {
      try {
        const read = await client.readAgentConversation(pair[0], pair[1]);
        // A conversation closed or changed meanwhile keeps its own messages.
        if (samePair(current.current, pair[0], pair[1])) {
          setMessages(read);
          setError(null);
        }
      } catch (reason) {
        setError(toErrorDto(reason));
      }
    },
    [client],
  );

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void loadPairs();
    client
      .onEvent((event) => {
        if (event.event_type === "agent.removed") {
          const agentId = event.payload.agent_id;
          if (typeof agentId !== "string") return;
          removedAgentIds.current.add(agentId);
          setPairs((currentPairs) => currentPairs.filter((pair) => !pair.agent_ids.includes(agentId)));
          if (current.current?.includes(agentId)) {
            current.current = null;
            setOpen(null);
            setMessages(null);
            setError(null);
          }
          return;
        }
        if (!MESSAGE_EVENTS.has(event.event_type)) return;
        void loadPairs();
        const pair = current.current;
        if (pair) void loadConversation(pair);
      })
      .then(
        (cancel) => {
          if (disposed) cancel();
          else unlisten = cancel;
        },
        () => {},
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, loadPairs, loadConversation]);

  const show = useCallback(
    (a: string, b: string) => {
      const pair: [string, string] = [a, b];
      current.current = pair;
      setOpen(pair);
      setMessages(null);
      void loadConversation(pair);
    },
    [loadConversation],
  );

  const close = useCallback(() => {
    current.current = null;
    setOpen(null);
    setMessages(null);
  }, []);

  const api = useMemo<ConversationsApi>(
    () => ({ pairs, open, messages, error, show, close }),
    [pairs, open, messages, error, show, close],
  );
  return <ConversationsContext.Provider value={api}>{children}</ConversationsContext.Provider>;
}
