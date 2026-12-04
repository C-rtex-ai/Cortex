import { ChevronRight, Copy, Globe, Folder, Power, Trash2, TriangleAlert, Webhook } from "lucide-react";
import { useCallback, useEffect, useState, type MouseEvent } from "react";

import { toErrorDto } from "../api/errors";
import type { CliHookDto, CliHooksDto, ErrorDto } from "../api/types";
import { RUNTIME_LOGOS } from "../runtimeLogos";
import { useHooks } from "../state/HooksProvider";
import { ConfirmDialog } from "./ConfirmDialog";
import { ContextMenu, useContextMenu } from "./ContextMenu";
import { ErrorNotice } from "./ErrorNotice";
import { Switch } from "./Switch";
import styles from "./HooksView.module.css";

const CLI_NAMES: Record<string, string> = {
  "claude-code": "Claude Code",
  codex: "Codex",
  cursor: "Cursor",
  antigravity: "Gemini",
};

function HookRow({
  hook,
  busy,
  onToggle,
  onMenu,
}: {
  hook: CliHookDto;
  busy: boolean;
  onToggle: (enabled: boolean) => void;
  onMenu: (event: MouseEvent<HTMLElement>) => void;
}) {
  const [open, setOpen] = useState(false);
  const logo = RUNTIME_LOGOS[hook.runtime];
  const cli = CLI_NAMES[hook.runtime] ?? hook.runtime;
  return (
    <li className={styles.row} data-off={!hook.enabled || undefined} onContextMenu={onMenu}>
      <div className={styles.line}>
        <button
          type="button"
          className={styles.expand}
          aria-expanded={open}
          aria-label={`${open ? "Hide" : "Show"} ${hook.event} of ${cli}`}
          onClick={() => setOpen((shown) => !shown)}
        >
          <ChevronRight size={14} className={styles.chevron} aria-hidden="true" />
          {logo ? (
            <img className={styles.logo} src={logo.src} alt="" width={18} height={18} data-mark={logo.mark || undefined} />
          ) : (
            <Webhook size={16} aria-hidden="true" />
          )}
          <span className={styles.main}>
            <span className={styles.title}>
              <span className={styles.event}>{hook.event}</span>
              {hook.matcher ? <span className={styles.matcher}>{hook.matcher}</span> : null}
            </span>
            <code className={styles.command} title={hook.commands.join("\n")}>
              {hook.commands.join(" · ") || "—"}
            </code>
          </span>
        </button>
        <span className={styles.scope} title={hook.file}>
          {hook.project === null ? <Globe size={12} aria-hidden="true" /> : <Folder size={12} aria-hidden="true" />}
          {hook.project ?? "Global"}
        </span>
        <Switch checked={hook.enabled} label={`Hook ${hook.event} of ${cli}`} disabled={busy} onChange={onToggle} />
      </div>
      {open ? (
        <div className={styles.preview}>
          <p className={styles.file}>{hook.enabled ? hook.file : `Off: Cortex keeps it out of ${hook.file}`}</p>
          <pre className={styles.json}>{hook.preview}</pre>
        </div>
      ) : null}
    </li>
  );
}

/**
 * Hooks (WIT-61): the hooks of the agent CLIs, read from their own settings files, global and per Project. A switch
 * turns one off (Cortex keeps a copy and takes it out of the file) or back on; right click also removes one.
 */
export function HooksView() {
  const client = useHooks().cli;
  const [view, setView] = useState<CliHooksDto | null>(null);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [removing, setRemoving] = useState<CliHookDto | null>(null);
  const [filter, setFilter] = useState<string>("all");
  const menu = useContextMenu<CliHookDto>();

  const change = useCallback(async (id: string | null, run: () => Promise<CliHooksDto>) => {
    setBusy(id);
    setError(null);
    try {
      setView(await run());
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setBusy(null);
    }
  }, []);

  // Opening the screen reads the files as they are now.
  useEffect(() => {
    void change(null, () => client.listCliHooks());
  }, [change, client]);

  const hooks = view?.hooks ?? [];
  const runtimes = [...new Set(hooks.map((hook) => hook.runtime))];
  const shown = filter === "all" ? hooks : hooks.filter((hook) => hook.runtime === filter);
  const toggle = (hook: CliHookDto, enabled: boolean) =>
    void change(hook.id, () => client.setCliHookEnabled(hook.id, enabled));

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} onDismiss={() => setError(null)} />
        </div>
      ) : null}
      {runtimes.length > 1 ? (
        <div className={styles.pills} role="tablist" aria-label="CLI">
          {["all", ...runtimes].map((runtime) => (
            <button
              key={runtime}
              type="button"
              role="tab"
              aria-selected={filter === runtime}
              className={styles.pill}
              onClick={() => setFilter(runtime)}
            >
              {runtime === "all" ? "All" : (CLI_NAMES[runtime] ?? runtime)}
            </button>
          ))}
        </div>
      ) : null}
      {view === null ? (
        error ? null : (
          <p className={styles.empty} data-loading>
            Reading the CLIs' hooks…
          </p>
        )
      ) : hooks.length === 0 ? (
        <div className={styles.empty}>
          <Webhook size={22} strokeWidth={1.6} aria-hidden="true" />
          <p>No hooks in Claude Code, Codex, Cursor or Gemini, globally or in your projects.</p>
        </div>
      ) : (
        <ul className={styles.list} aria-label="CLI hooks">
          {shown.map((hook) => (
            <HookRow
              key={hook.id}
              hook={hook}
              busy={busy === hook.id}
              onToggle={(enabled) => toggle(hook, enabled)}
              onMenu={(event) => menu.openAt(event, hook)}
            />
          ))}
        </ul>
      )}
      {view && view.problems.length > 0 ? (
        <ul className={styles.problems} aria-label="Files that cannot be read">
          {view.problems.map((problem) => (
            <li key={problem.file}>
              <TriangleAlert size={14} aria-hidden="true" />
              <span>
                <code>{problem.file}</code> cannot be read: {problem.problem}
              </span>
            </li>
          ))}
        </ul>
      ) : null}
      {menu.open ? (
        <ContextMenu
          key={menu.open.id}
          anchor={menu.open.at}
          label="Hook"
          onClose={menu.close}
          items={[
            {
              label: menu.open.target.enabled ? "Turn off" : "Turn on",
              icon: <Power size={14} aria-hidden="true" />,
              onSelect: () => menu.open && toggle(menu.open.target, !menu.open.target.enabled),
            },
            {
              label: "Copy command",
              icon: <Copy size={14} aria-hidden="true" />,
              disabled: menu.open.target.commands.length === 0 ? "No command" : undefined,
              onSelect: () => void navigator.clipboard?.writeText(menu.open?.target.commands.join("\n") ?? "").catch(() => {}),
            },
            {
              label: "Remove",
              icon: <Trash2 size={14} aria-hidden="true" />,
              destructive: true,
              onSelect: () => setRemoving(menu.open?.target ?? null),
            },
          ]}
        />
      ) : null}
      {removing ? (
        <ConfirmDialog
          title="Remove hook?"
          confirmLabel="Remove"
          busyLabel="Removing…"
          destructive
          onConfirm={() => change(removing.id, () => client.removeCliHook(removing.id))}
          onClose={() => setRemoving(null)}
        >
          <p>
            <strong>{removing.event}</strong>
            {removing.matcher ? ` (${removing.matcher})` : ""} is deleted from{" "}
            {removing.enabled ? removing.file : "what Cortex keeps"}. This cannot be undone.
          </p>
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
