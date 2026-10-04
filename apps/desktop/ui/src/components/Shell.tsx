import { useCallback, useState } from "react";

import type { CoreStatusDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { AddAgentDialog } from "./AddAgentDialog";
import { AgentConsole } from "./AgentConsole";
import { AgentGrid } from "./AgentGrid";
import { Header } from "./Header";
import { SearchBar } from "./SearchBar";
import { Sidebar } from "./Sidebar";
import styles from "./Shell.module.css";

/** The three zones: sidebar, Agents workspace, and the console of the selected Agent. */
export function Shell({ core }: { core: CoreStatusDto }) {
  const { state } = useAgents();
  const [query, setQuery] = useState("");
  const [consoleOpen, setConsoleOpen] = useState(true);
  const [adding, setAdding] = useState(false);
  const closeDialog = useCallback(() => setAdding(false), []);

  return (
    <div className={styles.shell}>
      <Sidebar core={core} />
      <main className={styles.main}>
        <Header
          agentCount={state.loaded ? state.agents.length : null}
          consoleOpen={consoleOpen}
          canAdd={state.loaded}
          onToggleConsole={() => setConsoleOpen((open) => !open)}
          onAdd={() => setAdding(true)}
        />
        <SearchBar value={query} onChange={setQuery} />
        <AgentGrid query={query} onAdd={() => setAdding(true)} />
      </main>
      {consoleOpen ? <AgentConsole /> : null}
      {adding ? <AddAgentDialog onClose={closeDialog} /> : null}
    </div>
  );
}
