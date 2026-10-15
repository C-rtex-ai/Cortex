import { useId, useState, type KeyboardEvent } from "react";

import { AgentConsole, type Drafts } from "./AgentConsole";
import { OrchestratorPanel, OrchestratorStatus } from "./OrchestratorPanel";
import styles from "./SidePanel.module.css";
import { WindowControls } from "./WindowControls";

export type PanelTab = "orchestrator" | "console";

/** Tab order; the id doubles as the name the header toggle uses for the active tab ("Hide orchestrator"). */
const PANEL_TABS: { id: PanelTab; label: string }[] = [
  { id: "orchestrator", label: "Orchestrator" },
  { id: "console", label: "Console" },
];

interface SidePanelProps {
  tab: PanelTab;
  onTabChange: (tab: PanelTab) => void;
}

/**
 * The right panel of the design: the Orchestrator by default, with a tab for
 * the console of the selected Agent. Both live in the same 40px header, which
 * is also the right end of the title bar: it drags the window and ends with
 * the window controls.
 */
export function SidePanel({ tab, onTabChange }: SidePanelProps) {
  const id = useId();
  const [drafts, setDrafts] = useState<Drafts>({});
  // Each tab unmounts when hidden: its drafts live here so a switch keeps them.
  const [instruction, setInstruction] = useState("");
  const tabId = (name: PanelTab) => `${id}-tab-${name}`;
  const panelId = `${id}-panel`;

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const count = PANEL_TABS.length;
    const index = PANEL_TABS.findIndex((candidate) => candidate.id === tab);
    let next: number;
    if (event.key === "ArrowRight") next = (index + 1) % count;
    else if (event.key === "ArrowLeft") next = (index - 1 + count) % count;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = count - 1;
    else return;
    event.preventDefault();
    onTabChange(PANEL_TABS[next].id);
    document.getElementById(tabId(PANEL_TABS[next].id))?.focus();
  };

  return (
    <aside className={styles.panel} aria-label={tab === "console" ? "Agent console" : "Orchestrator"}>
      <div className={styles.head} data-tauri-drag-region="deep">
        <div className={styles.tabs} role="tablist" aria-label="Side panel" onKeyDown={onKeyDown}>
          {PANEL_TABS.map(({ id: name, label }) => (
            <button
              key={name}
              id={tabId(name)}
              type="button"
              role="tab"
              className={`${styles.tab} ${tab === name ? styles.selected : ""}`}
              aria-selected={tab === name}
              aria-controls={panelId}
              tabIndex={tab === name ? 0 : -1}
              onClick={() => onTabChange(name)}
            >
              {label}
            </button>
          ))}
        </div>
        {tab === "orchestrator" ? <OrchestratorStatus /> : null}
        <WindowControls />
      </div>
      <div className={styles.body} id={panelId} role="tabpanel" aria-labelledby={tabId(tab)}>
        {tab === "orchestrator" ? (
          <OrchestratorPanel draft={instruction} setDraft={setInstruction} />
        ) : (
          <AgentConsole drafts={drafts} setDrafts={setDrafts} />
        )}
      </div>
    </aside>
  );
}
