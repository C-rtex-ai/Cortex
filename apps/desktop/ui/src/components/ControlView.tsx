import { Activity, Inbox } from "lucide-react";

import { useEvents } from "../state/EventsProvider";
import { ApprovalsView } from "./ApprovalsView";
import { Button } from "./Button";
import styles from "./ControlView.module.css";
import { EventsView } from "./EventsView";
import { SettingsView } from "./SettingsView";

/**
 * Control (WIT-61): what waits for the person on the left, the rules that decide by themselves and what just happened
 * on the right. One page instead of Approvals, Permissions and Events.
 */
export function ControlView() {
  const events = useEvents();
  return (
    <div className={styles.split}>
      <section className={styles.pane} aria-label="Requests">
        <header className={styles.paneHead}>
          <Inbox size={16} strokeWidth={1.8} className={styles.paneIcon} aria-hidden="true" />
          <h2 className={styles.paneTitle}>Requests</h2>
        </header>
        <div className={styles.scroll}>
          <ApprovalsView />
        </div>
      </section>
      <div className={styles.side}>
        <SettingsView page="permissions" />
        <section className={`${styles.pane} ${styles.events}`} aria-label="Recent activity">
          <header className={styles.paneHead}>
            <Activity size={16} strokeWidth={1.8} className={styles.paneIcon} aria-hidden="true" />
            <h2 className={styles.paneTitle}>Recent activity</h2>
            <Button size="sm" onClick={events.clear} disabled={events.events.length === 0}>
              Clear
            </Button>
          </header>
          <div className={styles.scroll}>
            <EventsView />
          </div>
        </section>
      </div>
    </div>
  );
}
