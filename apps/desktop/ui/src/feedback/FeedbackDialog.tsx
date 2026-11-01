import { useId, useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";

import type { CortexClient } from "../api/client";
import dialogStyles from "../components/AddAgentDialog.module.css";
import { trapFocus, useModalFocus } from "../components/AddAgentDialog";
import { Button } from "../components/Button";
import {
  FEEDBACK_CATEGORIES,
  FEEDBACK_MESSAGE_LIMIT,
  currentVersion,
  draftProblem,
  platformOf,
  submitFeedback,
  type FeedbackCategory,
  type FeedbackOutcome,
} from "./betaFeedback";
import styles from "./FeedbackDialog.module.css";

const PROBLEM_TEXT = {
  empty: "Write what you want us to know before sending.",
  too_long: `Keep it to ${FEEDBACK_MESSAGE_LIMIT.toLocaleString("en-US")} characters or fewer.`,
};

/** The words for a refusal. Each one says the message is kept, because it is: only a sent entry clears the form. */
function refusalText(outcome: Exclude<FeedbackOutcome, { kind: "sent" }>): string {
  switch (outcome.kind) {
    case "unauthorized":
      return "Your beta access could not be verified, so this was not sent. Your message is kept.";
    case "rate_limited": {
      if (outcome.retryAfterSeconds === null) return "You have sent a lot of feedback. Try again later. Your message is kept.";
      const minutes = Math.max(1, Math.ceil(outcome.retryAfterSeconds / 60));
      return `You have sent a lot of feedback. Try again in about ${minutes} ${minutes === 1 ? "minute" : "minutes"}. Your message is kept.`;
    }
    case "unreachable":
      return "Could not reach the feedback service. Check the connection and send again. Your message is kept.";
    case "server":
      return "The feedback service could not take it right now. Send again later. Your message is kept.";
  }
}

/**
 * The form that sends a beta feedback entry. It stays open until the person closes it, so a refusal can be read and
 * sent again without retyping. A confirmed entry clears the form and says so; `onSent` lets the app keep that.
 */
export function FeedbackDialog({
  client,
  onClose,
  onSent,
}: {
  client: CortexClient;
  onClose: () => void;
  onSent: () => void;
}) {
  const titleId = useId();
  const introId = useId();
  const categoryId = useId();
  const messageId = useId();
  const countId = useId();
  const errorId = useId();
  const messageInput = useRef<HTMLTextAreaElement>(null);
  const [category, setCategory] = useState<FeedbackCategory>("bug");
  const [message, setMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useModalFocus(messageInput, busy, onClose);

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (busy || sent) return;
    const problem = draftProblem(message);
    if (problem) {
      setError(PROBLEM_TEXT[problem]);
      return;
    }
    setBusy(true);
    setError(null);
    let outcome: FeedbackOutcome;
    try {
      const token = await client.betaAccessToken();
      outcome =
        token === null
          ? { kind: "unauthorized" }
          : await submitFeedback({
              token,
              draft: { category, message },
              appVersion: await currentVersion(),
              platform: platformOf(navigator.userAgent),
            });
    } catch {
      outcome = { kind: "server" };
    }
    setBusy(false);
    if (outcome.kind === "sent") {
      setSent(true);
      setMessage("");
      setCategory("bug");
      onSent();
      return;
    }
    setError(refusalText(outcome));
  };

  return createPortal(
    <div className={dialogStyles.backdrop}>
      {/* The backdrop covers the title bar: this strip keeps the window draggable. */}
      <div className={dialogStyles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <form
        className={`${dialogStyles.dialog} ${styles.dialog}`}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={introId}
        noValidate
        onSubmit={submit}
        onKeyDown={trapFocus}
        // The card under the dialog is in the same React tree: a click here must not select it.
        onClick={(event) => event.stopPropagation()}
      >
        <h2 id={titleId} className={dialogStyles.title}>
          Send feedback
        </h2>
        <p id={introId} className={styles.intro}>
          Your message goes to the Cortex team with your beta access, this version of Cortex and your platform.
        </p>
        {sent ? (
          <>
            <p className={styles.success} role="status">
              Thank you. Your feedback was sent.
            </p>
            <div className={dialogStyles.buttons}>
              <Button onClick={onClose}>Close</Button>
            </div>
          </>
        ) : (
          <>
            <div className={dialogStyles.field}>
              <label className={dialogStyles.label} htmlFor={categoryId}>
                Category
              </label>
              <select
                id={categoryId}
                className={styles.select}
                value={category}
                disabled={busy}
                onChange={(event) => setCategory(event.target.value as FeedbackCategory)}
              >
                {FEEDBACK_CATEGORIES.map((item) => (
                  <option key={item.value} value={item.value}>
                    {item.label}
                  </option>
                ))}
              </select>
            </div>
            <div className={dialogStyles.field}>
              <label className={dialogStyles.label} htmlFor={messageId}>
                Description
              </label>
              <textarea
                id={messageId}
                ref={messageInput}
                className={styles.textarea}
                rows={6}
                value={message}
                disabled={busy}
                aria-describedby={error ? `${countId} ${errorId}` : countId}
                aria-invalid={error !== null}
                onChange={(event) => setMessage(event.target.value)}
              />
              <span id={countId} className={styles.count}>
                {`${[...message].length.toLocaleString("en-US")} / ${FEEDBACK_MESSAGE_LIMIT.toLocaleString("en-US")}`}
              </span>
            </div>
            {error ? (
              <p id={errorId} className={styles.error} role="alert">
                {error}
              </p>
            ) : null}
            <div className={dialogStyles.buttons}>
              <Button onClick={onClose} disabled={busy}>
                Cancel
              </Button>
              <Button type="submit" disabled={busy}>
                {busy ? "Sending…" : "Send feedback"}
              </Button>
            </div>
          </>
        )}
      </form>
    </div>,
    document.body,
  );
}
