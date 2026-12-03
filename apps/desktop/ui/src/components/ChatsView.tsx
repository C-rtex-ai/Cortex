import { Fragment, useEffect, useMemo, useRef, useState } from "react";

import { isReplying } from "../agentActions";
import type { AgentDto, GroupPostDto, VoiceClipDto } from "../api/types";
import { agentTone, splitBlocks } from "../chatPresentation";
import { referenceKey, useReferenceFinder, type ReferenceChoice } from "../chatReferences";
import { expandSkillCalls, slashCommands } from "../skillCommands";
import { useAgents } from "../state/AgentsProvider";
import { useConversations } from "../state/ConversationsProvider";
import { useGroup } from "../state/GroupProvider";
import { useSkills } from "../state/SkillsProvider";
import { useTasks } from "../state/TasksProvider";
import { hostedTask } from "../taskView";
import { recall, remember } from "../windowMemory";
import { CHATS_INTRO_KEY, markSeen, seen } from "../whatsNew";
import { ActivityIndicator } from "./ActivityIndicator";
import { AgentConsole } from "./AgentConsole";
import { AgentConversation } from "./AgentConversation";
import { AgentAvatar, GroupAvatar } from "./Avatar";
import { Button } from "./Button";
import { Composer } from "./Composer";
import { ConsoleTasks } from "./ConsoleTasks";
import { ErrorNotice } from "./ErrorNotice";
import { Markdown } from "./Markdown";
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

  const openDirect = (agentId: string) => {
    selectAgent(agentId);
    setChat("direct");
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
        <GroupChat onOpenTasks={onOpenTasks} />
      ) : (
        <section className={styles.direct} aria-label={`Chat with ${direct.display_name}`}>
          <AgentConsole onOpenTasks={onOpenTasks} />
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

function Post({ post, agents, first }: { post: GroupPostDto; agents: AgentDto[]; first: boolean }) {
  const mine = post.author_kind === "user";
  const author = agents.find((agent) => agent.agent_id === post.author_agent_id);
  // The orchestrator coordinates: its posts read apart from the workers' (WIT-58).
  const orchestrator = author?.role === "orchestrator";
  const tone = post.author_agent_id ? agentTone(post.author_agent_id) : undefined;
  const names = post.mentions
    .map((id) => agents.find((agent) => agent.agent_id === id)?.display_name)
    .filter((name): name is string => name !== undefined);
  return (
    <li
      className={`${styles.row} ${mine ? styles.mineRow : ""} ${first ? styles.firstOfRun : ""}`}
      aria-label={`${post.author_name}${post.to_name ? ` to ${post.to_name}` : ""}`}
    >
      {mine ? null : (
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
        <time className={styles.time} dateTime={post.at}>
          {time(post.at)}
        </time>
      </div>
    </li>
  );
}

/** What changed in Chats, said once (WIT-48): shown until the person dismisses it. */
function ChatsIntro() {
  const [open, setOpen] = useState(() => !seen(CHATS_INTRO_KEY));
  if (!open) return null;
  return (
    <section className={styles.intro} aria-label="New in Chats">
      <div className={styles.introHead}>
        <h3 className={styles.introTitle}>New: Chats</h3>
        <Button
          size="sm"
          onClick={() => {
            markSeen(CHATS_INTRO_KEY);
            setOpen(false);
          }}
        >
          Got it
        </Button>
      </div>
      <ul className={styles.introList}>
        <li>
          <strong>Main group</strong>: every running agent sees each post and answers when it has to; <code>@Name</code>{" "}
          asks one directly. Agents talk to each other here too.
        </li>
        <li>
          <strong>Direct chats</strong>: one per agent, in the list on the left.
        </li>
        <li>
          <strong><code>@</code> and <code>/</code></strong>: point at an agent, task or file; run a skill.
        </li>
        <li>
          <strong>Voice</strong>: dictate with the microphone. The text is cleaned up for you to review, and the clip
          plays back in the chat.
        </li>
      </ul>
    </section>
  );
}

/** The main group: its conversation, who is working now, the Objectives that run, and the field to write to it. */
function GroupChat({ onOpenTasks }: { onOpenTasks: () => void }) {
  const { posts, loaded, error, post, dismissError } = useGroup();
  const { state } = useAgents();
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

  useEffect(() => {
    // jsdom has no layout: nothing to scroll there.
    end.current?.scrollIntoView?.({ block: "end" });
  }, [posts.length]);

  const submit = async () => {
    if (sending || draft.trim() === "") return;
    const sent = draft;
    const pointed = references;
    const spoken = clip;
    setSending(true);
    // A `/skill` names the files to read, as in a direct chat.
    const ok = await post(
      expandSkillCalls(sent, commands),
      pointed.map((choice) => choice.reference),
      spoken ?? undefined,
    );
    setSending(false);
    if (ok) {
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
      <ChatsIntro />
      {posts.length === 0 ? (
        <p className={styles.empty} role="status">
          {loaded ? GROUP_EMPTY_TEXT : "Loading messages…"}
        </p>
      ) : (
        <ol className={styles.posts} aria-label="Messages" aria-live="polite">
          {posts.map((item, index) => (
            <Post key={item.sequence} post={item} agents={state.agents} first={opensRun(item, posts[index - 1])} />
          ))}
          <li ref={end} className={styles.end} aria-hidden="true" />
        </ol>
      )}
      <ConsoleTasks onOpenTasks={onOpenTasks} />
      <ActivityIndicator agents={state.agents} />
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
