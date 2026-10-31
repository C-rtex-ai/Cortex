import { useState } from "react";

import { toErrorDto } from "../api/errors";
import type { AgentDto, ErrorDto, RuntimeDto } from "../api/types";
import { cardSizeOf, type CardSize } from "../cardSize";
import { runtimeLabel } from "../runtimes";
import { useAgents } from "../state/AgentsProvider";
import { preferencesUpdate, useSettings } from "../state/SettingsProvider";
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
  const { preferences, savePreferences } = useSettings();
  // A drag shows its size here until the Core has saved it; then the saved size is what every card shows.
  const [draft, setDraft] = useState<CardSize | null>(null);
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const size = draft ?? cardSizeOf(preferences);
  const visible = state.agents.filter((agent) => matches(agent, query, state.runtimes));

  const resizeEnd = async (next: CardSize) => {
    setFailure(null);
    try {
      if (preferences) {
        await savePreferences(preferencesUpdate(preferences, { card_width: next.width, card_height: next.height }));
      }
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setDraft(null);
    }
  };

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
      <div className={styles.grid} style={{ gridTemplateColumns: `repeat(auto-fill, min(${size.width}px, 100%))` }}>
        {visible.map((agent) => (
          <AgentCard
            key={agent.agent_id}
            agent={agent}
            project={state.projects.find((project) => project.project_id === agent.project_id)}
            selected={state.selectedId === agent.agent_id}
            onSelect={() => selectAgent(agent.agent_id)}
            size={size}
            onResize={setDraft}
            onResizeEnd={(next) => void resizeEnd(next)}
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
      {failure ? (
        <div className={styles.sync}>
          <ErrorNotice error={failure} onDismiss={() => setFailure(null)} />
        </div>
      ) : null}
      {content}
    </div>
  );
}
