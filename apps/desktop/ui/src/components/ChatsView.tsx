import { Fragment, useEffect, useMemo, useRef, useState, type MouseEvent } from "react";

import { agentActions, isReplying } from "../agentActions";
import type { AgentDto, GroupPostDto, VoiceClipDto } from "../api/types";
import { agentTone, splitBlocks } from "../chatPresentation";
import { referenceKey, useReferenceFinder, type ReferenceChoice } from "../chatReferences";
import { expandSkillCalls, slashCommands } from "../skillCommands";
import { useAgents } from "../state/AgentsProvider";
import { useConversations } from "../state/ConversationsProvider";
import { useEvents } from "../state/EventsProvider";
import { useGroup } from "../state/GroupProvider";
import { useSkills } from "../state/SkillsProvider";
import { useTasks } from "../state/TasksProvider";
import { hostedTask } from "../taskView";
import { recall, remember } from "../windowMemory";
import { ActivityIndicator } from "./ActivityIndicator";
import { AgentConsole } from "./AgentConsole";
import { AgentConversation } from "./AgentConversation";
import { AgentAvatar, GroupAvatar } from "./Avatar";
import { Composer } from "./Composer";
import { ContextMenu, useContextMenu } from "./ContextMenu";
import { ConsoleTasks } from "./ConsoleTasks";
import { ErrorNotice } from "./ErrorNotice";
import { Markdown } from "./Markdown";
import {
  CopyButton,
  EditingBar,
  messageHost,
  messageMenu,
  quote,
  REACTION_CHOICES,
  Reactions,
  Receipt,
  correctionOf,
  correctionText,
  useReactions,
  type ReceiptState,
} from "./MessageKit";
import { StateIndicator } from "./StateIndicator";
import { VoicePlayer } from "./VoicePlayer";
import { WorkingHint } from "./WorkingHint";
import styles from "./ChatsView.module.css";

/** The chat on screen: the main group, the direct chat with the selected Agent, or two agents' conversation (WIT-58). */
type Chat = "group" | "direct" | "agents";

/** Which chat is on screen, kept across a reload of the window (QA-012). */
const CHAT_KEY = "cortex.chat";

/** Posts of one author closer than this read as one run: one picture and one name for all of them. */
const RUN_GAP_MS = 5 * 60 * 1000;

export const GROUP_EMPTY_TEXT =
  "No messages yet. Write to the group: every running agent sees it and answers only when it has to; @Name asks one directly.";

/** An Agent taking a turn now: a Task (`BUSY`) or an answer to an instruction or a post. */
function working(agent: AgentDto, work: AgentDto["work"] | undefined): boolean {
  return agent.state === "BUSY" || isReplying(agent, work);
}

/**
 * The Chats page (WIT-47): the main group the person shares with every Agent, and a direct chat with each Agent (its
 * reports and the instruction field, with the skills of `/`). Every post and every answer shows as it arrives.
 */
export function ChatsView({ onOpenTasks }: { onOpenTasks: () => void }) {
  const { state, selectAgent } = useAgents();
  const { objectives } = useTasks();
  const conversations = useConversations();
  const nameOf = (agentId: string) =>
    state.agents.find((agent) => agent.agent_id === agentId)?.display_name ?? "removed agent";
  const [chat, setChat] = useState<Chat>(() => (recall(CHAT_KEY) === "direct" ? "direct" : "group"));
  useEffect(() => remember(CHAT_KEY, chat === "direct" ? chat : null), [chat]);
  // The direct chat is the selected Agent's, so the cards and the chat agree on who it is; without one, the group.
  const direct = chat === "direct" ? state.agents.find((agent) => agent.agent_id === state.selectedId) : undefined;

  // "Reply privately" in the group opens the direct chat with the quote in its field (WIT-61).
  const [seed, setSeed] = useState<{ agentId: string; text: string; id: number } | null>(null);
  const openDirect = (agentId: string, quoted?: string) => {
    selectAgent(agentId);
    setChat("direct");
    if (quoted) setSeed((held) => ({ agentId, text: quoted, id: (held?.id ?? 0) + 1 }));
  };
  const openAgents = (pair?: [string, string]) => {
    if (pair) conversations.show(pair[0], pair[1]);
    setChat("agents");
  };
  const agentsOpen = chat === "agents";

  return (
    <div className={styles.chats}>
      <nav className={styles.list} aria-label="Chats">
        <button
          type="button"
          className={`${styles.entry} ${!direct && !agentsOpen ? styles.current : ""}`}
          aria-current={!direct && !agentsOpen ? "page" : undefined}
          aria-label={`Main group, ${state.agents.length} ${state.agents.length === 1 ? "agent" : "agents"} and you`}
          onClick={() => setChat("group")}
        >
          <GroupAvatar agents={state.agents} size={34} />
          <span className={styles.entryText}>
            <span className={styles.entryName}>Main group</span>
            <span className={styles.entryMeta}>
              {state.agents.length} {state.agents.length === 1 ? "agent" : "agents"} and you
            </span>
          </span>
        </button>
        <h2 className={styles.section}>Direct</h2>
        {state.agents.length === 0 ? <p className={styles.none}>No agents yet.</p> : null}
        {state.agents.map((agent) => {
          const selected = direct?.agent_id === agent.agent_id;
          const busy = working(agent, state.work[agent.agent_id] ?? agent.work);
          // Who works on what, at a glance: the Task the Agent hosts now.
          const task = agent.current_execution_id ? hostedTask(agent, objectives)?.task : undefined;
          return (
            <button
              key={agent.agent_id}
              type="button"
              className={`${styles.entry} ${selected ? styles.current : ""}`}
              aria-current={selected ? "page" : undefined}
              aria-label={`${agent.display_name} ${agent.state}${busy ? " working" : ""}${task ? ` on ${task.title}` : ""}`}
              onClick={() => openDirect(agent.agent_id)}
            >
              <span className={styles.picture}>
                <AgentAvatar agent={agent} size={34} />
                <span className={styles.status}>
                  <StateIndicator state={agent.state} />
                </span>
              </span>
              <span className={styles.entryText}>
                <span className={styles.entryName}>
                  <span className={styles.name}>{agent.display_name}</span>
                </span>
                <span className={styles.entryMeta}>
                  {busy ? <WorkingHint agent={agent} focusable={false} /> : agent.state.toLowerCase()}
                </span>
                {task ? (
                  <span className={styles.entryMeta} title={task.title}>
                    {task.title}
                  </span>
                ) : null}
              </span>
            </button>
          );
        })}
        <h2 className={styles.section}>Between agents</h2>
        {conversations.pairs.map((pair) => {
          const [a, b] = pair.agent_ids;
          const selected =
            agentsOpen && conversations.open !== null && conversations.open.includes(a) && conversations.open.includes(b);
          const pictured = state.agents.filter((agent) => agent.agent_id === a || agent.agent_id === b);
          return (
            <button
              key={`${a}|${b}`}
              type="button"
              className={`${styles.entry} ${selected ? styles.current : ""}`}
              aria-current={selected ? "page" : undefined}
              aria-label={`${nameOf(a)} and ${nameOf(b)}, ${pair.messages} ${pair.messages === 1 ? "message" : "messages"}`}
              onClick={() => openAgents([a, b])}
            >
              <GroupAvatar agents={pictured} size={34} />
              <span className={styles.entryText}>
                <span className={styles.entryName}>
                  <span className={styles.name}>{`${nameOf(a)} ↔ ${nameOf(b)}`}</span>
                </span>
                <span className={styles.entryMeta}>
                  {pair.messages} {pair.messages === 1 ? "message" : "messages"}
                </span>
              </span>
            </button>
          );
        })}
        {state.agents.length > 1 ? (
          <button
            type="button"
            className={`${styles.entry} ${agentsOpen && conversations.open === null ? styles.current : ""}`}
            onClick={() => openAgents()}
          >
            <span className={styles.entryText}>
              <span className={styles.entryName}>Pick two agents…</span>
              <span className={styles.entryMeta}>read what they wrote to each other</span>
            </span>
          </button>
        ) : (
          <p className={styles.none}>Two agents are needed.</p>
        )}
      </nav>
      {agentsOpen ? (
        <AgentConversation />
      ) : !direct ? (
        <GroupChat onOpenTasks={onOpenTasks} onReplyPrivately={openDirect} />
      ) : (
        <section className={styles.direct} aria-label={`Chat with ${direct.display_name}`}>
          <AgentConsole onOpenTasks={onOpenTasks} seed={seed} />
        </section>
      )}
    </div>
  );
}

/** `text` with the `@Name` of each mentioned Agent drawn as a mention. */
function withMentions(text: string, names: string[]) {
  if (names.length === 0) return text;
  const escaped = names.map((name) => name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  const parts = text.split(new RegExp(`(@(?:${escaped.join("|")}))(?![\\w-])`, "gi"));
  return parts.map((part, index) =>
    index % 2 === 1 ? (
      <strong key={index} className={styles.mention}>
        {part}
      </strong>
    ) : (
      <Fragment key={index}>{part}</Fragment>
    ),
  );
}

function time(at: string): string {
  return new Date(at).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
}

/** Whether `post` opens a new run: another author, another addressee, or a pause since `previous`. */
function opensRun(post: GroupPostDto, previous: GroupPostDto | undefined): boolean {
  return (
    !previous ||
    previous.author_kind !== post.author_kind ||
    previous.author_agent_id !== post.author_agent_id ||
    previous.to_agent_id !== post.to_agent_id ||
    Date.parse(post.at) - Date.parse(previous.at) > RUN_GAP_MS
  );
}

/** A post as the chat shows it: an edit the person sent is applied to the post it corrects. */
type ShownPost = GroupPostDto & { edited: boolean };

function Post({
  post,
  agents,
  first,
  receipt,
  reactions,
  onReact,
  onMenu,
}: {
  post: ShownPost;
  agents: AgentDto[];
  first: boolean;
  receipt: ReceiptState | null;
  reactions: string[];
  onReact: (emoji: string) => void;
  onMenu: (event: MouseEvent<HTMLElement>) => void;
}) {
  const mine = post.author_kind === "user";
  const author = agents.find((agent) => agent.agent_id === post.author_agent_id);
  // The orchestrator coordinates: its posts read apart from the workers' (WIT-58).
  const orchestrator = author?.role === "orchestrator";
  const tone = post.author_agent_id ? agentTone(post.author_agent_id) : undefined;
  const names = post.mentions
    .map((id) => agents.find((agent) => agent.agent_id === id)?.display_name)
    .filter((name): name is string => name !== undefined);
  const copy = <CopyButton text={post.text} />;
  return (
    <li
      className={`${styles.row} ${messageHost} ${mine ? styles.mineRow : ""} ${first ? styles.firstOfRun : ""}`}
      aria-label={`${post.author_name}${post.to_name ? ` to ${post.to_name}` : ""}`}
    >
      {mine ? (
        copy
      ) : (
        <span className={styles.face}>
          {first ? (
            <AgentAvatar agent={author ?? { display_name: post.author_name, runtime_id: "" }} size={30} />
          ) : null}
        </span>
      )}
      <div
        className={`${styles.post} ${mine ? styles.mine : ""} ${post.to_agent_id ? styles.directPost : ""} ${
          orchestrator ? styles.orchestratorPost : ""
        }`}
        style={tone ? { ["--agent-tone" as string]: tone } : undefined}
        onContextMenu={onMenu}
      >
        {first ? (
          <div className={styles.meta}>
            <span className={styles.author}>{mine ? "You" : post.author_name}</span>
            {orchestrator ? <span className={styles.roleBadge}>orchestrator</span> : null}
            {post.to_name ? <span className={styles.to}>→ {post.to_name} · direct</span> : null}
          </div>
        ) : null}
        {/* The person's own words stay as typed. */}
        {mine ? (
          <p className={styles.text}>{withMentions(post.text, names)}</p>
        ) : (
          // A long answer reads as a few short blocks; code, lists and tables are never cut (WIT-58).
          splitBlocks(post.text).map((block, index) => (
            <div key={index} className={styles.block}>
              <Markdown text={block} draw={(prose) => withMentions(prose, names)} />
            </div>
          ))
        )}
        {post.voice ? (
          <div className={styles.voice}>
            <VoicePlayer clip={post.voice} />
          </div>
        ) : null}
        {post.references.length > 0 ? (
          <ul className={styles.references} aria-label="References">
            {post.references.map((reference) => (
              <li
                key={referenceKey(reference)}
                className={`${styles.reference} ${reference.missing ? styles.missing : ""}`}
                title={reference.missing ? `${reference.label} (${reference.detail})` : reference.detail}
              >
                <span className={styles.referenceKind}>{reference.kind}</span>
                <span className={styles.referenceLabel}>{reference.label}</span>
                <span className={styles.referenceDetail}>{reference.detail.toLowerCase()}</span>
              </li>
            ))}
          </ul>
        ) : null}
        <Reactions list={reactions} onToggle={onReact} />
        <span className={styles.foot}>
          {post.edited ? <span className={styles.edited}>edited</span> : null}
          <time className={styles.time} dateTime={post.at}>
            {time(post.at)}
          </time>
          {receipt ? <Receipt state={receipt} /> : null}
        </span>
      </div>
      {mine ? null : copy}
    </li>
  );
}

/** The main group: its conversation, who is working now, the Objectives that run, and the field to write to it. */
function GroupChat({
  onOpenTasks,
  onReplyPrivately,
}: {
  onOpenTasks: () => void;
  onReplyPrivately: (agentId: string, quoted: string) => void;
}) {
  const { posts, loaded, error, post, dismissError } = useGroup();
  const { state } = useAgents();
  const { events } = useEvents();
  const reactions = useReactions();
  const menu = useContextMenu<ShownPost>();
  // The post an edit replaces, while its text is in the field.
  const [editing, setEditing] = useState<ShownPost | null>(null);
  const { skills, refresh: refreshSkills } = useSkills();
  const findReferences = useReferenceFinder();
  const [draft, setDraft] = useState("");
  const [references, setReferences] = useState<ReferenceChoice[]>([]);
  // The clip the message was dictated from (WIT-48).
  const [clip, setClip] = useState<VoiceClipDto | null>(null);
  const [sending, setSending] = useState(false);
  const end = useRef<HTMLLIElement>(null);
  const commands = useMemo(
    () =>
      slashCommands(skills?.skills ?? [], (skill) =>
        skill.origin.kind === "global"
          ? "global"
          : (state.projects.find((project) => project.project_id === skill.origin.project_id)?.name ?? "project"),
      ),
    [skills, state.projects],
  );
  const busy = state.agents.filter((agent) => working(agent, state.work[agent.agent_id] ?? agent.work));
  const running = state.agents.some((agent) => agentActions(agent.state).canSend);

  // The person's corrections apply to the posts they name and do not show on their own.
  const shown = useMemo<ShownPost[]>(() => {
    const edits = new Map<number, string>();
    const hidden = new Set<number>();
    for (const item of posts) {
      const fix = item.author_kind === "user" ? correctionOf(item.text) : null;
      if (fix?.sequence == null) continue;
      edits.set(fix.sequence, fix.text);
      hidden.add(item.sequence);
    }
    return posts
      .filter((item) => !hidden.has(item.sequence))
      .map((item) => {
        const text = item.author_kind === "user" ? edits.get(item.sequence) : undefined;
        return text === undefined ? { ...item, edited: false } : { ...item, text, edited: true };
      });
  }, [posts]);

  // Deliveries and reads the Core announced since the window opened, by post: they share the post's correlation.
  const tracked = useMemo(() => {
    const byCorrelation = new Map<string, number>();
    for (const event of events) {
      if (event.type === "group.posted" && event.postSequence !== null) byCorrelation.set(event.correlationId, event.postSequence);
    }
    const delivered = new Set<number>();
    const read = new Set<number>();
    for (const event of events) {
      const sequence = byCorrelation.get(event.correlationId);
      if (sequence === undefined) continue;
      if (event.type === "message.sent") delivered.add(sequence);
      if (event.type === "message.acked") read.add(sequence);
    }
    return { delivered, read };
  }, [events]);

  let lastAnswer = -1;
  shown.forEach((item, index) => {
    if (item.author_kind !== "user") lastAnswer = index;
  });
  // Older posts than the window's events read their ticks from the answers that followed them.
  const receiptOf = (item: ShownPost, index: number): ReceiptState => {
    const answered = index < lastAnswer;
    if (answered && busy.length === 0) return "executed";
    if (answered || tracked.read.has(item.sequence)) return "read";
    if (tracked.delivered.has(item.sequence) || running) return "delivered";
    return "sent";
  };

  useEffect(() => {
    // jsdom has no layout: nothing to scroll there.
    end.current?.scrollIntoView?.({ block: "end" });
  }, [posts.length]);

  const submit = async () => {
    if (sending || draft.trim() === "") return;
    const sent = draft;
    const pointed = references;
    const spoken = clip;
    const corrected = editing;
    setSending(true);
    // A `/skill` names the files to read, as in a direct chat; an edit goes out as the correction of its post.
    const ok = corrected
      ? await post(correctionText(sent, corrected.sequence), [])
      : await post(
          expandSkillCalls(sent, commands),
          pointed.map((choice) => choice.reference),
          spoken ?? undefined,
        );
    setSending(false);
    if (ok && corrected) {
      setEditing(null);
      setDraft((held) => (held === sent ? "" : held));
    } else if (ok) {
      setDraft((held) => (held === sent ? "" : held));
      setReferences((held) => (held === pointed ? [] : held));
      setClip((held) => (held === spoken ? null : held));
    }
  };

  return (
    <section className={styles.group} aria-label="Main group">
      <div className={styles.head}>
        <GroupAvatar agents={state.agents} size={24} />
        <h2 className={styles.title}>Main group</h2>
        <span className={styles.headMeta}>
          {busy.length > 0
            ? busy.map((agent, index) => (
                <Fragment key={agent.agent_id}>
                  {index > 0 ? ", " : null}
                  <WorkingHint agent={agent} label={`${agent.display_name} working…`} />
                </Fragment>
              ))
            : "Everyone sees every post"}
        </span>
      </div>
      {error ? (
        <div className={styles.notices}>
          <ErrorNotice error={error} onDismiss={dismissError} />
        </div>
      ) : null}
      {posts.length === 0 ? (
        <p className={styles.empty} role="status">
          {loaded ? GROUP_EMPTY_TEXT : "Loading messages…"}
        </p>
      ) : (
        <ol className={styles.posts} aria-label="Messages" aria-live="polite">
          {shown.map((item, index) => (
            <Post
              key={item.sequence}
              post={item}
              agents={state.agents}
              first={opensRun(item, shown[index - 1])}
              receipt={item.author_kind === "user" ? receiptOf(item, index) : null}
              reactions={reactions.of(`group:${item.sequence}`)}
              onReact={(emoji) => reactions.toggle(`group:${item.sequence}`, emoji)}
              onMenu={(event) => menu.openAt(event, item)}
            />
          ))}
          <li ref={end} className={styles.end} aria-hidden="true" />
        </ol>
      )}
      {menu.open ? (
        <ContextMenu
          key={menu.open.id}
          anchor={menu.open.at}
          label="Message"
          onClose={menu.close}
          reactions={{
            choices: REACTION_CHOICES,
            chosen: reactions.of(`group:${menu.open.target.sequence}`),
            onPick: (emoji) => reactions.toggle(`group:${menu.open?.target.sequence}`, emoji),
          }}
          items={(() => {
            const target = menu.open.target;
            const author = target.author_agent_id;
            return messageMenu({
              text: target.text,
              onReply: () => setDraft((held) => quote(target.text) + held),
              onReplyPrivately: author ? () => onReplyPrivately(author, quote(target.text)) : undefined,
              onEdit:
                target.author_kind === "user"
                  ? () => {
                      setEditing(target);
                      setDraft(target.text);
                    }
                  : undefined,
            });
          })()}
        />
      ) : null}
      <ConsoleTasks onOpenTasks={onOpenTasks} />
      <ActivityIndicator agents={state.agents} />
      {editing ? (
        <EditingBar
          text={editing.text}
          onCancel={() => {
            setEditing(null);
            setDraft("");
          }}
        />
      ) : null}
      <Composer
        context="main group"
        label="Message for the main group"
        placeholder="Message the group (@ an agent, task or file; / a skill)"
        value={draft}
        onChange={setDraft}
        onSubmit={() => void submit()}
        inputDisabled={false}
        sendDisabled={sending || draft.trim() === ""}
        sendTitle={draft.trim() === "" ? "Type a message first" : undefined}
        commands={commands}
        onCommandsOpen={refreshSkills}
        agents={state.agents}
        references={references}
        onReferencesChange={setReferences}
        findReferences={findReferences}
        voice={{ clip, onClipChange: setClip }}
      />
    </section>
  );
}
