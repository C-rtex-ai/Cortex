import { useEffect, useRef, useState } from "react";

import type { AgentDto, RuntimeDto } from "../api/types";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { AgentCard } from "./AgentCard";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./AgentGrid.module.css";

function matches(agent: AgentDto, query: string, runtimes: RuntimeDto[]): boolean {
  const needle = query.trim().toLowerCase();
  if (needle === "") return true;
  return [agent.display_name, agent.agent_id, agent.runtime_id, runtimeLabel(agent.runtime_id, runtimes)].some(
    (field) => field.toLowerCase().includes(needle),
  );
}

export function AgentGrid({ query, onAdd }: { query: string; onAdd: () => void }) {
  const { state, selectAgent, dismissSyncError, reload } = useAgents();
  const visible = state.agents.filter((agent) => matches(agent, query, state.runtimes));
  const grid = useRef<HTMLDivElement>(null);
  const [columns, setColumns] = useState(1);
  const showsGrid = visible.length > 0;

  // How many columns the grid has now, so a wide card never adds an implicit one.
  useEffect(() => {
    const element = grid.current;
    if (!element) return;
    const count = () => setColumns(getComputedStyle(element).gridTemplateColumns.split(" ").length);
    count();
    const observer = new ResizeObserver(count);
    observer.observe(element);
    return () => observer.disconnect();
  }, [showsGrid]);

  let content;
  if (state.loadError) {
    content = (
      <div className={styles.message}>
        <ErrorNotice error={state.loadError} />
        <div>
          <Button onClick={reload}>Retry</Button>
        </div>
      </div>
    );
  } else if (!state.loaded) {
    content = <p className={styles.empty}>Loading agents…</p>;
  } else if (state.agents.length === 0) {
    content = (
      <div className={styles.message}>
        <p className={styles.empty}>No agents yet.</p>
        <div>
          <Button variant="primary" onClick={onAdd}>
            New agent
          </Button>
        </div>
      </div>
    );
  } else if (visible.length === 0) {
    content = <p className={styles.empty}>No agents match the filter.</p>;
  } else {
    content = (
      <div ref={grid} className={styles.grid}>
        {visible.map((agent) => (
          <AgentCard
            key={agent.agent_id}
            agent={agent}
            project={state.projects.find((project) => project.project_id === agent.project_id)}
            selected={state.selectedId === agent.agent_id}
            onSelect={() => selectAgent(agent.agent_id)}
            columns={columns}
          />
        ))}
      </div>
    );
  }

  return (
    <div className={styles.area}>
      {state.syncError ? (
        <div className={styles.sync}>
          <ErrorNotice error={state.syncError} onDismiss={dismissSyncError} />
        </div>
      ) : null}
      {content}
    </div>
  );
}
