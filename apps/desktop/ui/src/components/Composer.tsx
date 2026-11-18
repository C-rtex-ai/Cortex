import { useEffect, useId, useRef, useState } from "react";
import type { KeyboardEvent, ReactNode } from "react";

import { matchCommands, slashToken, type SlashCommand } from "../skillCommands";
import { Button } from "./Button";
import styles from "./Composer.module.css";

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
}

/** The footer of the right panel: context line, instruction field and Send. */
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
}: ComposerProps) {
  const listId = useId();
  const input = useRef<HTMLTextAreaElement>(null);
  const [cursor, setCursor] = useState(0);
  const [active, setActive] = useState(0);
  // Escape closes the menu until the next keystroke.
  const [dismissed, setDismissed] = useState(false);

  const token = commands && !inputDisabled && !dismissed ? slashToken(value, cursor) : null;
  const matches = token && commands ? matchCommands(commands, token.query) : [];
  const open = matches.length > 0;
  const current = Math.min(active, Math.max(matches.length - 1, 0));

  // A `/` is being typed: the owner reads the skills now, so the menu has them by the next keystroke.
  const typing = token !== null;
  useEffect(() => {
    if (typing) onCommandsOpen?.();
  }, [typing, onCommandsOpen]);

  useEffect(() => {
    if (open) document.getElementById(`${listId}-${current}`)?.scrollIntoView?.({ block: "nearest" });
  }, [open, current, listId]);

  const choose = (command: SlashCommand) => {
    if (!token) return;
    const text = `${value.slice(0, token.start)}/${command.name} ${value.slice(cursor)}`;
    const caret = token.start + command.name.length + 2;
    onChange(text);
    setCursor(caret);
    setActive(0);
    requestAnimationFrame(() => {
      input.current?.focus();
      input.current?.setSelectionRange(caret, caret);
    });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    if (event.nativeEvent.isComposing) return;
    if (open) {
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const step = event.key === "ArrowDown" ? 1 : matches.length - 1;
        setActive((current + step) % matches.length);
        return;
      }
      if ((event.key === "Enter" && !event.shiftKey) || event.key === "Tab") {
        event.preventDefault();
        choose(matches[current]);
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
      onSubmit();
    }
  };

  return (
    <div className={styles.composer}>
      <div className={styles.context}>context: {context}</div>
      {destination}
      <div className={styles.field}>
        {open ? (
          <div id={listId} role="listbox" aria-label="Skills" className={styles.menu}>
            {matches.map((command, index) => (
              <div
                key={command.name}
                id={`${listId}-${index}`}
                role="option"
                aria-selected={index === current}
                className={`${styles.option} ${index === current ? styles.activeOption : ""}`}
                title={command.description}
                onMouseDown={(event) => {
                  // Keeps the focus in the field.
                  event.preventDefault();
                  choose(command);
                }}
                onMouseEnter={() => setActive(index)}
              >
                <span className={styles.optionName}>/{command.name}</span>
                <span className={styles.optionOrigin}>{command.origin}</span>
                <span className={styles.optionDescription}>{command.description}</span>
              </div>
            ))}
          </div>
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
        <span className={styles.hint} title={commands ? "Type / to pick a skill" : undefined}>
          Enter to send
        </span>
        <Button variant="primary" disabled={sendDisabled} title={sendTitle} onClick={onSubmit}>
          Send
        </Button>
      </div>
    </div>
  );
}
