import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";

import type { AgentDto } from "../api/types";
import {
  matchAgents,
  mentions,
  referenceKey,
  sameReference,
  triggerToken,
  withoutMention,
  type ReferenceChoice,
  type Trigger,
} from "../chatReferences";
import type { DictationVocabulary } from "../dictation";
import { matchCommands, type SlashCommand } from "../skillCommands";
import type { DictationPhase } from "../state/useDictation";
import { AgentAvatar } from "./Avatar";
import { Button } from "./Button";
import { Dictation, type VoiceInput } from "./Dictation";
import { VoicePlayer } from "./VoicePlayer";
import styles from "./Composer.module.css";

type MentionableAgent = Pick<AgentDto, "agent_id" | "display_name" | "runtime_id">;

interface ComposerProps {
  /** What the instruction is about, e.g. an Agent or the workspace. */
  context: string;
  /** Drawn between the context and the field. */
  destination?: ReactNode;
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
  /** Enter (without Shift) and the Send button; the owner decides whether anything is sent. */
  onSubmit: () => void;
  inputDisabled: boolean;
  /** Why the field is disabled, when it is. */
  inputTitle?: string;
  sendDisabled: boolean;
  sendTitle?: string;
  /** The skills a `/` offers. Without any the field has no menu. */
  commands?: SlashCommand[];
  /** The menu opened: the owner may read the skills again. */
  onCommandsOpen?: () => void;
  /** The agents an `@` offers first; the ones the text mentions show as chips. */
  agents?: MentionableAgent[];
  /** The tasks and files picked with `@`, shown as chips; the owner sends them with the message. */
  references?: ReferenceChoice[];
  onReferencesChange?: (references: ReferenceChoice[]) => void;
  /** The tasks and files an `@query` offers after the agents. Without it nor `agents` the field has no `@` menu. */
  findReferences?: (query: string) => Promise<ReferenceChoice[]>;
  /** Dictation (WIT-48): the microphone, and the voice clip the message carries. Without it the field has no voice. */
  voice?: VoiceInput;
}

/** One line of a menu of the field. */
interface MenuItem {
  key: string;
  name: string;
  origin: string;
  description: string;
  picture?: ReactNode;
  pick: () => void;
}

const MENU_LABELS: Record<Trigger, string> = { "/": "Skills", "@": "Mentions" };
/** How long typing pauses before an `@` searches the files. */
const SEARCH_DELAY_MS = 120;

/**
 * The footer of the right panel: context line, instruction field and Send. The field suggests what the owner offers
 * as it is typed: `/` skills, and on `@` the agents (kept as `@Name` in the text, which the Core reads), then tasks
 * and files (taken out of the text and kept as chips the owner sends along).
 */
export function Composer({
  context,
  destination,
  label,
  placeholder,
  value,
  onChange,
  onSubmit,
  inputDisabled,
  inputTitle,
  sendDisabled,
  sendTitle,
  commands,
  onCommandsOpen,
  agents,
  references = [],
  onReferencesChange,
  findReferences,
  voice,
}: ComposerProps) {
  const listId = useId();
  // A recording or its transcription is under way: nothing is sent until its text is in the field.
  const [dictating, setDictating] = useState(false);
  const onDictationPhase = useCallback((phase: DictationPhase) => setDictating(phase !== "idle"), []);
  // A field that loses its voice (a terminal agent) has no dictation left to wait for.
  const hasVoice = voice !== undefined;
  useEffect(() => {
    if (!hasVoice) setDictating(false);
  }, [hasVoice]);
  const input = useRef<HTMLTextAreaElement>(null);
  const [cursor, setCursor] = useState(0);
  const [active, setActive] = useState(0);
  // Escape closes the menu until the next keystroke.
  const [dismissed, setDismissed] = useState(false);
  // What the last `@` search for tasks and files found, for its query.
  const [found, setFound] = useState<{ query: string; choices: ReferenceChoice[] } | null>(null);

  const triggers: Trigger[] = [];
  const pointing = findReferences !== undefined && onReferencesChange !== undefined;
  if (commands) triggers.push("/");
  if (agents || pointing) triggers.push("@");
  const token = !inputDisabled && !dismissed ? triggerToken(value, cursor, triggers) : null;

  const replaceToken = (insert: string) => {
    if (!token) return;
    const text = `${value.slice(0, token.start)}${insert}${value.slice(cursor)}`;
    const caret = token.start + insert.length;
    onChange(text);
    setCursor(caret);
    setActive(0);
    requestAnimationFrame(() => {
      // Typing went on before this frame: the caret is where that left it.
      const field = input.current;
      if (!field || field.value !== text) return;
      field.focus();
      field.setSelectionRange(caret, caret);
    });
  };

  let items: MenuItem[] = [];
  if (token?.trigger === "/" && commands) {
    items = matchCommands(commands, token.query).map((command) => ({
      key: command.name,
      name: `/${command.name}`,
      origin: command.origin,
      description: command.description,
      pick: () => replaceToken(`/${command.name} `),
    }));
  } else if (token?.trigger === "@") {
    items = matchAgents(agents ?? [], token.query).map((agent) => ({
      key: agent.agent_id,
      name: `@${agent.display_name}`,
      origin: "agent",
      description: agent.runtime_id,
      picture: <AgentAvatar agent={agent} size={16} />,
      pick: () => replaceToken(`@${agent.display_name} `),
    }));
    const choices = found?.query === token.query ? found.choices : [];
    items = items.concat(choices.map((choice) => ({
      key: referenceKey(choice.reference),
      name: choice.label,
      origin: choice.reference.kind,
      description: choice.detail,
      pick: () => {
        if (!references.some((held) => sameReference(held.reference, choice.reference))) {
          onReferencesChange?.([...references, choice]);
        }
        replaceToken("");
      },
    })));
  }
  const open = token !== null && items.length > 0;
  const current = Math.min(active, Math.max(items.length - 1, 0));

  // A `/` is being typed: the owner reads the skills now, so the menu has them by the next keystroke.
  const typing = token?.trigger === "/";
  useEffect(() => {
    if (typing) onCommandsOpen?.();
  }, [typing, onCommandsOpen]);

  // An `@` is being typed: tasks and files are searched once typing pauses; a late answer for an older query is dropped.
  const searching = token?.trigger === "@" && pointing ? token.query : null;
  useEffect(() => {
    if (searching === null || !findReferences) return;
    let live = true;
    const timer = setTimeout(() => {
      void findReferences(searching).then((choices) => {
        if (live) setFound({ query: searching, choices });
      });
    }, SEARCH_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [searching, findReferences]);

  useEffect(() => {
    if (open) document.getElementById(`${listId}-${current}`)?.scrollIntoView?.({ block: "nearest" });
  }, [open, current, listId]);

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (open) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : items.length - 1;
        setActive((current + step) % items.length);
        return;
      }
      if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
        event.preventDefault();
        items[current].pick();
        return;
      }
      if (event.key === "Escape") {
        event.preventDefault();
        setDismissed(true);
        return;
      }
    }
    if (event.key === "Enter" && !event.shiftKey) {
      event.preventDefault();
      if (!dictating) onSubmit();
    }
  };

  // The agents the text mentions, as the Core will find them, then the files and tasks picked.
  const mentioned = (agents ?? []).filter((agent) => mentions(value, agent.display_name));
  const hints = [triggers.includes("@") ? "@ agent, task or file" : null, commands ? "/ skill" : null]
    .filter((hint): hint is string => hint !== null)
    .join(" · ");
  // What dictation keeps as Cortex spells it: the agents, the skills and what the message points at.
  const vocabulary: DictationVocabulary = {
    agents: [...new Set([...(agents ?? []).map((agent) => agent.display_name), ...(voice?.agents ?? [])])],
    terms: [...(commands ?? []).map((command) => `/${command.name}`), ...references.map((choice) => choice.label)],
  };
  const hint = (
    <span className={styles.hint} title={hints ? `Type ${hints}` : undefined}>
      Enter to send
    </span>
  );

  return (
    <div className={styles.composer}>
      <div className={styles.context}>context: {context}</div>
      {destination}
      <div className={styles.field}>
        {open ? (
          <div id={listId} role="listbox" aria-label={MENU_LABELS[token.trigger]} className={styles.menu}>
            {items.map((item, index) => (
              <div
                key={item.key}
                id={`${listId}-${index}`}
                role="option"
                aria-selected={index === current}
                className={`${styles.option} ${index === current ? styles.activeOption : ""}`}
                title={item.description || undefined}
                onMouseDown={(event) => {
                  // Keeps the focus in the field.
                  event.preventDefault();
                  item.pick();
                }}
                onMouseEnter={() => setActive(index)}
              >
                <span className={styles.optionName}>
                  {item.picture}
                  {item.name}
                </span>
                <span className={styles.optionOrigin}>{item.origin}</span>
                <span className={styles.optionDescription}>{item.description}</span>
              </div>
            ))}
          </div>
        ) : null}
        {mentioned.length > 0 || references.length > 0 || voice?.clip ? (
          <ul className={styles.chips} aria-label="Mentions and references">
            {voice?.clip ? (
              <li className={`${styles.chip} ${styles.voiceChip}`}>
                <VoicePlayer clip={voice.clip} />
                <button
                  type="button"
                  className={styles.chipRemove}
                  aria-label="Remove voice clip"
                  onClick={() => voice.onClipChange(null)}
                >
                  ×
                </button>
              </li>
            ) : null}
            {mentioned.map((agent) => (
              <li key={agent.agent_id} className={`${styles.chip} ${styles.agentChip}`}>
                <AgentAvatar agent={agent} size={14} />
                <span className={styles.chipLabel}>@{agent.display_name}</span>
                <button
                  type="button"
                  className={styles.chipRemove}
                  aria-label={`Remove mention of ${agent.display_name}`}
                  onClick={() => onChange(withoutMention(value, agent.display_name))}
                >
                  ×
                </button>
              </li>
            ))}
            {references.map((choice) => (
              <li key={referenceKey(choice.reference)} className={styles.chip} title={choice.detail}>
                <span className={styles.chipKind}>{choice.reference.kind}</span>
                <span className={styles.chipLabel}>{choice.label}</span>
                <button
                  type="button"
                  className={styles.chipRemove}
                  aria-label={`Remove ${choice.label}`}
                  onClick={() =>
                    onReferencesChange?.(references.filter((held) => !sameReference(held.reference, choice.reference)))
                  }
                >
                  ×
                </button>
              </li>
            ))}
          </ul>
        ) : null}
        <textarea
          ref={input}
          className={styles.input}
          rows={3}
          aria-label={label}
          aria-controls={open ? listId : undefined}
          aria-activedescendant={open ? `${listId}-${current}` : undefined}
          placeholder={placeholder}
          disabled={inputDisabled}
          title={inputTitle}
          value={value}
          onChange={(event) => {
            setDismissed(false);
            setActive(0);
            setCursor(event.target.selectionStart);
            onChange(event.target.value);
          }}
          onSelect={(event) => setCursor(event.currentTarget.selectionStart)}
          onKeyDown={onKeyDown}
        />
      </div>
      <div className={styles.send}>
        {voice ? (
          <Dictation
            voice={voice}
            vocabulary={vocabulary}
            value={value}
            onChange={onChange}
            disabled={inputDisabled}
            onPhaseChange={onDictationPhase}
            hint={hint}
          />
        ) : (
          hint
        )}
        <Button
          variant="primary"
          disabled={sendDisabled || dictating}
          title={dictating ? "Wait for the dictation to finish" : sendTitle}
          onClick={onSubmit}
        >
          Send
        </Button>
      </div>
    </div>
  );
}
