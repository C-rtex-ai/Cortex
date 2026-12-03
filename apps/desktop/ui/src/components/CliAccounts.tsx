import { useCallback, useEffect, useState, type FormEvent } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { AgentDto, CliAccountDto, CliAccountSettingsDto, CliAccountsDto, ErrorDto } from "../api/types";
import { useAgents } from "../state/AgentsProvider";
import { formatRemaining, formatReset } from "../usageFormat";
import fieldStyles from "./AddAgentDialog.module.css";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import styles from "./CliAccounts.module.css";

/** How often the page reads the accounts again: a sign-in ends in the CLI's own window, not here. */
export const CLI_ACCOUNTS_POLL_MS = 5000;

/** The Core writes its reasons for the Orchestrator too, with RFC 3339 times; a person reads local ones. */
const localTimes = (reason: string) =>
  reason.replace(/\d{4}-\d\d-\d\dT[\d:.]+(?:Z|[+-]\d\d:\d\d)/g, (time) => new Date(time).toLocaleString());

const AUTH_LABELS: Record<CliAccountDto["auth_state"], string> = {
  signed_in: "Signed in",
  expired: "Signed in · token to renew",
  signed_out: "Not signed in",
  login_required: "Sign in again",
  api_key: "API key",
  unknown: "Sign-in unknown",
};

type Run = (call: () => Promise<CliAccountsDto>) => Promise<void>;

/**
 * The accounts of Claude Code and Codex (ADR 0059): several logins of the person's own per CLI, their quota, which one
 * new sessions start on and which agent is tied to which. Nothing is shown for a Core that manages no accounts.
 */
export function CliAccounts({ client }: { client: CortexClient }) {
  const { state } = useAgents();
  const [view, setView] = useState<CliAccountsDto | null>(null);
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const [checking, setChecking] = useState(false);
  const [removing, setRemoving] = useState<CliAccountDto | null>(null);

  const run = useCallback<Run>(async (call) => {
    setProblem(null);
    try {
      setView(await call());
    } catch (caught) {
      setProblem(toErrorDto(caught));
    }
  }, []);

  useEffect(() => {
    let open = true;
    // A read that fails keeps what is on screen; the next one tries again.
    const read = () =>
      client.listCliAccounts().then(
        (accounts) => open && setView(accounts),
        () => undefined,
      );
    void read();
    const timer = window.setInterval(() => void read(), CLI_ACCOUNTS_POLL_MS);
    return () => {
      open = false;
      window.clearInterval(timer);
    };
  }, [client]);

  if (!view || view.runtimes.length === 0) return null;

  const check = async () => {
    setChecking(true);
    await run(() => client.refreshCliAccounts(null));
    setChecking(false);
  };

  return (
    <section className={styles.accounts} aria-label="Accounts">
      <div className={styles.toolbar}>
        <p className={styles.note}>
          Several logins of your own per CLI. Each session starts on an account with room; an idle agent moves before a
          limit, and a running turn is never interrupted.
        </p>
        {view.accounts.length > 0 ? (
          <Button size="sm" disabled={checking} onClick={() => void check()}>
            {checking ? "Checking…" : "Check quotas"}
          </Button>
        ) : null}
      </div>
      {problem ? (
        <p className={styles.error} role="alert">
          {problem.message}
          {problem.remediation ? `. ${problem.remediation}` : ""}
        </p>
      ) : null}
      {view.accounts.length > 0 ? (
        <Settings settings={view.settings} onSave={(settings) => void run(() => client.setCliAccountSettings(settings))} />
      ) : null}
      {view.runtimes.map((runtimeId) => (
        <RuntimeAccounts
          key={runtimeId}
          client={client}
          run={run}
          runtimeId={runtimeId}
          name={state.runtimes.find((runtime) => runtime.runtime_id === runtimeId)?.display_name ?? runtimeId}
          accounts={view.accounts.filter((account) => account.runtime_id === runtimeId)}
          agents={state.agents.filter((agent) => agent.runtime_id === runtimeId)}
          onRemove={setRemoving}
        />
      ))}
      {removing ? (
        <ConfirmDialog
          title={`Remove the account ${removing.label}?`}
          confirmLabel="Remove account"
          busyLabel="Removing…"
          destructive
          onConfirm={() => run(() => client.removeCliAccount(removing.account_id))}
          onClose={() => setRemoving(null)}
        >
          <p>
            Cortex deletes the folder where this account is signed in, with its history. The account itself and your usual
            login stay as they are.
          </p>
        </ConfirmDialog>
      ) : null}
    </section>
  );
}

function Settings({ settings, onSave }: { settings: CliAccountSettingsDto; onSave: (s: CliAccountSettingsDto) => void }) {
  const [threshold, setThreshold] = useState(String(settings.threshold_pct));
  useEffect(() => setThreshold(String(settings.threshold_pct)), [settings.threshold_pct]);

  const saveThreshold = (event: FormEvent) => {
    event.preventDefault();
    const value = Number(threshold);
    if (threshold.trim() && value !== settings.threshold_pct) onSave({ ...settings, threshold_pct: value });
  };

  return (
    <form className={styles.settings} onSubmit={saveThreshold} noValidate>
      <label>
        <input
          type="checkbox"
          checked={settings.auto_switch}
          onChange={(event) => onSave({ ...settings, auto_switch: event.target.checked })}
        />
        Switch accounts automatically
      </label>
      <label>
        Switch at
        <input
          className={`${fieldStyles.input} ${styles.threshold}`}
          type="number"
          min={50}
          max={100}
          value={threshold}
          onChange={(event) => setThreshold(event.target.value)}
          onBlur={saveThreshold}
        />
        % used
      </label>
    </form>
  );
}

function RuntimeAccounts({
  client,
  run,
  runtimeId,
  name,
  accounts,
  agents,
  onRemove,
}: {
  client: CortexClient;
  run: Run;
  runtimeId: string;
  name: string;
  accounts: CliAccountDto[];
  agents: AgentDto[];
  onRemove: (account: CliAccountDto) => void;
}) {
  const [label, setLabel] = useState("");
  const [adding, setAdding] = useState(false);

  const add = async (event: FormEvent) => {
    event.preventDefault();
    if (!label.trim() || adding) return;
    setAdding(true);
    await run(async () => {
      const added = await client.addCliAccount(runtimeId, label.trim());
      setLabel("");
      return added;
    });
    setAdding(false);
  };

  return (
    <section className={styles.runtime} aria-label={`${name} accounts`}>
      <h2 className={styles.title}>{name} accounts</h2>
      {accounts.length > 0 ? (
        <ul className={styles.list}>
          {accounts.map((account) => (
            <AccountCard
              key={account.account_id}
              client={client}
              run={run}
              account={account}
              agents={agents}
              onRemove={() => onRemove(account)}
            />
          ))}
        </ul>
      ) : (
        <p className={styles.note}>
          Adding one opens {name}'s own sign-in window. The login you use today stays as it is.
        </p>
      )}
      <form className={styles.row} onSubmit={add}>
        <input
          className={`${fieldStyles.input} ${styles.label}`}
          aria-label={`Name of a new ${name} account`}
          placeholder="Account name, such as Work"
          maxLength={60}
          value={label}
          onChange={(event) => setLabel(event.target.value)}
        />
        <Button size="sm" type="submit" disabled={!label.trim() || adding}>
          Add account
        </Button>
      </form>
      {accounts.length > 0 && agents.length > 0 ? (
        <ul className={styles.pins} aria-label={`${name} agents`}>
          {agents.map((agent) => (
            <li key={agent.agent_id}>
              <label className={styles.row}>
                <span className={styles.agent}>{agent.display_name}</span>
                <select
                  className={`${fieldStyles.input} ${styles.label}`}
                  aria-label={`Account of ${agent.display_name}`}
                  value={accounts.find((account) => account.pinned_agent_ids.includes(agent.agent_id))?.account_id ?? ""}
                  onChange={(event) => void run(() => client.pinCliAccount(agent.agent_id, event.target.value || null))}
                >
                  <option value="">Automatic</option>
                  {accounts.map((account) => (
                    <option key={account.account_id} value={account.account_id}>
                      Always {account.label}
                    </option>
                  ))}
                </select>
              </label>
            </li>
          ))}
        </ul>
      ) : null}
    </section>
  );
}

function AccountCard({
  client,
  run,
  account,
  agents,
  onRemove,
}: {
  client: CortexClient;
  run: Run;
  account: CliAccountDto;
  agents: AgentDto[];
  onRemove: () => void;
}) {
  const now = Date.now();
  const running = agents.filter((agent) => account.agent_ids.includes(agent.agent_id));
  return (
    <li className={styles.card} aria-label={account.label}>
      <div className={styles.head}>
        <h3 className={styles.name}>{account.label}</h3>
        <span className={styles.meta}>
          {[account.email, account.plan, AUTH_LABELS[account.auth_state]].filter(Boolean).join(" · ")}
        </span>
        {account.selected ? <span className={styles.badge}>Selected</span> : null}
        {account.next ? <span className={styles.badge}>Next session</span> : null}
      </div>
      {account.unavailable_reason ? (
        <p className={styles.warning}>Unavailable: {localTimes(account.unavailable_reason)}.</p>
      ) : null}
      {account.windows.length > 0 ? (
        <ul className={styles.windows}>
          {account.windows.map((window) => (
            <li key={window.label}>
              <span>
                {window.label}: <strong>{formatRemaining(window.remaining_percent)} left</strong>
              </span>
              <span className={styles.reset}>{formatReset(window.resets_at, now)}</span>
            </li>
          ))}
        </ul>
      ) : null}
      {account.quota_error ? <p className={styles.note}>Quota not read: {account.quota_error}</p> : null}
      {running.length > 0 ? (
        <p className={styles.note}>Running: {running.map((agent) => agent.display_name).join(", ")}</p>
      ) : null}
      <div className={styles.row}>
        {!account.selected && account.enabled ? (
          <Button size="sm" onClick={() => void run(() => client.selectCliAccount(account.account_id))}>
            Use for new sessions
          </Button>
        ) : null}
        {!account.default_login ? (
          <Button size="sm" onClick={() => void run(() => client.signInCliAccount(account.account_id))}>
            Sign in
          </Button>
        ) : null}
        <Button
          size="sm"
          onClick={() => void run(() => client.setCliAccountEnabled(account.account_id, !account.enabled))}
        >
          {account.enabled ? "Turn off" : "Turn on"}
        </Button>
        {!account.default_login ? (
          <Button size="sm" onClick={onRemove}>
            Remove
          </Button>
        ) : null}
      </div>
    </li>
  );
}
