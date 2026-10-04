import { useState, type KeyboardEvent, type ReactNode } from "react";

import type { AgentDto, ProjectDto } from "../api/types";
import { runtimeLabel } from "../runtimes";
import { Button } from "./Button";
import { StateIndicator } from "./StateIndicator";
import styles from "./AgentCard.module.css";

export function shortId(agentId: string): string {
  return agentId.slice(-8);
}

/** Local, second-precision rendering of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatTimestamp(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

function Row({ label, value, title }: { label: string; value: ReactNode; title?: string }) {
  return (
    <div className={styles.row}>
      <span className={styles.key}>{label}</span>
      <span className={styles.value} title={title}>
        {value}
      </span>
    </div>
  );
}

interface AgentCardProps {
  agent: AgentDto;
  project: ProjectDto | undefined;
  selected: boolean;
  onSelect: () => void;
}

export function AgentCard({ agent, project, selected, onSelect }: AgentCardProps) {
  const [flipped, setFlipped] = useState(false);
  const failure = agent.last_failure;
  const projectName = project?.name ?? "—";
  const runtime = runtimeLabel(agent.runtime_id);

  const flip = (event: { stopPropagation: () => void }) => {
    event.stopPropagation();
    setFlipped((value) => !value);
  };
  const selectOnKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.target !== event.currentTarget) return;
    if (event.key === "Enter" || event.key === " ") {
      event.preventDefault();
      onSelect();
    }
  };
  const faceClass = (extra: string) => `${styles.face} ${extra} ${selected ? styles.selected : ""}`;

  return (
    <div className={styles.slot}>
      <div className={`${styles.inner} ${flipped ? styles.flipped : ""}`}>
        <div
          className={faceClass(styles.front)}
          role="group"
          aria-label={agent.display_name}
          aria-current={selected ? "true" : undefined}
          aria-hidden={flipped}
          inert={flipped}
          tabIndex={flipped ? -1 : 0}
          onClick={onSelect}
          onKeyDown={selectOnKey}
        >
          <div className={styles.head}>
            <StateIndicator state={agent.state} />
            <span className={styles.name}>{agent.display_name}</span>
            <span className={styles.id} title={agent.agent_id}>
              {shortId(agent.agent_id)}
            </span>
            <Button size="sm" className={styles.flip} onClick={flip}>
              Details
            </Button>
          </div>
          <div className={styles.body}>
            <Row label="Runtime" value={runtime} />
            <Row label="Project" value={projectName} title={project?.root_path} />
            <Row label="State" value={agent.state} />
            {failure ? (
              <div className={styles.failure} title={failure.message}>
                <span className={styles.failureMessage}>{failure.message}</span>
                <span className={styles.failureCode}>{failure.code}</span>
              </div>
            ) : null}
          </div>
        </div>
        <div
          className={faceClass(styles.back)}
          role="group"
          aria-label={`${agent.display_name} details`}
          aria-current={selected ? "true" : undefined}
          aria-hidden={!flipped}
          inert={!flipped}
          tabIndex={flipped ? 0 : -1}
          onClick={onSelect}
          onKeyDown={selectOnKey}
        >
          <div className={styles.head}>
            <span className={styles.name}>{agent.display_name}</span>
            <span className={styles.caption}>Details</span>
            <Button size="sm" className={styles.flip} onClick={flip}>
              Back
            </Button>
          </div>
          <div className={styles.stats}>
            <Row label="state" value={agent.state} />
            <Row label="runtime" value={runtime} />
            <Row label="project" value={projectName} />
            <Row label="workdir" value={project?.root_path ?? "—"} title={project?.root_path} />
            <Row label="model" value={agent.config.model ?? "—"} />
            <Row label="created" value={formatTimestamp(agent.created_at)} title={agent.created_at} />
            <Row label="updated" value={formatTimestamp(agent.updated_at)} title={agent.updated_at} />
            <Row label="last failure" value={failure ? failure.code : "—"} />
          </div>
        </div>
      </div>
    </div>
  );
}
