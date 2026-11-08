import { CONFIG_SECTIONS, type Screen } from "./Sidebar";
import styles from "./SettingsNav.module.css";

interface SettingsNavProps {
  screen: Screen;
  onNavigate: (screen: Screen) => void;
  /** Remote MCP authorization requests waiting for the user; the MCP item shows the count while it is not zero. */
  pendingAuthorizations?: number;
}

/**
 * The second sidebar, beside the screens of Settings: everything that configures Cortex rather than runs the core loop
 * (docs/ux-audit.md, section 4).
 */
export function SettingsNav({ screen, onNavigate, pendingAuthorizations = 0 }: SettingsNavProps) {
  return (
    <nav className={styles.nav} aria-label="Configuration" data-tour="config">
      {/* Level with the headers beside it: together they are the title bar. */}
      <div className={styles.head} data-tauri-drag-region="deep">
        <h2 className={styles.title}>Configuration</h2>
      </div>
      <div className={styles.items}>
        {CONFIG_SECTIONS.map(({ screen: target, label }) => {
          const current = target === screen;
          return (
            <button
              key={target}
              type="button"
              className={`${styles.item} ${current ? styles.selected : ""}`}
              aria-current={current ? "page" : undefined}
              onClick={() => onNavigate(target)}
            >
              <span>{label}</span>
              {target === "mcp" && pendingAuthorizations > 0 ? (
                <>
                  {/* The space keeps the name of the button readable: "MCP 2 pending ...". */}{" "}
                  <span
                    className={styles.badge}
                    role="img"
                    aria-label={`${pendingAuthorizations} pending authorization ${pendingAuthorizations === 1 ? "request" : "requests"}`}
                  >
                    {pendingAuthorizations}
                  </span>
                </>
              ) : null}
            </button>
          );
        })}
      </div>
    </nav>
  );
}
