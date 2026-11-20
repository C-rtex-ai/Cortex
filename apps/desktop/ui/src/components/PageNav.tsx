import { PAGE_LABELS, pendingLabel, type AreaSpec, type PageId } from "../navigation";
import styles from "./PageNav.module.css";

interface PageNavProps {
  /** The current area; its pages are the items. */
  area: AreaSpec;
  page: PageId;
  onNavigate: (page: PageId) => void;
  /** Remote MCP authorization requests waiting for the user; the MCP item shows the count while it is not zero. */
  pendingAuthorizations?: number;
  /** Permission requests waiting for the user; the Approvals item shows the count while it is not zero. */
  pendingApprovals?: number;
}

/** The second sidebar: the pages of the current area (ADR 0044). An area with one page has none. */
export function PageNav({ area, page, onNavigate, pendingAuthorizations = 0, pendingApprovals = 0 }: PageNavProps) {
  const counts: Partial<Record<PageId, [number, string]>> = {
    "extensions/mcp": [pendingAuthorizations, "authorization"],
    "control/approvals": [pendingApprovals, "approval"],
  };
  return (
    <nav className={styles.nav} aria-label={`${area.label} pages`}>
      {/* Level with the headers beside it: together they are the title bar. */}
      <div className={styles.head} data-tauri-drag-region="deep">
        <h2 className={styles.title}>{area.label}</h2>
      </div>
      <div className={styles.items}>
        {area.pages.map((target) => {
          const current = target === page;
          const [count, what] = counts[target] ?? [0, ""];
          return (
            <button
              key={target}
              type="button"
              className={`${styles.item} ${current ? styles.selected : ""}`}
              aria-current={current ? "page" : undefined}
              data-tour={target}
              onClick={() => onNavigate(target)}
            >
              <span>{PAGE_LABELS[target]}</span>
              {count > 0 ? (
                <>
                  {/* The space keeps the name of the button readable: "MCP 2 pending ...". */}{" "}
                  <span className={styles.badge} role="img" aria-label={pendingLabel(count, what)}>
                    {count}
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
