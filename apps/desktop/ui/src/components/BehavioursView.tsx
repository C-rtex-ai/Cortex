import { useEffect, useId } from "react";

import type { AgentDto, BehaviourDto, EffectiveSettingDto, ProjectDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useBehaviours } from "../state/BehavioursProvider";
import { shortId } from "./AgentCard";
import { ErrorNotice } from "./ErrorNotice";
import { InvalidEntries, policyFile, policyScopeLabel } from "./HooksView";
import styles from "./PolicyView.module.css";

/** Where an effective value comes from: Cortex's default, or the level and the behaviour that set it. */
function sourceLabel(setting: EffectiveSettingDto): string {
  return setting.behavior === null ? setting.level : `${setting.level} · ${setting.behavior}`;
}

function agentLabel(agent: AgentDto): string {
  return `${agent.display_name} (${shortId(agent.agent_id)})`;
}

function BehaviourRow({
  behaviour,
  projects,
  agents,
}: {
  behaviour: BehaviourDto;
  projects: ProjectDto[];
  agents: AgentDto[];
}) {
  const scope = policyScopeLabel(behaviour.scope, projects, agents);
  return (
    <div role="row" className={`${styles.row} ${styles.behaviourCols} ${styles.data} ${styles.wrap}`}>
      <span role="cell" className={styles.name}>
        {behaviour.name}
      </span>
      <span role="cell" className={styles.clip} title={scope.title}>
        {scope.text}
      </span>
      <span role="cell" className={styles.settings}>
        {behaviour.settings.length === 0
          ? "—"
          : behaviour.settings.map((setting) => (
              <span key={setting.field} className={styles.setting}>
                <span className={styles.field}>{setting.field}</span> {setting.value}
              </span>
            ))}
      </span>
      <span role="cell" className={styles.state}>
        <span className={`${styles.dot} ${behaviour.enabled ? styles.healthy : styles.idle}`} aria-hidden="true" />
        <span className={styles.stateText}>{behaviour.enabled ? "enabled" : "disabled"}</span>
      </span>
    </div>
  );
}

function Effective({ agents }: { agents: AgentDto[] }) {
  const { behaviours, error, agentId, selectAgent } = useBehaviours();
  const pickerId = useId();
  // The read of the chosen Agent may still be on its way, with the answer of the previous one in hand.
  const effective = behaviours?.effective?.agent_id === agentId ? behaviours.effective : null;
  const reviewDeclared =
    effective !== null &&
    !effective.review_enforced &&
    effective.settings.some((setting) => setting.field === "review.required" && setting.value === "yes");

  let content;
  if (agentId === null) {
    content = (
      <p className={styles.empty}>
        {agents.length === 0 ? "No agents yet." : "Choose an agent to see what the behaviours decide for it."}
      </p>
    );
  } else if (effective === null) {
    content = error ? null : <p className={styles.empty} data-loading>Loading the effective values…</p>;
  } else {
    content = (
      <>
        {reviewDeclared ? (
          <p role="status" className={styles.warning}>
            Review is required but not applied yet: no task waits for a review in this version.
          </p>
        ) : null}
        <div role="table" aria-label="Effective values" className={styles.table}>
          <div role="row" className={`${styles.row} ${styles.effectiveCols} ${styles.head}`}>
            {["Field", "Value", "From"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
          </div>
          {effective.settings.map((setting) => (
            <div key={setting.field} role="row" className={`${styles.row} ${styles.effectiveCols} ${styles.data}`}>
              <span role="cell" className={`${styles.clip} ${styles.mono}`}>
                {setting.field}
              </span>
              <span role="cell" className={styles.clip} title={setting.value}>
                {setting.value}
              </span>
              <span role="cell" className={styles.clip}>
                {sourceLabel(setting)}
              </span>
            </div>
          ))}
        </div>
      </>
    );
  }

  return (
    <section className={styles.section} aria-labelledby="behaviours-effective">
      <div className={styles.sectionHead}>
        <h2 id="behaviours-effective" className={styles.sectionTitle}>
          Effective values
        </h2>
      </div>
      <p className={styles.hint}>
        The most specific level wins, field by field: default, global, project, agent. Retry applies to new tasks.
      </p>
      <div className={styles.picker}>
        <label htmlFor={pickerId} className={styles.label}>
          Agent
        </label>
        <select
          id={pickerId}
          className={styles.select}
          value={agentId ?? ""}
          onChange={(event) => void selectAgent(event.target.value || null)}
        >
          <option value="">Choose an agent</option>
          {agents.map((agent) => (
            <option key={agent.agent_id} value={agent.agent_id}>
              {agentLabel(agent)}
            </option>
          ))}
        </select>
      </div>
      {content}
    </section>
  );
}

/**
 * The Behaviours screen body: the behaviours the Core read from behaviors.json at boot, the entries that are not
 * valid, the permission requests it ignored, the conflicts, and what they decide for the Agent picked at the bottom.
 * Read only: behaviors.json is edited by hand and read when Cortex starts.
 */
export function BehavioursView({ dataDir }: { dataDir: string | null }) {
  const { behaviours, error, agentId, refresh, selectAgent } = useBehaviours();
  const { state } = useAgents();

  // Opening the screen reads the Core again: the Agents may have changed since.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  // An Agent the Core no longer lists cannot be read: back to none.
  useEffect(() => {
    if (agentId !== null && state.loaded && !state.agents.some((agent) => agent.agent_id === agentId)) {
      void selectAgent(null);
    }
  }, [agentId, state.loaded, state.agents, selectAgent]);

  let empty: string | null = null;
  if (behaviours === null) empty = error ? null : "Loading behaviours…";
  else if (behaviours.behaviors.length === 0) {
    empty =
      behaviours.invalid.length === 0
        ? // The file keeps the US spelling of the Core's records (QA-011).
          `No behaviours yet. Add them to the file behaviors.json (${policyFile(dataDir, "behaviors.json")}); Cortex reads it when it starts.`
        : "No valid behaviours. The entries listed below are not valid.";
  }

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}

      <section className={styles.section} aria-label="Behaviours found">
        <div role="table" aria-label="Behaviours" className={styles.table}>
          <div role="row" className={`${styles.row} ${styles.behaviourCols} ${styles.head}`}>
            {["Name", "Scope", "Settings", "State"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
          </div>
          {(behaviours?.behaviors ?? []).map((behaviour) => (
            <BehaviourRow key={behaviour.name} behaviour={behaviour} projects={state.projects} agents={state.agents} />
          ))}
        </div>
        {empty ? (
          <p className={styles.empty} data-loading={behaviours === null || undefined}>
            {empty}
          </p>
        ) : null}
      </section>

      {behaviours ? (
        <InvalidEntries invalid={behaviours.invalid} file="behaviors.json" label="Behaviours that are not valid" />
      ) : null}

      {behaviours && behaviours.ignored_permissions.length > 0 ? (
        <section className={styles.section} aria-labelledby="behaviours-permissions">
          <div className={styles.sectionHead}>
            <h2 id="behaviours-permissions" className={styles.sectionTitle}>
              Permissions ignored
            </h2>
          </div>
          <p className={styles.hint}>A behaviour never grants a permission: these requests were recorded and ignored.</p>
          <div role="table" aria-label="Permissions ignored" className={styles.table}>
            <div role="row" className={`${styles.row} ${styles.permissionCols} ${styles.head}`}>
              {["Behaviour", "Requested", "Critical"].map((name) => (
                <span key={name} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {behaviours.ignored_permissions.map((ignored) => (
              <div
                key={ignored.index}
                role="row"
                className={`${styles.row} ${styles.permissionCols} ${styles.data} ${styles.wrap}`}
              >
                <span role="cell" className={styles.breakable}>
                  {ignored.name ?? `#${ignored.index + 1}`}
                </span>
                <span role="cell" className={`${styles.mono} ${styles.breakable}`}>
                  {ignored.requested.join(", ") || "—"}
                </span>
                <span role="cell" className={`${styles.mono} ${styles.breakable}`}>
                  {ignored.critical.join(", ") || "—"}
                </span>
              </div>
            ))}
          </div>
        </section>
      ) : null}

      {behaviours && behaviours.conflicts.length > 0 ? (
        <section className={styles.section} aria-labelledby="behaviours-conflicts">
          <div className={styles.sectionHead}>
            <h2 id="behaviours-conflicts" className={styles.sectionTitle}>
              Conflicts
            </h2>
            <span className={styles.sectionCount}>
              {`${behaviours.conflicts.length} ${behaviours.conflicts.length === 1 ? "field" : "fields"}`}
            </span>
          </div>
          <p className={styles.hint}>Behaviours of one scope set different values: neither applies, the level below decides.</p>
          <div role="table" aria-label="Conflicts" className={styles.table}>
            <div role="row" className={`${styles.row} ${styles.conflictCols} ${styles.head}`}>
              {["Field", "Level", "Behaviours"].map((name) => (
                <span key={name} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {behaviours.conflicts.map((conflict) => (
              <div
                key={`${conflict.level}:${conflict.field}:${conflict.behaviors.join(",")}`}
                role="row"
                className={`${styles.row} ${styles.conflictCols} ${styles.data} ${styles.wrap}`}
              >
                <span role="cell" className={`${styles.mono} ${styles.breakable}`}>
                  {conflict.field}
                </span>
                <span role="cell">{conflict.level}</span>
                <span role="cell" className={styles.breakable}>
                  {conflict.behaviors.join(", ")}
                </span>
              </div>
            ))}
          </div>
        </section>
      ) : null}

      <Effective agents={state.agents} />
    </div>
  );
}
