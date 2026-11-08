import { AgentConsole } from "./AgentConsole";
import styles from "./SidePanel.module.css";
import { WindowControls } from "./WindowControls";

/**
 * The right panel of the design: the console of the selected Agent. Its 40px header is also the right end of the
 * title bar: it drags the window and ends with the window controls.
 */
export function SidePanel({ onOpenTasks }: { onOpenTasks: () => void }) {
  return (
    <aside className={styles.panel} aria-label="Agent console">
      <div className={styles.head} data-tauri-drag-region="deep">
        <span className={styles.title}>Console</span>
        <WindowControls />
      </div>
      <div className={styles.body}>
        <AgentConsole onOpenTasks={onOpenTasks} />
      </div>
    </aside>
  );
}
