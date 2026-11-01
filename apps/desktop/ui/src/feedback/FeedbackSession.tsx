import { createContext, useContext, useEffect, useId, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { Button } from "../components/Button";
import { FeedbackDialog } from "./FeedbackDialog";
import styles from "./FeedbackSession.module.css";

interface FeedbackSessionApi {
  /** Opens the feedback form; it is available at all times, reminders or not. */
  openFeedback(): void;
}

const FeedbackSessionContext = createContext<FeedbackSessionApi | null>(null);

export function useFeedbackSession(): FeedbackSessionApi {
  const session = useContext(FeedbackSessionContext);
  if (session === null) throw new Error("useFeedbackSession needs a FeedbackSessionProvider");
  return session;
}

/**
 * The feedback form and the invitation to send it. The Core answers once per launch whether this launch invites: never
 * the first one, and never once an entry was confirmed. The invitation goes away on "Maybe later" or when the form
 * opens, and it is not asked again in the same launch, so a window remount does not bring it back.
 */
export function FeedbackSessionProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  const [invited, setInvited] = useState(false);
  // Kept across the effect's second run under StrictMode, so one launch asks once.
  const question = useRef<Promise<boolean> | null>(null);

  useEffect(() => {
    question.current ??= client.feedbackInvitationDue().catch(() => false);
    let live = true;
    void question.current.then((due) => {
      if (live && due) setInvited(true);
    });
    return () => {
      live = false;
    };
  }, [client]);

  const openFeedback = () => {
    setInvited(false);
    setOpen(true);
  };

  const sent = () => {
    setInvited(false);
    // A failed record only means the invitation may come back on a later launch, so nothing is shown for it.
    void client.recordFeedbackSubmitted().catch(() => undefined);
  };

  return (
    <FeedbackSessionContext.Provider value={{ openFeedback }}>
      {children}
      {invited && !open ? (
        <FeedbackInvitation onSend={openFeedback} onLater={() => setInvited(false)} />
      ) : null}
      {open ? <FeedbackDialog client={client} onClose={() => setOpen(false)} onSent={sent} /> : null}
    </FeedbackSessionContext.Provider>
  );
}

function FeedbackInvitation({ onSend, onLater }: { onSend: () => void; onLater: () => void }) {
  const textId = useId();
  return (
    <aside className={styles.invitation} aria-labelledby={textId}>
      <p id={textId} className={styles.text}>
        Help improve Cortex: tell us what works and what gets in the way.
      </p>
      <div className={styles.actions}>
        <Button onClick={onLater}>Maybe later</Button>
        <Button onClick={onSend}>Send feedback</Button>
      </div>
    </aside>
  );
}
