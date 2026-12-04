import { useEffect, useId, useRef, useState } from "react";

import type { AgentDto, AgentMessageDto } from "../api/types";
import { agentTone, splitBlocks } from "../chatPresentation";
import { useAgents } from "../state/AgentsProvider";
import { useConversations } from "../state/ConversationsProvider";
import { useTasks } from "../state/TasksProvider";
import { ActivityIndicator } from "./ActivityIndicator";
import { AgentAvatar } from "./Avatar";
import { ErrorNotice } from "./ErrorNotice";
import { Markdown } from "./Markdown";
import { CopyButton, messageHost, Receipt } from "./MessageKit";
import styles from "./AgentConversation.module.css";

const STATE_LABEL: Record<AgentMessageDto["state"], string> = {
  PENDING: "not read yet",
  ACKED: "read",
  EXPIRED: "expired unread",
};

function time(at: string): string {
  return new Date(at).toLocaleString([], { hour: "2-digit", minute: "2-digit", day: "2-digit", month: "short" });
}

/** A name for an agent id, also for an agent removed since. */
function nameOf(agents: AgentDto[], agentId: string): string {
  return agents.find((agent) => agent.agent_id === agentId)?.display_name ?? `removed agent ${agentId.slice(0, 8)}`;
}

/**
 * The private conversation between two agents (WIT-58): who wrote to whom, oldest first, each answer in readable
 * blocks, kept current as the bus delivers. The person reads it without opening the logs; nothing here writes.
 */
export function AgentConversation() {
  const { state } = useAgents();
  const { objectives } = useTasks();
  const { open, messages, error, show } = useConversations();
  const firstId = useId();
  const secondId = useId();
  const end = useRef<HTMLLIElement>(null);
  const [first, setFirst] = useState(open?.[0] ?? state.agents[0]?.agent_id ?? "");
  const [second, setSecond] = useState(open?.[1] ?? state.agents[1]?.agent_id ?? "");

  useEffect(() => {
    if (open) {
      setFirst(open[0]);
      setSecond(open[1]);
    }
  }, [open]);

  useEffect(() => {
    // jsdom has no layout: nothing to scroll there.
    end.current?.scrollIntoView?.({ block: "end" });
  }, [messages?.length]);

  const pick = (a: string, b: string) => {
    setFirst(a);
    setSecond(b);
    if (a !== "" && b !== "" && a !== b) show(a, b);
  };

  const left = open?.[0];
  const pair = open ? state.agents.filter((agent) => open.includes(agent.agent_id)) : [];
  const taskTitle = (taskId: string | null) => {
    if (!taskId) return null;
    for (const objective of objectives ?? []) {
      const task = objective.tasks.find((candidate) => candidate.task_id === taskId);
      if (task) return task.title;
    }
    return null;
  };

  return (
    <section
      className={styles.conversation}
      aria-label={open ? `Conversation between ${nameOf(state.agents, open[0])} and ${nameOf(state.agents, open[1])}` : "Conversation between agents"}
    >
      <div className={styles.head}>
        <label htmlFor={firstId} className={styles.label}>
          Between
        </label>
        <select id={firstId} className={styles.select} value={first} onChange={(event) => pick(event.target.value, second)}>
          {state.agents.map((agent) => (
            <option key={agent.agent_id} value={agent.agent_id}>
              {agent.display_name}
            </option>
          ))}
        </select>
        <label htmlFor={secondId} className={styles.label}>
          and
        </label>
        <select id={secondId} className={styles.select} value={second} onChange={(event) => pick(first, event.target.value)}>
          {state.agents.map((agent) => (
            <option key={agent.agent_id} value={agent.agent_id} disabled={agent.agent_id === first}>
              {agent.display_name}
            </option>
          ))}
        </select>
        {open && messages ? (
          <span className={styles.meta}>
            {messages.length} {messages.length === 1 ? "message" : "messages"}
          </span>
        ) : null}
      </div>
      {error ? (
        <div className={styles.notices}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      {!open ? (
        <p className={styles.empty}>Pick two agents to read what they wrote to each other.</p>
      ) : messages === null ? (
        <p className={styles.empty} role="status">
          Loading the conversation…
        </p>
      ) : messages.length === 0 ? (
        <p className={styles.empty} role="status">
          These two agents have not written to each other yet.
        </p>
      ) : (
        <ol className={styles.messages} aria-label="Messages between agents" aria-live="polite">
          {messages.map((message) => {
            const author = state.agents.find((agent) => agent.agent_id === message.from_agent_id);
            const fromName = nameOf(state.agents, message.from_agent_id);
            const toName = nameOf(state.agents, message.to_agent_id);
            const onLeft = message.from_agent_id === left;
            const task = taskTitle(message.task_id);
            return (
              <li
                key={message.message_id}
                className={`${styles.row} ${messageHost} ${onLeft ? "" : styles.right}`}
                aria-label={`${fromName} to ${toName}`}
              >
                <span className={styles.face}>
                  <AgentAvatar agent={author ?? { display_name: fromName, runtime_id: "" }} size={28} />
                </span>
                <div
                  className={`${styles.bubble} ${author?.role === "orchestrator" ? styles.orchestrator : ""}`}
                  style={{ ["--agent-tone" as string]: agentTone(message.from_agent_id) }}
                >
                  <div className={styles.from}>
                    <span className={styles.author}>{fromName}</span>
                    <span className={styles.to}>→ {toName}</span>
                    {author?.role === "orchestrator" ? <span className={styles.badge}>orchestrator</span> : null}
                    {message.topic !== "chat" ? <span className={styles.badge}>{message.topic}</span> : null}
                    {message.kind !== "status" ? <span className={styles.badge}>{message.kind}</span> : null}
                  </div>
                  {task ? <div className={styles.task}>Task: {task}</div> : null}
                  {splitBlocks(message.body).map((block, index) => (
                    <div key={index} className={styles.block}>
                      <Markdown text={block} />
                    </div>
                  ))}
                  <div className={styles.foot}>
                    <time dateTime={message.sent_at}>{time(message.sent_at)}</time>
                    {message.state === "EXPIRED" ? (
                      <span>{STATE_LABEL.EXPIRED}</span>
                    ) : (
                      <Receipt state={message.state === "ACKED" ? "read" : "delivered"} />
                    )}
                  </div>
                </div>
                <CopyButton text={message.body} />
              </li>
            );
          })}
          <li ref={end} className={styles.end} aria-hidden="true" />
        </ol>
      )}
      <ActivityIndicator agents={pair} />
    </section>
  );
}
