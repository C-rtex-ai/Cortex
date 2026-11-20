import { AgentConsole } from "./AgentConsole";
import styles from "./SidePanel.module.css";
import { WindowControls } from "./WindowControls";

/**
 * The right panel of the design: the console of the selected Agent. Its 40px header is also the right end of the
 * title bar: it drags the window and ends with the window controls. In a narrow window it lies over the page, which
 * hides the header's Console button, so it has its own way to close.
 */
export function SidePanel({ onOpenTasks, onClose }: { onOpenTasks: () => void; onClose?: () => void }) {
  return (
    <aside className={styles.panel} aria-label="Agent console">
      <div className={styles.head} data-tauri-drag-region="deep">
        <span className={styles.title}>Console</span>
        {onClose ? (
          <button type="button" className={styles.close} aria-label="Close console" title="Close console" onClick={onClose}>
            <svg width="12" height="12" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
              <path d="M4 4l8 8M12 4l-8 8" />
            </svg>
          </button>
        ) : null}
        <WindowControls />
      </div>
      <div className={styles.body}>
        <AgentConsole onOpenTasks={onOpenTasks} />
      </div>
    </aside>
  );
}
