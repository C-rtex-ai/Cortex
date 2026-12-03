import { useEffect, useId, useState } from "react";

import { toErrorDto } from "../api/errors";
import type {
  AgentDto,
  EffectiveSkillDto,
  ErrorDto,
  ProjectDto,
  SkillConflictDto,
  SkillDto,
  SkillScopeDto,
  SkillState,
} from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { useSkills } from "../state/SkillsProvider";
import { shortId } from "./AgentCard";
import { Button } from "./Button";
import { CollaborationSection } from "./CollaborationSection";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./SkillsView.module.css";

const DOT_CLASS: Record<SkillState, string> = {
  enabled: styles.healthy,
  disabled: styles.idle,
  changed: styles.attention,
};

/** The kind of the scope and, but for `global`, its target: an Agent or Project id shortened, a runtime id as it is. */
function scopeLabel(scope: SkillScopeDto): { text: string; title?: string } {
  if (scope.target === null) return { text: scope.kind };
  const target = scope.kind === "runtime" ? scope.target : shortId(scope.target);
  return { text: `${scope.kind} ${target}`, title: scope.target };
}

/** Where the skill folder is: the global folder, or the name of the Project (its id while the Projects are unknown). */
function originLabel(skill: SkillDto, projects: ProjectDto[]): string {
  const where = skill.origin.kind === "global" ? "global" : projectName(skill, projects);
  const tool = toolFolder(skill);
  return tool === null ? where : `${where} · ${tool}`;
}

function projectName(skill: SkillDto, projects: ProjectDto[]): string {
  const id = skill.origin.project_id ?? "";
  return projects.find((project) => project.project_id === id)?.name ?? (id || "project");
}

const TOOL_FOLDERS: Record<string, string> = {
  claude: ".claude",
  agents: ".agents",
  codex: ".codex",
  opencode: ".opencode",
  "opencode-config": ".config/opencode",
};

/** The folder of another tool a skill was found in (`.claude`, ...), read from its id; `null` for Cortex's own folders. */
function toolFolder(skill: SkillDto): string | null {
  const parts = skill.skill_id.split("/");
  const rest = skill.origin.kind === "global" ? parts.slice(1) : parts.slice(2);
  return rest.length > 1 ? (TOOL_FOLDERS[rest[0]] ?? null) : null;
}

function stateLabel(skill: SkillDto): string {
  if (skill.state !== "changed") return skill.state;
  return skill.approved_version === null ? "changed" : `changed, approved ${skill.approved_version}`;
}

function conflictKind(kind: SkillConflictDto["kind"]): string {
  return kind === "override"
    ? "Override: the most specific scope is used"
    : "Ambiguous: none is delivered until one is disabled";
}

function effectiveStatus(entry: EffectiveSkillDto): string {
  const related = entry.related_skill_ids.join(", ");
  switch (entry.status) {
    case "delivered":
      return "Delivered";
    case "disabled":
      return "Disabled";
    case "changed":
      return "Changed since enabled";
    case "incompatible_runtime":
      return "Not written for this runtime";
    case "overridden":
      return related ? `Overridden by ${related}` : "Overridden";
    case "ambiguous":
      return related ? `Ambiguous with ${related}` : "Ambiguous";
    case "over_limit":
      return "Over the limit of 32";
    case "runtime_unsupported":
      return "The runtime does not take skills";
  }
}

/** Where to put a skill, spelled with the data directory the sidebar shows when the Core reported one. */
function emptyMessage(dataDir: string | null): string {
  const folder = dataDir
    ? `the global skills folder (${dataDir}${dataDir.includes("\\") ? "\\" : "/"}skills)`
    : "the skills folder of the Cortex data directory";
  return `No skills found. Add a folder with a SKILL.md to ${folder}, to <project>/.claude/skills or to ~/.claude/skills.`;
}

function agentLabel(agent: AgentDto): string {
  return `${agent.display_name} (${shortId(agent.agent_id)})`;
}

interface SkillRowProps {
  skill: SkillDto;
  projects: ProjectDto[];
  changing: boolean;
  onDecide: (enable: boolean) => void;
}

/** The decisions a skill offers: a changed one can be approved as it is now, or turned off without approving it. */
function actionsFor(skill: SkillDto): { label: string; enable: boolean; title?: string }[] {
  switch (skill.state) {
    case "enabled":
      return [{ label: "Disable", enable: false }];
    case "disabled":
      return [{ label: "Enable", enable: true }];
    case "changed":
      return [
        { label: "Approve", enable: true, title: "Approves the changed content shown here" },
        { label: "Disable", enable: false },
      ];
  }
}

function SkillRow({ skill, projects, changing, onDecide }: SkillRowProps) {
  const scope = scopeLabel(skill.scope);
  const origin = originLabel(skill, projects);
  return (
    <div role="row" className={`${styles.row} ${styles.skillCols} ${styles.data}`}>
      <span role="cell" className={styles.nameCell} title={skill.skill_id}>
        <span className={styles.name}>{skill.name}</span>
        <span className={styles.description}>{skill.description}</span>
      </span>
      <span role="cell" className={styles.clip} title={scope.title}>
        {scope.text}
      </span>
      <span role="cell" className={styles.mono}>
        {skill.version}
      </span>
      <span role="cell" className={styles.clip} title={origin}>
        {origin}
      </span>
      <span role="cell" className={styles.state}>
        <span className={`${styles.dot} ${DOT_CLASS[skill.state]}`} aria-hidden="true" />
        <span className={styles.stateText}>{stateLabel(skill)}</span>
      </span>
      <span role="cell" className={styles.actions}>
        {actionsFor(skill).map((action) => (
          <Button
            key={action.label}
            size="sm"
            aria-label={`${action.label} ${skill.skill_id}`}
            disabled={changing}
            title={action.title}
            onClick={() => onDecide(action.enable)}
          >
            {action.label}
          </Button>
        ))}
      </span>
    </div>
  );
}

function Effective({ agents }: { agents: AgentDto[] }) {
  const { skills, error, agentId, selectAgent } = useSkills();
  const pickerId = useId();
  // The read of the chosen Agent may still be on its way, with the answer of the previous one in hand.
  const effective = skills?.effective?.agent_id === agentId ? skills.effective : null;

  let content;
  if (agentId === null) {
    content = (
      <p className={styles.empty}>
        {agents.length === 0 ? "No agents yet." : "Choose an agent to see which skills it receives."}
      </p>
    );
  } else if (effective === null) {
    content = error ? null : <p className={styles.empty} data-loading>Loading the effective set…</p>;
  } else {
    content = (
      <>
        {effective.runtime_takes_skills ? null : (
          <p role="status" className={styles.warning}>
            The runtime of this agent does not take skills: none is delivered.
          </p>
        )}
        {effective.skills.length === 0 ? (
          <p className={styles.empty}>No skills apply to this agent.</p>
        ) : (
          <div role="table" aria-label="Effective set" className={styles.table}>
            <div role="row" className={`${styles.row} ${styles.effectiveCols} ${styles.head}`}>
              {["Name", "Scope", "Version", "Status"].map((name) => (
                <span key={name} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {effective.skills.map((entry) => {
              const scope = scopeLabel(entry.scope);
              const status = effectiveStatus(entry);
              return (
                <div key={entry.skill_id} role="row" className={`${styles.row} ${styles.effectiveCols} ${styles.data}`}>
                  <span role="cell" className={`${styles.clip} ${styles.name}`} title={entry.skill_id}>
                    {entry.name}
                  </span>
                  <span role="cell" className={styles.clip} title={scope.title}>
                    {scope.text}
                  </span>
                  <span role="cell" className={styles.mono}>
                    {entry.version}
                  </span>
                  <span role="cell" className={styles.clip} title={status}>
                    {status}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      </>
    );
  }

  return (
    <section className={styles.section} aria-labelledby="skills-effective">
      <div className={styles.sectionHead}>
        <h2 id="skills-effective" className={styles.sectionTitle}>
          Effective set
        </h2>
      </div>
      <p className={styles.empty}>
        Changes apply when an agent starts: a running agent keeps the skills it started with.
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
 * The Skills screen body: the skills the Core found with their state and the one action each has, the folders that are
 * not valid skills, the name conflicts, and the effective set of the Agent picked at the bottom.
 */
export function SkillsView({ dataDir }: { dataDir: string | null }) {
  const { skills, error, agentId, refresh, selectAgent, setEnabled } = useSkills();
  const { state } = useAgents();
  const [changing, setChanging] = useState<string | null>(null);
  const [actionError, setActionError] = useState<ErrorDto | null>(null);

  // Opening the screen shows what is on disk now, not what was there at the last read.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  // An Agent the Core no longer lists cannot be read: back to none.
  useEffect(() => {
    if (agentId !== null && state.loaded && !state.agents.some((agent) => agent.agent_id === agentId)) {
      void selectAgent(null);
    }
  }, [agentId, state.loaded, state.agents, selectAgent]);

  const decide = async (skill: SkillDto, enable: boolean) => {
    setActionError(null);
    setChanging(skill.skill_id);
    try {
      await setEnabled(skill, enable);
    } catch (reason) {
      setActionError(toErrorDto(reason));
    } finally {
      setChanging(null);
    }
  };

  const agentName = (id: string) => state.agents.find((agent) => agent.agent_id === id)?.display_name ?? shortId(id);

  let empty: string | null = null;
  if (skills === null) empty = error ? null : "Loading skills…";
  else if (skills.skills.length === 0) {
    empty =
      skills.invalid.length === 0 ? emptyMessage(dataDir) : "No valid skills. The folders listed below are not skills.";
  }

  return (
    <div className={styles.area}>
      <CollaborationSection />
      {error || actionError ? (
        <div className={styles.notice}>
          {error ? <ErrorNotice error={error} /> : null}
          {actionError ? <ErrorNotice error={actionError} onDismiss={() => setActionError(null)} /> : null}
        </div>
      ) : null}

      <section className={styles.section} aria-label="Skills found">
        <div role="table" aria-label="Skills" className={styles.table}>
          <div role="row" className={`${styles.row} ${styles.skillCols} ${styles.head}`}>
            {["Name", "Scope", "Version", "Origin", "State"].map((name) => (
              <span key={name} role="columnheader">
                {name}
              </span>
            ))}
            <span role="columnheader" aria-label="Actions" />
          </div>
          {(skills?.skills ?? []).map((skill) => (
            <SkillRow
              key={skill.skill_id}
              skill={skill}
              projects={state.projects}
              changing={changing === skill.skill_id}
              onDecide={(enable) => void decide(skill, enable)}
            />
          ))}
        </div>
        {empty ? (
          <p className={styles.empty} data-loading={skills === null || undefined}>
            {empty}
          </p>
        ) : null}
      </section>

      {skills && skills.invalid.length > 0 ? (
        <section className={styles.section} aria-labelledby="skills-invalid">
          <div className={styles.sectionHead}>
            <h2 id="skills-invalid" className={styles.sectionTitle}>
              Not valid
            </h2>
            <span className={styles.sectionCount}>
              {`${skills.invalid.length} ${skills.invalid.length === 1 ? "folder" : "folders"}`}
            </span>
          </div>
          <div role="table" aria-label="Folders that are not valid skills" className={styles.table}>
            <div role="row" className={`${styles.row} ${styles.invalidCols} ${styles.head}`}>
              {["Folder", "Problem"].map((name) => (
                <span key={name} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {skills.invalid.map((invalid) => (
              <div
                key={invalid.skill_id}
                role="row"
                className={`${styles.row} ${styles.invalidCols} ${styles.data} ${styles.wrap}`}
              >
                <span role="cell" className={`${styles.mono} ${styles.breakable}`}>
                  {invalid.folder}
                </span>
                <span role="cell">{invalid.problem}</span>
              </div>
            ))}
          </div>
        </section>
      ) : null}

      {skills && skills.conflicts.length > 0 ? (
        <section className={styles.section} aria-labelledby="skills-conflicts">
          <div className={styles.sectionHead}>
            <h2 id="skills-conflicts" className={styles.sectionTitle}>
              Conflicts
            </h2>
            <span className={styles.sectionCount}>
              {`${skills.conflicts.length} ${skills.conflicts.length === 1 ? "name" : "names"}`}
            </span>
          </div>
          <div role="table" aria-label="Name conflicts" className={styles.table}>
            <div role="row" className={`${styles.row} ${styles.conflictCols} ${styles.head}`}>
              {["Name", "Kind", "Skills", "Agents"].map((name) => (
                <span key={name} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {skills.conflicts.map((conflict) => (
              <div
                key={`${conflict.kind}:${conflict.name}:${conflict.skill_ids.join(",")}`}
                role="row"
                className={`${styles.row} ${styles.conflictCols} ${styles.data} ${styles.wrap}`}
              >
                <span role="cell" className={styles.name}>
                  {conflict.name}
                </span>
                <span role="cell">{conflictKind(conflict.kind)}</span>
                <span role="cell" className={`${styles.mono} ${styles.breakable}`}>
                  {conflict.skill_ids.join(", ")}
                </span>
                <span role="cell">
                  {conflict.agent_ids.length === 0 ? "—" : conflict.agent_ids.map(agentName).join(", ")}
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
