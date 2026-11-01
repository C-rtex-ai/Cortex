import { useFeedback, type FeedbackTone } from "../state/FeedbackProvider";
import { Button } from "./Button";
import styles from "./FeedbackStack.module.css";

const TONE_CLASS: Record<FeedbackTone, string> = {
  progress: styles.progress,
  success: styles.success,
  info: "",
  error: styles.error,
};

/**
 * What the last commands came to: a note while one runs, then its outcome, or the Core's reason and what to do about
 * it. An error is announced at once (`alert`), the rest politely (`status`). It never covers the notices at the
 * bottom right, and the person can always dismiss a message.
 */
export function FeedbackStack() {
  const { items, dismiss } = useFeedback();
  if (items.length === 0) return null;

  return (
    <div className={styles.stack} aria-label="Command results">
      {items.map((item) => (
        <div
          key={item.id}
          className={`${styles.item} ${TONE_CLASS[item.tone]}`}
          role={item.tone === "error" ? "alert" : "status"}
        >
          <div className={styles.body}>
            <span className={styles.text}>{item.text}</span>
            {item.detail ? <span className={styles.detail}>{item.detail}</span> : null}
          </div>
          <Button size="sm" onClick={() => dismiss(item.id)} aria-label={`Dismiss: ${item.text}`}>
            Dismiss
          </Button>
        </div>
      ))}
    </div>
  );
}
