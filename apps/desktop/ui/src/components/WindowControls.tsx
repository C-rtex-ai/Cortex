import { useDesktopWindow } from "../state/DesktopWindowProvider";
import styles from "./WindowControls.module.css";

/**
 * Minimize, maximize/restore and close of the frameless window. They sit at
 * the right end of whichever 40px header is rightmost (the right panel's, or
 * the screen's while the panel is hidden) and of the splash. Nothing renders
 * while the window keeps its native frame.
 */
export function WindowControls() {
  const host = useDesktopWindow();
  if (!host) return null;
  const resize = host.maximized ? "Restore" : "Maximize";
  return (
    <div className={styles.controls} role="group" aria-label="Window" data-window-controls="">
      <button type="button" className={styles.control} aria-label="Minimize" title="Minimize" onClick={host.minimize}>
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
          <path d="M0 5.5h10" />
        </svg>
      </button>
      <button type="button" className={styles.control} aria-label={resize} title={resize} onClick={host.toggleMaximize}>
        {host.maximized ? (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
            <path d="M2.5 2.5V0.5h7v7h-2" />
            <rect x="0.5" y="2.5" width="7" height="7" />
          </svg>
        ) : (
          <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true" shapeRendering="crispEdges">
            <rect x="0.5" y="0.5" width="9" height="9" />
          </svg>
        )}
      </button>
      <button
        type="button"
        className={`${styles.control} ${styles.close}`}
        aria-label="Close"
        title="Close"
        onClick={host.close}
      >
        <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
          <path d="M0.5 0.5l9 9M9.5 0.5l-9 9" />
        </svg>
      </button>
    </div>
  );
}
