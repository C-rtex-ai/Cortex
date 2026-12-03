import { useEffect, useMemo, useRef, useState } from "react";

import { REPLYING_NOTE, TERMINAL_QUESTION_NOTE, agentActions, isReplying } from "../agentActions";
import type { AgentDto, VoiceClipDto } from "../api/types";
import { useReferenceFinder, type ReferenceChoice } from "../chatReferences";
import { buildFeed, isProcess, type FeedStatus } from "../feed";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { useSettings } from "../state/SettingsProvider";
import { useSkills } from "../state/SkillsProvider";
import { isProducingOutput, useAgentOutput } from "../state/useAgentOutput";
import { expandSkillCalls, slashCommands } from "../skillCommands";
import { shortId } from "./AgentCard";
import { AgentControls, BUSY_REASON } from "./AgentControls";
import { AgentAvatar } from "./Avatar";
import { Button } from "./Button";
import { Composer } from "./Composer";
import { ConsoleTasks } from "./ConsoleTasks";
import { ErrorNotice } from "./ErrorNotice";
import { Feed, type FeedChat } from "./Feed";
import { correctionText, EditingBar } from "./MessageKit";
import { StateIndicator } from "./StateIndicator";
import { WorkingHint } from "./WorkingHint";
import styles from "./AgentConsole.module.css";

/** What the console says in place of the output and the instruction field of a terminal-mode Agent. */
export const TERMINAL_MODE_NOTE =
  "This agent runs in terminal mode: its output is the terminal in its card. Instructions sent here are typed into it.";

/** Why a `BUSY` Agent takes no instruction: it hosts a Task, and only cancelling the Task frees it (ADR 0011). */
export const TASK_RUNNING_NOTE = "This agent is running a task. Cancel the task to send instructions.";

/** Why the instruction field is off while no Agent is selected. */
const NO_AGENT_NOTE = "Select an agent first";

/** Unsent instructions by Agent id. */
type Drafts = Record<string, string>;

/** The most state changes kept in the feed. */
const STATE_CHANGES_KEPT = 50;
const NO_CHANGES: FeedStatus[] = [];

/**
 * The state changes of the Agent seen while its console is open. The Core reports the current state only, so what
 * happened before the console opened is not known and not shown.
 */
function useStateChanges(agent: AgentDto | null): FeedStatus[] {
  const agentId = agent?.agent_id ?? null;
  const current = agent?.state ?? null;
  const [changes, setChanges] = useState<{ agentId: string; rows: FeedStatus[] }>({ agentId: "", rows: [] });
  const last = useRef<{ agentId: string; state: string } | null>(null);

  useEffect(() => {
    const before = last.current;
    last.current = agentId !== null && current !== null ? { agentId, state: current } : null;
    if (agentId === null || current === null || before?.agentId !== agentId || before.state === current) return;
    setChanges((held) => {
      const rows = held.agentId === agentId ? held.rows : [];
      const row = { key: `state-${rows.length}`, at: new Date().toISOString(), state: current };
      return { agentId, rows: [...rows, row].slice(-STATE_CHANGES_KEPT) };
    });
  }, [agentId, current]);

  return changes.agentId === agentId ? changes.rows : NO_CHANGES;
}

/**
 * The right panel: the feed of the selected Agent, the Objectives that run with their decisions, and the instruction
 * field of the Agent. A new task is made on the Tasks screen, which the "New task" button opens.
 */
export function AgentConsole({
  onOpenTasks,
  seed,
}: {
  onOpenTasks: () => void;
  /** A quote "Reply privately" in the group puts in this Agent's field (WIT-61). */
  seed?: { agentId: string; text: string; id: number } | null;
}) {
  const { state, sendInstruction, dismissCommandError } = useAgents();
  const { approvals } = useSettings();
  const { skills, refresh: refreshSkills } = useSkills();
  const [drafts, setDrafts] = useState<Drafts>({});
  // The message an edit replaces, by Agent, while its text is in the field.
  const [editing, setEditing] = useState<Record<string, string>>({});
  const seeded = useRef(0);
  useEffect(() => {
    if (!seed || seed.id === seeded.current) return;
    seeded.current = seed.id;
    setDrafts((held) => ({ ...held, [seed.agentId]: seed.text + (held[seed.agentId] ?? "") }));
  }, [seed]);
  // The files and tasks each Agent's instruction points at, kept like its draft.
  const [references, setReferences] = useState<Record<string, ReferenceChoice[]>>({});
  // The clip each Agent's instruction was dictated from (WIT-48), kept like its draft.
  const [clips, setClips] = useState<Record<string, VoiceClipDto | null>>({});
  const findReferences = useReferenceFinder();
  const agent = state.agents.find((candidate) => candidate.agent_id === state.selectedId) ?? null;
  // A terminal-mode Agent has no structured output to read: its terminal is in its card.
  useAgentOutput(agent?.interaction === "terminal" ? null : agent);
  const changes = useStateChanges(agent);

  const id = agent?.agent_id ?? null;
  const lines = id === null ? undefined : state.output[id]?.lines;
  const items = useMemo(
    () =>
      buildFeed(lines ?? [], {
        statuses: changes,
        approvals: (approvals ?? []).filter((approval) => approval.agent_id === id && approval.state === "pending"),
      }),
    [lines, changes, approvals, id],
  );

  const said = useMemo(() => items.filter((item) => !isProcess(item)), [items]);
  const terminalMode = agent?.interaction === "terminal";
  const commands = useMemo(
    () =>
      slashCommands(skills?.skills ?? [], (skill) =>
        skill.origin.kind === "global"
          ? "global"
          : (state.projects.find((project) => project.project_id === skill.origin.project_id)?.name ?? "project"),
      ),
    [skills, state.projects],
  );
  // The terminal asks the user something first: typed text would answer it (QA-001).
  const question = agent && terminalMode && agent.terminal_prompt ? TERMINAL_QUESTION_NOTE[agent.terminal_prompt] : null;
  const canSend = agent !== null && agentActions(agent.state).canSend && question === null;
  const replying = agent !== null && isReplying(agent, state.work[agent.agent_id] ?? agent.work);
  const busy = id !== null && (state.pending[id] ?? []).length > 0;
  const draft = id === null ? "" : (drafts[id] ?? "");
  // While a reply runs a second instruction would only queue unseen (QUAL-002); the draft stays.
  const canSubmit = canSend && !busy && !replying && draft.trim() !== "";
  const commandError = agent ? state.commandError[agent.agent_id] : undefined;
  const persistedFailure =
    agent &&
    (agent.state === "FAILED" || agent.state === "CRASHED") &&
    agent.last_failure &&
    agent.last_failure.code !== commandError?.code
      ? agent.last_failure
      : null;

  const submit = async () => {
    if (!agent || !canSubmit) return;
    const sent = draft;
    const corrects = editing[agent.agent_id] !== undefined;
    // A terminal-mode Agent types `/skill` into its own TUI; a structured one is told which files to read. An edit goes
    // out as the correction of the person's previous message.
    const text = corrects ? correctionText(sent) : terminalMode ? sent : expandSkillCalls(sent, commands);
    // A terminal has no way to take them: its field offers no `#`.
    const pointed = terminalMode ? [] : (references[agent.agent_id] ?? []);
    const spoken = terminalMode ? null : (clips[agent.agent_id] ?? null);
    if (
      await sendInstruction(
        agent.agent_id,
        text,
        terminalMode,
        pointed.map((choice) => choice.reference),
        spoken ?? undefined,
      )
    ) {
      if (corrects) setEditing(({ [agent.agent_id]: _done, ...rest }) => rest);
      // Keep whatever was typed while the Core was answering.
      setDrafts((held) => (held[agent.agent_id] === sent ? { ...held, [agent.agent_id]: "" } : held));
      setReferences((held) => (held[agent.agent_id] === pointed ? { ...held, [agent.agent_id]: [] } : held));
      setClips((held) => (held[agent.agent_id] === spoken ? { ...held, [agent.agent_id]: null } : held));
    }
  };
  const sendTitle =
    agent?.state === "BUSY"
      ? TASK_RUNNING_NOTE
      : question
        ? question
        : !canSend
          ? "Start the agent to send instructions"
          : busy
            ? BUSY_REASON
            : replying
              ? REPLYING_NOTE
              : draft.trim() === ""
                ? "Type an instruction first"
                : undefined;

  const chat = useMemo<FeedChat | undefined>(
    () =>
      agent && !terminalMode
        ? {
            alive: canSend,
            working: replying || agent.state === "BUSY",
            onReply: (quoted) => setDrafts((held) => ({ ...held, [agent.agent_id]: quoted + (held[agent.agent_id] ?? "") })),
            onEdit: canSend
              ? (text) => {
                  setEditing((held) => ({ ...held, [agent.agent_id]: text }));
                  setDrafts((held) => ({ ...held, [agent.agent_id]: text }));
                }
              : undefined,
          }
        : undefined,
    [agent, terminalMode, canSend, replying],
  );

  const composer = agent
    ? {
        context: `${agent.display_name} (${shortId(agent.agent_id)})`,
        label: `Instruction for ${agent.display_name}`,
        placeholder: canSend
          ? terminalMode
            ? `Type into ${agent.display_name}'s terminal`
            : `Send an instruction to ${agent.display_name}`
          : agent.state === "BUSY"
            ? TASK_RUNNING_NOTE
            : question
              ? "Answer the question in the terminal first"
              : "Start the agent to send instructions",
        onSubmit: () => void submit(),
        inputDisabled: !canSend,
        sendDisabled: !canSubmit,
        sendTitle,
        commands,
        // Its identity never changes: the field reads the skills once per `/` typed, not once per render.
        onCommandsOpen: refreshSkills,
        ...(terminalMode
          ? {}
          : {
              references: references[agent.agent_id] ?? [],
              onReferencesChange: (picked: ReferenceChoice[]) =>
                setReferences((held) => ({ ...held, [agent.agent_id]: picked })),
              findReferences,
              voice: {
                clip: clips[agent.agent_id] ?? null,
                onClipChange: (clip: VoiceClipDto | null) => setClips((held) => ({ ...held, [agent.agent_id]: clip })),
                agents: state.agents.map((candidate) => candidate.display_name),
              },
            }),
      }
    : {
        context: "workspace",
        label: "Instruction",
        placeholder: "Select an agent to send an instruction",
        onSubmit: () => {},
        inputDisabled: true,
        inputTitle: NO_AGENT_NOTE,
        sendDisabled: true,
        sendTitle: NO_AGENT_NOTE,
      };

  return (
    <div className={styles.console}>
      {agent ? (
        <>
          <div className={styles.head}>
            <AgentAvatar agent={agent} size={22} />
            <h2 className={styles.name} title={agent.display_name}>
              {agent.display_name}
            </h2>
            <span className={styles.state}>
              <StateIndicator state={agent.state} label />
              {replying || agent.state === "BUSY" ? (
                <span className={styles.replying}>
                  <WorkingHint agent={agent} />
                </span>
              ) : null}
            </span>
          </div>
          <div className={styles.actions}>
            <span className={styles.meta}>
              {runtimeLabel(agent.runtime_id, state.runtimes)} ·{" "}
              {state.projects.find((candidate) => candidate.project_id === agent.project_id)?.name ?? "—"}
            </span>
            <AgentControls agent={agent} primaryStart />
          </div>
        </>
      ) : null}
      {commandError || persistedFailure ? (
        <div className={styles.notices}>
          {agent && commandError ? (
            <ErrorNotice error={commandError} onDismiss={() => dismissCommandError(agent.agent_id)} />
          ) : null}
          {persistedFailure ? <ErrorNotice error={persistedFailure} /> : null}
        </div>
      ) : null}
      {question ? (
        <p className={styles.question} role="status">
          {question}
        </p>
      ) : null}
      {agent === null ? (
        <p className={styles.placeholder}>Select an agent.</p>
      ) : (
        <>
          {terminalMode ? (
            <p className={items.length === 0 ? styles.terminalNote : styles.terminalLine}>{TERMINAL_MODE_NOTE}</p>
          ) : null}
          {!terminalMode || items.length > 0 ? (
            <Feed
              key={agent.agent_id}
              // The chat shows what is said; the commands and thinking show on `working…`.
              items={said}
              agentId={agent.agent_id}
              chat={chat}
              dropped={state.output[agent.agent_id]?.dropped ?? 0}
              emptyText={isProducingOutput(agent.state) ? "No output yet." : "Start the agent to see its output."}
            />
          ) : null}
        </>
      )}
      <ConsoleTasks onOpenTasks={onOpenTasks} />
      {agent && editing[agent.agent_id] !== undefined ? (
        <EditingBar
          text={editing[agent.agent_id]}
          onCancel={() => {
            setEditing(({ [agent.agent_id]: _done, ...rest }) => rest);
            setDrafts((held) => ({ ...held, [agent.agent_id]: "" }));
          }}
        />
      ) : null}
      <Composer
        // One field per agent: a recording never carries over to another agent's instruction.
        key={id ?? ""}
        {...composer}
        destination={
          <div className={styles.newTask}>
            <Button size="sm" title="Open the Tasks screen to create a task" onClick={onOpenTasks}>
              New task
            </Button>
          </div>
        }
        value={draft}
        onChange={(value) => {
          if (id !== null) setDrafts((held) => ({ ...held, [id]: value }));
        }}
      />
    </div>
  );
}
