import { ChevronRight, FileText, Plus, SlidersHorizontal, Trash2, TriangleAlert } from "lucide-react";
import { useEffect, useId, useState, type MouseEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { BehaviourDto, ErrorDto, InstructionDto, SettingDto } from "../api/types";
import { RUNTIME_LOGOS } from "../runtimeLogos";
import { useAgents } from "../state/AgentsProvider";
import { useBehaviours } from "../state/BehavioursProvider";
import { useProjects } from "../state/ProjectsProvider";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import { ContextMenu, useContextMenu } from "./ContextMenu";
import { ErrorNotice } from "./ErrorNotice";
import { InvalidEntries, policyScopeLabel } from "./policyParts";
import { Switch } from "./Switch";
import styles from "./BehavioursView.module.css";

/** A setting of a behaviour in a few plain words. */
function settingText({ field, value }: SettingDto): string {
  switch (field) {
    case "retry.max_retries":
      return `Retry ${value}×`;
    case "retry.backoff_ms":
      return `Wait ${value} between tries`;
    case "retry.max_backoff_ms":
      return `Wait at most ${value}`;
    case "retry.retry_on":
      return `Retry when ${value}`;
    case "review.required":
      return value === "yes" ? "Review required" : "No review";
    case "review.task_types":
      return `Review ${value}`;
    case "review.reviewers":
      return `${value} reviewers`;
    case "idle.release_after_secs":
      return `Release idle agents after ${value}`;
    default:
      return `${field.replace(/^routing\./, "Routing ")}: ${value}`;
  }
}

/** The CLI whose file it is, for its logo. */
function runtimeOf(file: InstructionDto): string {
  return file.format.startsWith("claude") ? "claude-code" : "codex";
}

function sizeText(bytes: number): string {
  return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KiB`;
}

function InstructionRow({ file, busy, onSwitch }: { file: InstructionDto; busy: boolean; onSwitch: (include: boolean) => void }) {
  const [open, setOpen] = useState(false);
  const logo = RUNTIME_LOGOS[runtimeOf(file)];
  const unavailable = file.state === "unavailable";
  return (
    <li className={styles.item}>
      <div className={styles.row}>
        <button
          type="button"
          className={styles.expand}
          aria-expanded={open}
          aria-label={`Preview ${file.path}`}
          disabled={file.preview === null}
          onClick={() => setOpen((value) => !value)}
        >
          <ChevronRight size={15} className={styles.chevron} data-open={open || undefined} aria-hidden="true" />
        </button>
        {logo ? <img className={styles.logo} src={logo.src} alt="" width={18} height={18} data-mark={logo.mark || undefined} /> : null}
        <span className={styles.main}>
          <span className={styles.name} title={file.path}>
            {file.path}
          </span>
          <span className={styles.meta}>
            {[file.folder === "" ? "Whole project" : `Folder ${file.folder}`, sizeText(file.bytes)].join(" · ")}
          </span>
        </span>
        {file.state === "changed" ? <span className={`${styles.tag} ${styles.tagWarn}`}>Changed: switch on again to approve</span> : null}
        {file.secret_like ? <span className={`${styles.tag} ${styles.tagWarn}`}>Secret masked</span> : null}
        {file.hidden_characters ? <span className={`${styles.tag} ${styles.tagWarn}`}>Hidden characters</span> : null}
        {unavailable ? <span className={styles.tag}>{file.problem_text ?? "Unavailable"}</span> : null}
        <Switch
          checked={file.state === "included"}
          label={`Give ${file.path} to agents`}
          disabled={busy || unavailable}
          onChange={onSwitch}
        />
      </div>
      {open && file.preview !== null ? (
        // The text is the project's own and untrusted: it is only ever rendered as text.
        <pre className={styles.preview}>{file.preview}</pre>
      ) : null}
    </li>
  );
}

/** The project's instruction files: which ones Cortex hands to its agents, each with its text. */
function InstructionFiles() {
  const { state } = useAgents();
  const { projectId, insights, problem, refresh, select, setInstruction, dismissProblem } = useProjects();
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    void refresh();
  }, [refresh, projectId]);

  const files = insights?.access === "readable" ? insights.instructions : [];
  const decide = async (file: InstructionDto, include: boolean) => {
    setBusy(file.path);
    try {
      await setInstruction(file, include);
    } finally {
      setBusy(null);
    }
  };

  return (
    <section className={styles.card} aria-labelledby="instruction-files">
      <div className={styles.cardHead}>
        <span className={styles.cardIcon} aria-hidden="true">
          <FileText size={16} />
        </span>
        <h2 id="instruction-files" className={styles.cardTitle}>
          Instruction files
        </h2>
        {state.projects.length > 1 ? (
          <div className={styles.pills} role="tablist" aria-label="Project of the instruction files">
            {state.projects.map((project) => (
              <button
                key={project.project_id}
                type="button"
                role="tab"
                aria-selected={project.project_id === projectId}
                className={styles.pill}
                onClick={() => select(project.project_id)}
              >
                {project.name}
              </button>
            ))}
          </div>
        ) : null}
      </div>
      <p className={styles.hint}>
        Files that are on are given to every agent of the project. A CLI may still read its own files from the folder.
      </p>
      {problem ? <ErrorNotice error={problem} onDismiss={dismissProblem} /> : null}
      {state.projects.length === 0 ? (
        <p className={styles.empty}>Connect a project to see its CLAUDE.md and AGENTS.md files.</p>
      ) : insights === null ? (
        <p className={styles.empty}>Looking at the folder…</p>
      ) : files.length === 0 ? (
        <p className={styles.empty}>No CLAUDE.md or AGENTS.md in this project.</p>
      ) : (
        <ul className={styles.list} aria-label="Instruction files">
          {files.map((file) => (
            <InstructionRow key={file.path} file={file} busy={busy === file.path} onSwitch={(include) => void decide(file, include)} />
          ))}
        </ul>
      )}
    </section>
  );
}

const IDLE_CHOICES = [
  { label: "Keep them", secs: null },
  { label: "10 min", secs: 600 },
  { label: "30 min", secs: 1800 },
  { label: "1 h", secs: 3600 },
  { label: "4 h", secs: 14_400 },
];

/** A new behaviour in plain choices; the Core checks it and says what is wrong. */
function NewBehaviour({ onClose }: { onClose: () => void }) {
  const { state } = useAgents();
  const { save } = useBehaviours();
  const [name, setName] = useState("");
  const [scope, setScope] = useState<string>("global");
  const [retries, setRetries] = useState<number | null>(null);
  const [review, setReview] = useState(false);
  const [idle, setIdle] = useState<number | null>(null);
  const [saving, setSaving] = useState(false);
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const nameId = useId();

  const submit = async () => {
    const entry: Record<string, unknown> = { name: name.trim(), scope: scope === "global" ? "global" : { project: scope } };
    if (retries !== null) entry.retry = { max_retries: retries };
    if (review) entry.review = { required: true };
    if (idle !== null) entry.idle = { release_after_secs: idle };
    setSaving(true);
    setProblem(null);
    try {
      await save(entry);
      onClose();
    } catch (reason) {
      setProblem(toErrorDto(reason));
      setSaving(false);
    }
  };

  return (
    <form
      className={styles.form}
      aria-label="New behaviour"
      onSubmit={(event) => {
        event.preventDefault();
        void submit();
      }}
    >
      <label htmlFor={nameId} className={styles.label}>
        Name
      </label>
      <input
        id={nameId}
        className={styles.input}
        value={name}
        placeholder="careful-retries"
        autoFocus
        onChange={(event) => setName(event.target.value)}
      />
      <span className={styles.label}>Applies to</span>
      <div className={styles.choices} role="radiogroup" aria-label="Applies to">
        {[{ id: "global", name: "All projects" }, ...state.projects.map((project) => ({ id: project.project_id, name: project.name }))].map(
          (choice) => (
            <button
              key={choice.id}
              type="button"
              role="radio"
              aria-checked={scope === choice.id}
              className={styles.pill}
              onClick={() => setScope(choice.id)}
            >
              {choice.name}
            </button>
          ),
        )}
      </div>
      <span className={styles.label}>Retry failed tasks</span>
      <div className={styles.choices} role="radiogroup" aria-label="Retry failed tasks">
        {[null, 0, 1, 2, 3, 5].map((count) => (
          <button
            key={String(count)}
            type="button"
            role="radio"
            aria-checked={retries === count}
            className={styles.pill}
            onClick={() => setRetries(count)}
          >
            {count === null ? "Default" : count === 0 ? "Never" : `${count}×`}
          </button>
        ))}
      </div>
      <span className={styles.label}>Release idle agents after</span>
      <div className={styles.choices} role="radiogroup" aria-label="Release idle agents after">
        {IDLE_CHOICES.map((choice) => (
          <button
            key={choice.label}
            type="button"
            role="radio"
            aria-checked={idle === choice.secs}
            className={styles.pill}
            onClick={() => setIdle(choice.secs)}
          >
            {choice.label}
          </button>
        ))}
      </div>
      <div className={styles.switchRow}>
        <span className={styles.label}>Require a review of finished tasks</span>
        <Switch checked={review} label="Require a review of finished tasks" onChange={setReview} />
      </div>
      {problem ? (
        <div className={styles.full}>
          <ErrorNotice error={problem} />
        </div>
      ) : null}
      <div className={styles.formActions}>
        <Button type="button" disabled={saving} onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" disabled={saving || name.trim() === ""}>
          {saving ? "Saving…" : "Save behaviour"}
        </Button>
      </div>
    </form>
  );
}

function BehaviourRow({
  behaviour,
  busy,
  onSwitch,
  onMenu,
}: {
  behaviour: BehaviourDto;
  busy: boolean;
  onSwitch: (enabled: boolean) => void;
  onMenu: (event: MouseEvent<HTMLLIElement>) => void;
}) {
  const { state } = useAgents();
  const scope = policyScopeLabel(behaviour.scope, state.projects, state.agents);
  return (
    <li className={styles.item} onContextMenu={onMenu} data-off={!behaviour.enabled || undefined}>
      <div className={styles.row}>
        <span className={styles.main}>
          <span className={styles.name}>{behaviour.name}</span>
          <span className={styles.meta} title={scope.title}>
            {scope.text}
          </span>
        </span>
        <span className={styles.settings}>
          {behaviour.settings.map((setting) => (
            <span key={setting.field} className={styles.tag}>
              {settingText(setting)}
            </span>
          ))}
        </span>
        <Switch checked={behaviour.enabled} label={`Behaviour ${behaviour.name}`} disabled={busy} onChange={onSwitch} />
      </div>
    </li>
  );
}

/**
 * The Behaviours screen: the project's instruction files, which Cortex hands to its agents, and the behaviours of
 * `behaviors.json`, turned on and off, added and removed here; what changes applies at once.
 */
export function BehavioursView() {
  const { behaviours, error, refresh, setEnabled, remove } = useBehaviours();
  const [adding, setAdding] = useState(false);
  const [busy, setBusy] = useState<string | null>(null);
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const [removing, setRemoving] = useState<string | null>(null);
  const menu = useContextMenu<BehaviourDto>();

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const toggle = async (name: string, enabled: boolean) => {
    setBusy(name);
    setProblem(null);
    try {
      await setEnabled(name, enabled);
    } catch (reason) {
      setProblem(toErrorDto(reason));
    } finally {
      setBusy(null);
    }
  };

  const list = behaviours?.behaviors ?? [];
  return (
    <div className={styles.area}>
      {error ? <ErrorNotice error={error} /> : null}
      <InstructionFiles />

      <section className={styles.card} aria-labelledby="behaviours-title">
        <div className={styles.cardHead}>
          <span className={styles.cardIcon} aria-hidden="true">
            <SlidersHorizontal size={16} />
          </span>
          <h2 id="behaviours-title" className={styles.cardTitle}>
            Behaviours
          </h2>
          {adding ? null : (
            <Button size="sm" className={styles.headButton} onClick={() => setAdding(true)}>
              <Plus size={14} aria-hidden="true" />
              New behaviour
            </Button>
          )}
        </div>
        <p className={styles.hint}>How agents retry, get reviewed and are released when idle. Changes apply at once.</p>
        {adding ? <NewBehaviour onClose={() => setAdding(false)} /> : null}
        {problem ? <ErrorNotice error={problem} onDismiss={() => setProblem(null)} /> : null}
        {behaviours === null ? (
          error ? null : (
            <p className={styles.empty} data-loading>
              Loading behaviours…
            </p>
          )
        ) : list.length === 0 ? (
          adding ? null : <p className={styles.empty}>No behaviours yet. Cortex uses its defaults.</p>
        ) : (
          <ul className={styles.list} aria-label="Behaviours">
            {list.map((behaviour) => (
              <BehaviourRow
                key={behaviour.name}
                behaviour={behaviour}
                busy={busy === behaviour.name}
                onSwitch={(enabled) => void toggle(behaviour.name, enabled)}
                onMenu={(event) => menu.openAt(event, behaviour)}
              />
            ))}
          </ul>
        )}
        {behaviours && behaviours.conflicts.length > 0 ? (
          <p className={styles.warning} role="status">
            <TriangleAlert size={14} aria-hidden="true" />
            {`Conflicting values for ${behaviours.conflicts.map((conflict) => conflict.field).join(", ")}: neither applies.`}
          </p>
        ) : null}
        {behaviours ? <InvalidEntries invalid={behaviours.invalid} file="behaviors.json" label="Behaviours that are not valid" /> : null}
      </section>

      {menu.open ? (
        <ContextMenu
          key={menu.open.id}
          anchor={menu.open.at}
          label={`Behaviour ${menu.open.target.name}`}
          onClose={menu.close}
          items={((target) => [
            { label: target.enabled ? "Turn off" : "Turn on", onSelect: () => void toggle(target.name, !target.enabled) },
            {
              label: "Remove",
              icon: <Trash2 size={14} aria-hidden="true" />,
              destructive: true,
              onSelect: () => setRemoving(target.name),
            },
          ])(menu.open.target)}
        />
      ) : null}
      {removing ? (
        <ConfirmDialog
          title="Remove behaviour?"
          confirmLabel="Remove"
          busyLabel="Removing…"
          destructive
          onConfirm={() => remove(removing)}
          onClose={() => setRemoving(null)}
        >
          <p>
            <strong>{removing}</strong> is removed from behaviors.json and stops applying.
          </p>
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
