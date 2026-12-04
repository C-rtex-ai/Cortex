import { Check, CheckCheck, Copy, Lock, Pencil, Reply } from "lucide-react";
import { useEffect, useState } from "react";

import type { MenuItem } from "./ContextMenu";
import styles from "./MessageKit.module.css";

/**
 * What every chat shares (WIT-61): the ticks under the person's messages, the copy button a hover shows, the reactions
 * kept on this machine, the right-click menu, and the corrections an edit sends.
 */

/** Sent: the Core stored it. Delivered: an agent got it. Read: an agent took it up. Executed: the answer is done. */
export type ReceiptState = "sent" | "delivered" | "read" | "executed";

const RECEIPT_TEXT: Record<ReceiptState, string> = {
  sent: "Sent",
  delivered: "Delivered",
  read: "Read",
  executed: "Executed",
};

export function Receipt({ state }: { state: ReceiptState }) {
  const Icon = state === "sent" ? Check : CheckCheck;
  return (
    <span className={styles.receipt} data-state={state} role="img" aria-label={RECEIPT_TEXT[state]} title={RECEIPT_TEXT[state]}>
      <Icon size={14} strokeWidth={2.25} aria-hidden="true" />
    </span>
  );
}

async function copy(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    // The text stays on screen when the clipboard is unavailable.
    return false;
  }
}

/** The copy button beside a message; it shows while the pointer or the focus is on the message (`host`). */
export function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false);
  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1200);
    return () => clearTimeout(timer);
  }, [copied]);
  return (
    <button
      type="button"
      className={styles.copy}
      data-copied={copied || undefined}
      aria-label={copied ? "Copied" : "Copy message"}
      title={copied ? "Copied" : "Copy"}
      onClick={(event) => {
        event.stopPropagation();
        void copy(text).then((done) => setCopied(done));
      }}
    >
      {copied ? <Check size={14} aria-hidden="true" /> : <Copy size={14} aria-hidden="true" />}
    </button>
  );
}

/** The class a message row takes so its copy button shows on hover and focus. */
export const messageHost = styles.host;

export const REACTION_CHOICES = ["👍", "❤️", "😂", "🎉", "👀", "🙏"];
const REACTIONS_KEY = "cortex.reactions";

function readReactions(): Record<string, string[]> {
  try {
    const held: unknown = JSON.parse(window.localStorage.getItem(REACTIONS_KEY) ?? "{}");
    return held && typeof held === "object" ? (held as Record<string, string[]>) : {};
  } catch {
    return {};
  }
}

/** The person's reactions, by message, kept on this machine only: agents never see them. */
export function useReactions() {
  const [all, setAll] = useState(readReactions);
  const toggle = (id: string, emoji: string) =>
    setAll((held) => {
      const list = held[id] ?? [];
      const next = { ...held, [id]: list.includes(emoji) ? list.filter((one) => one !== emoji) : [...list, emoji] };
      if (next[id].length === 0) delete next[id];
      try {
        window.localStorage.setItem(REACTIONS_KEY, JSON.stringify(next));
      } catch {
        // Kept for this window only.
      }
      return next;
    });
  return { of: (id: string) => all[id] ?? [], toggle };
}

export function Reactions({ list, onToggle }: { list: string[]; onToggle: (emoji: string) => void }) {
  if (list.length === 0) return null;
  return (
    <div className={styles.reactions}>
      {list.map((emoji) => (
        <button key={emoji} type="button" className={styles.reaction} aria-label={`Remove reaction ${emoji}`} onClick={() => onToggle(emoji)}>
          {emoji}
        </button>
      ))}
    </div>
  );
}

/** The first lines of `text` as a quote, ready to answer below it. */
export function quote(text: string): string {
  const body = text.trim().split("\n").slice(0, 3).join("\n");
  const cut = body.length > 240 ? `${body.slice(0, 240)}…` : body;
  return `${cut
    .split("\n")
    .map((line) => `> ${line}`)
    .join("\n")}\n\n`;
}

/** The right-click menu of a message: the rows it can take, each with its icon. */
export function messageMenu({
  text,
  onReply,
  onReplyPrivately,
  onEdit,
}: {
  text: string;
  onReply?: () => void;
  onReplyPrivately?: () => void;
  onEdit?: () => void;
}): MenuItem[] {
  return [
    ...(onReply ? [{ label: "Reply", icon: <Reply size={14} aria-hidden="true" />, onSelect: onReply }] : []),
    ...(onReplyPrivately
      ? [{ label: "Reply privately", icon: <Lock size={14} aria-hidden="true" />, onSelect: onReplyPrivately }]
      : []),
    { label: "Copy", icon: <Copy size={14} aria-hidden="true" />, onSelect: () => void copy(text) },
    ...(onEdit ? [{ label: "Edit", icon: <Pencil size={14} aria-hidden="true" />, onSelect: onEdit }] : []),
  ];
}

/*
 * An edit is a correction the agents read (the person chose "edit and tell"): a new message that names the one it
 * replaces. The chat applies it to that message, marked as edited, and does not show it on its own.
 */
const CORRECTION = /^Correction to my (?:message #(\d+)|previous message) \(replace it with this\):\n([\s\S]*)$/;

export function correctionText(text: string, sequence?: number): string {
  return `Correction to my ${sequence === undefined ? "previous message" : `message #${sequence}`} (replace it with this):\n${text}`;
}

export function correctionOf(text: string): { sequence: number | null; text: string } | null {
  const match = CORRECTION.exec(text);
  return match ? { sequence: match[1] ? Number(match[1]) : null, text: match[2] } : null;
}

/** The bar over the field while a message is edited. */
export function EditingBar({ text, onCancel }: { text: string; onCancel: () => void }) {
  return (
    <div className={styles.editing} role="status">
      <Pencil size={14} aria-hidden="true" />
      <span className={styles.editingText}>
        <span className={styles.editingTitle}>Editing</span>
        <span className={styles.editingQuote}>{text}</span>
      </span>
      <button type="button" className={styles.editingCancel} onClick={onCancel}>
        Cancel
      </button>
    </div>
  );
}
