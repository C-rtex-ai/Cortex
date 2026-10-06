import { useCallback, useState } from "react";

import type { CoreStatusDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { AddAgentDialog } from "./AddAgentDialog";
import { AgentGrid } from "./AgentGrid";
import { Button } from "./Button";
import { Header } from "./Header";
import { ProcessTable } from "./ProcessTable";
import { SearchBar } from "./SearchBar";
import { Sidebar, type Screen } from "./Sidebar";
import { SidePanel, type PanelTab } from "./SidePanel";
import styles from "./Shell.module.css";

function count(total: number | null, singular: string, plural: string): string {
  return total === null ? "—" : `${total} ${total === 1 ? singular : plural}`;
}

/** The three zones: sidebar, the screen picked in it, and the right panel (Orchestrator or the Agent console). */
export function Shell({ core }: { core: CoreStatusDto }) {
  const { state } = useAgents();
  const { processes, refresh } = useProcesses();
  const [screen, setScreen] = useState<Screen>("agents");
  const [query, setQuery] = useState("");
  // Open by default; the tab and the visibility outlive the screen change.
  const [panelOpen, setPanelOpen] = useState(true);
  const [tab, setTab] = useState<PanelTab>("orchestrator");
  const [adding, setAdding] = useState(false);
  const closeDialog = useCallback(() => setAdding(false), []);

  // Each screen filters its own list, so a filter does not follow the user to the other one.
  const navigate = (next: Screen) => {
    if (next === screen) return;
    setScreen(next);
    setQuery("");
  };
  const togglePanel = () => setPanelOpen((open) => !open);

  return (
    <div className={styles.shell}>
      <Sidebar core={core} screen={screen} onNavigate={navigate} />
      <main className={styles.main}>
        {screen === "agents" ? (
          <>
            <Header
              title="Agents"
              count={count(state.loaded ? state.agents.length : null, "agent", "agents")}
              panelName={tab}
              panelOpen={panelOpen}
              onTogglePanel={togglePanel}
            >
              <Button
                variant="primary"
                onClick={() => setAdding(true)}
                disabled={!state.loaded}
                title={state.loaded ? undefined : "Waiting for the agents and projects from the Core"}
              >
                New agent
              </Button>
            </Header>
            <SearchBar
              value={query}
              onChange={setQuery}
              label="Search agents"
              placeholder="Search agents by name, ID or runtime"
              overallProgress
            />
            <AgentGrid query={query} onAdd={() => setAdding(true)} />
          </>
        ) : (
          <>
            <Header
              title="Processes"
              count={count(processes === null ? null : processes.length, "process", "processes")}
              panelName={tab}
              panelOpen={panelOpen}
              onTogglePanel={togglePanel}
            >
              <Button variant="primary" onClick={() => void refresh()}>
                Refresh
              </Button>
            </Header>
            <SearchBar
              value={query}
              onChange={setQuery}
              label="Search processes"
              placeholder="Search processes by PID, command or owner"
            />
            <ProcessTable query={query} />
          </>
        )}
      </main>
      {panelOpen ? <SidePanel tab={tab} onTabChange={setTab} /> : null}
      {adding ? <AddAgentDialog onClose={closeDialog} /> : null}
    </div>
  );
}
