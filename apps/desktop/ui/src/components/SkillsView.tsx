import { Folder, Globe, Search, TriangleAlert } from "lucide-react";
import { useEffect, useState } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, ProjectDto, SkillConflictDto, SkillDto } from "../api/types";
import { RUNTIME_LOGOS } from "../runtimeLogos";
import { useAgents } from "../state/AgentsProvider";
import { useSkills } from "../state/SkillsProvider";
import { shortId } from "./AgentCard";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import { Switch } from "./Switch";
import styles from "./SkillsView.module.css";

function projectName(skill: SkillDto, projects: ProjectDto[]): string {
  const id = skill.origin.project_id ?? "";
  return projects.find((project) => project.project_id === id)?.name ?? (id || "project");
}

/** The CLI whose folder a skill was found in (`.claude`, `.codex`, ...), read from its id, for its logo. */
const TOOL_RUNTIMES: Record<string, string> = {
  claude: "claude-code",
  codex: "codex",
  opencode: "opencode",
  "opencode-config": "opencode",
};

function toolRuntime(skill: SkillDto): string | null {
  const parts = skill.skill_id.split("/");
  const rest = skill.origin.kind === "global" ? parts.slice(1) : parts.slice(2);
  return rest.length > 1 ? (TOOL_RUNTIMES[rest[0]] ?? null) : null;
}

function conflictKind(kind: SkillConflictDto["kind"]): string {
  return kind === "override" ? "the most specific one is used" : "none is used until one is turned off";
}

/** Where to put a skill, spelled with the data directory the sidebar shows when the Core reported one. */
function emptyMessage(dataDir: string | null): string {
  const folder = dataDir ? `${dataDir}${dataDir.includes("\\") ? "\\" : "/"}skills` : "the Cortex skills folder";
  return `No skills yet. Add a folder with a SKILL.md to ${folder}, to <project>/.claude/skills or to ~/.claude/skills.`;
}

function SkillCard({
  skill,
  projects,
  changing,
  onDecide,
}: {
  skill: SkillDto;
  projects: ProjectDto[];
  changing: boolean;
  onDecide: (enable: boolean) => void;
}) {
  const runtime = toolRuntime(skill);
  const logo = runtime ? RUNTIME_LOGOS[runtime] : undefined;
  const global = skill.origin.kind === "global";
  return (
    <li className={styles.card} data-state={skill.state} aria-label={skill.name}>
      <div className={styles.cardHead}>
        <span className={styles.name} title={skill.skill_id}>
          {skill.name}
        </span>
        <Switch
          checked={skill.state === "enabled"}
          label={`Skill ${skill.name}`}
          disabled={changing}
          onChange={(on) => onDecide(on)}
        />
      </div>
      <p className={styles.description}>{skill.description || "No description."}</p>
      <div className={styles.chips}>
        <span className={styles.chip}>
          {global ? <Globe size={12} aria-hidden="true" /> : <Folder size={12} aria-hidden="true" />}
          {global ? "Global" : projectName(skill, projects)}
        </span>
        {logo ? (
          <span className={styles.chip}>
            <img className={styles.logo} src={logo.src} alt="" width={12} height={12} data-mark={logo.mark || undefined} />
            {runtime === "claude-code" ? "Claude" : runtime === "codex" ? "Codex" : "OpenCode"}
          </span>
        ) : null}
        <span className={styles.version}>{skill.version}</span>
      </div>
      {skill.state === "changed" ? (
        <div className={styles.changed}>
          <TriangleAlert size={14} aria-hidden="true" />
          <span>Changed since you turned it on</span>
          <Button size="sm" aria-label={`Approve ${skill.skill_id}`} disabled={changing} onClick={() => onDecide(true)}>
            Use it
          </Button>
        </div>
      ) : null}
    </li>
  );
}

/**
 * The Skills screen (WIT-61): every skill found, on unless the person turned it off, as cards to search and switch.
 * The folders that are not skills and the name clashes show below, only when there are some.
 */
export function SkillsView({ dataDir }: { dataDir: string | null }) {
  const { skills, error, refresh, setEnabled } = useSkills();
  const { state } = useAgents();
  const [changing, setChanging] = useState<string | null>(null);
  const [actionError, setActionError] = useState<ErrorDto | null>(null);
  const [query, setQuery] = useState("");

  // Opening the screen shows what is on disk now, not what was there at the last read.
  useEffect(() => {
    void refresh();
  }, [refresh]);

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
  const all = skills?.skills ?? [];
  const needle = query.trim().toLowerCase();
  const shown = needle
    ? all.filter((skill) => `${skill.name} ${skill.description}`.toLowerCase().includes(needle))
    : all;
  const on = all.filter((skill) => skill.state === "enabled").length;

  return (
    <div className={styles.area}>
      {error || actionError ? (
        <div className={styles.notice}>
          {error ? <ErrorNotice error={error} /> : null}
          {actionError ? <ErrorNotice error={actionError} onDismiss={() => setActionError(null)} /> : null}
        </div>
      ) : null}

      {all.length > 0 ? (
        <div className={styles.toolbar}>
          <label className={styles.search}>
            <Search size={14} aria-hidden="true" />
            <input
              type="search"
              placeholder="Search skills"
              aria-label="Search skills"
              value={query}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
          <span className={styles.count}>{`${on} of ${all.length} on`}</span>
        </div>
      ) : null}

      {skills === null ? (
        error ? null : (
          <p className={styles.empty} data-loading>
            Loading skills…
          </p>
        )
      ) : all.length === 0 ? (
        <p className={styles.empty}>
          {skills.invalid.length === 0 ? emptyMessage(dataDir) : "No valid skills. The folders below are not skills."}
        </p>
      ) : shown.length === 0 ? (
        <p className={styles.empty}>No skill matches “{query}”.</p>
      ) : (
        <ul className={styles.grid} aria-label="Skills">
          {shown.map((skill) => (
            <SkillCard
              key={skill.skill_id}
              skill={skill}
              projects={state.projects}
              changing={changing === skill.skill_id}
              onDecide={(enable) => void decide(skill, enable)}
            />
          ))}
        </ul>
      )}

      {skills && skills.conflicts.length > 0 ? (
        <section className={styles.section} aria-label="Name conflicts">
          <h2 className={styles.sectionTitle}>Same name twice</h2>
          <ul className={styles.notes}>
            {skills.conflicts.map((conflict) => (
              <li key={`${conflict.kind}:${conflict.name}:${conflict.skill_ids.join(",")}`}>
                <strong>{conflict.name}</strong>: {conflictKind(conflict.kind)}
                {conflict.agent_ids.length > 0 ? ` (${conflict.agent_ids.map(agentName).join(", ")})` : ""}
              </li>
            ))}
          </ul>
        </section>
      ) : null}

      {skills && skills.invalid.length > 0 ? (
        <section className={styles.section} aria-label="Folders that are not valid skills">
          <h2 className={styles.sectionTitle}>Not skills</h2>
          <ul className={styles.notes}>
            {skills.invalid.map((invalid) => (
              <li key={invalid.skill_id}>
                <code className={styles.folder}>{invalid.folder}</code> {invalid.problem}
              </li>
            ))}
          </ul>
        </section>
      ) : null}
    </div>
  );
}
