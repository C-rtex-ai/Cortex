import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from "react";

import { toErrorDto } from "../api/errors";
import type {
  ConnectedClientDto,
  ErrorDto,
  McpNoticeDto,
  McpStatusDto,
  PendingAuthorizationDto,
} from "../api/types";
import { useMcp } from "../state/McpProvider";
import { Button } from "./Button";
import { Details, Fact } from "./Details";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./McpView.module.css";

/** Re-renders every second while `active`, so the time left of a request counts down and its age counts up. */
function useNow(active: boolean): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!active) return;
    setNow(Date.now());
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, [active]);
  return now;
}

function timeLeft(expiresAt: string, now: number): string {
  const expires = Date.parse(expiresAt);
  if (Number.isNaN(expires)) return "—";
  const seconds = Math.ceil((expires - now) / 1000);
  if (seconds <= 0) return "Expired";
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")} left`;
}

/** How long ago a request was made ("requested 12 s ago"); `null` when the instant cannot be read. */
function timeAgo(requestedAt: string, now: number): string | null {
  const requested = Date.parse(requestedAt);
  if (Number.isNaN(requested)) return null;
  const seconds = Math.max(0, Math.floor((now - requested) / 1000));
  return seconds < 60 ? `requested ${seconds} s ago` : `requested ${Math.floor(seconds / 60)} min ago`;
}

/** Local date and time of an RFC 3339 instant; the raw value stays in the tooltip. */
function formatAuthorized(value: string): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : date.toLocaleString("sv-SE");
}

function Server({ mcp, notice }: { mcp: McpStatusDto | null; notice: McpNoticeDto | null }) {
  return (
    <section className={styles.section} aria-labelledby="mcp-server">
      <div className={styles.sectionHead}>
        <h2 id="mcp-server" className={styles.sectionTitle}>
          Server
        </h2>
      </div>
      <dl className={styles.facts}>
        <dt>Status</dt>
        <dd>{mcp ? "Running" : notice ? "Not running" : "Off"}</dd>
        {mcp ? (
          <>
            <dt>Local endpoint</dt>
            <dd className={styles.value}>{mcp.endpoint}</dd>
            <dt>Public URL</dt>
            {mcp.public_url ? (
              <dd className={styles.value}>{mcp.public_url}</dd>
            ) : (
              <dd title="Only programs on this computer can connect">Local only</dd>
            )}
          </>
        ) : null}
      </dl>
      {notice ? (
        <>
          <p role="status" className={styles.warning}>
            {notice.message}.
          </p>
          <Details>
            {notice.remediation ? <Fact label="What to do">{notice.remediation}</Fact> : null}
            <Fact label="Code">{notice.code}</Fact>
          </Details>
        </>
      ) : mcp ? null : (
        <>
          <p className={styles.hint}>
            The MCP server is off, so other tools cannot connect to Cortex. Turn it on in Cortex&apos;s config file,
            then restart Cortex.
          </p>
          <Details>
            <Fact label="Setting">mcp.enabled = true in config.json</Fact>
          </Details>
        </>
      )}
    </section>
  );
}

/** Why Copy and Regenerate wait: the server refuses the token while it is off, so a copy of it would not work. */
const OFF_TOKEN = "The server refuses the user token while it is off. Turn it on to copy or regenerate it";

/**
 * The user token of local MCP clients (SEC-002). Whoever has it acts as the user, and any program the user runs can
 * read the data directory, so it is off until the user turns it on here. The file holds it sealed: Copy is the only
 * way to read it. Regenerate retires the old value at once, for every client that has it.
 */
function LocalToken() {
  const { client } = useMcp();
  const [enabled, setEnabled] = useState<boolean | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ErrorDto | null>(null);
  const [confirming, setConfirming] = useState(false);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let live = true;
    client.localTokenStatus().then(
      (status) => {
        if (live) setEnabled(status.enabled);
      },
      (reason) => {
        if (live) setError(toErrorDto(reason));
      },
    );
    return () => {
      live = false;
    };
  }, [client]);

  const run = async (action: () => Promise<{ enabled: boolean }>) => {
    setBusy(true);
    setError(null);
    setCopied(false);
    try {
      setEnabled((await action()).enabled);
    } catch (reason) {
      setError(toErrorDto(reason));
    } finally {
      setBusy(false);
      setConfirming(false);
    }
  };

  const copy = async () => {
    setError(null);
    try {
      await navigator.clipboard.writeText(await client.revealLocalToken());
      setCopied(true);
    } catch (reason) {
      setError(toErrorDto(reason));
    }
  };

  const unknown = enabled === null;
  return (
    <section className={styles.section} aria-labelledby="mcp-local-token">
      <div className={styles.sectionHead}>
        <h2 id="mcp-local-token" className={styles.sectionTitle}>
          Local clients
        </h2>
        {unknown ? null : <span className={styles.sectionCount}>{enabled ? "User token on" : "User token off"}</span>}
      </div>
      {error ? (
        <div className={styles.sectionNotice}>
          <ErrorNotice error={error} onDismiss={() => setError(null)} />
        </div>
      ) : null}
      <p className={styles.hint}>
        A local client configured with the user token acts as you, with full access to Cortex. Turn it on only for
        clients you run yourself; agents never receive it.
      </p>
      {enabled === false ? <p className={styles.hint}>{OFF_TOKEN}.</p> : null}
      <div className={styles.buttons}>
        <Button
          variant={enabled ? undefined : "primary"}
          disabled={unknown || busy}
          onClick={() => void run(() => client.setLocalTokenEnabled(!enabled))}
        >
          {enabled ? "Turn off" : "Turn on"}
        </Button>
        <Button disabled={!enabled || busy} title={enabled === false ? OFF_TOKEN : undefined} onClick={() => void copy()}>
          {copied ? "Copied" : "Copy token"}
        </Button>
        {confirming ? (
          <>
            <span className={styles.confirmText}>Clients with the old token stop working.</span>
            <Button size="sm" disabled={busy} onClick={() => setConfirming(false)}>
              Cancel
            </Button>
            <Button
              size="sm"
              className={styles.danger}
              disabled={busy}
              onClick={() => void run(() => client.regenerateLocalToken())}
            >
              {busy ? "Regenerating…" : "Confirm regenerate"}
            </Button>
          </>
        ) : (
          <Button disabled={!enabled || busy} title={enabled === false ? OFF_TOKEN : undefined} onClick={() => setConfirming(true)}>
            Regenerate
          </Button>
        )}
      </div>
    </section>
  );
}

interface RequestRowProps {
  request: PendingAuthorizationDto;
  now: number;
  deciding: "approve" | "deny" | undefined;
  /** Resolves `"mismatch"` when the Core refused the code of an approval: the row says so under the input. */
  onDecide: (request: PendingAuthorizationDto, approve: boolean, userCode?: string) => Promise<"mismatch" | undefined>;
}

/**
 * One request waiting for the user. The window never shows the code that ties the request to the browser page that
 * started it (ADR 0010): approving asks the user to type the code read there, so a look-alike request someone else
 * started cannot be approved by a click. Denying stays a single click.
 */
function RequestRow({ request, now, deciding, onDecide }: RequestRowProps) {
  const left = timeLeft(request.expires_at, now);
  const ago = timeAgo(request.requested_at, now);
  const blocked = deciding !== undefined || left === "Expired";
  const [asking, setAsking] = useState(false);
  const [code, setCode] = useState("");
  const [mismatch, setMismatch] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const inputId = useId();
  const errorId = useId();

  // After a refused code the cursor goes back to the input, with the wrong code selected to be typed over.
  useEffect(() => {
    if (!mismatch) return;
    input.current?.focus();
    input.current?.select();
  }, [mismatch]);

  const cancel = () => {
    setAsking(false);
    setCode("");
    setMismatch(false);
  };

  const confirm = async (event: FormEvent) => {
    event.preventDefault();
    if (blocked || code.trim() === "") return;
    setMismatch(false);
    if ((await onDecide(request, true, code)) === "mismatch") setMismatch(true);
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "Escape" && deciding === undefined) cancel();
  };

  return (
    <div role="group" aria-label={`Authorization request from ${request.client_name}`} className={styles.request}>
      <div className={styles.requestInfo}>
        <span className={styles.clientName} title={request.client_name}>
          {request.client_name}
        </span>
        <span className={styles.meta}>
          Returns to <span className={styles.host}>{request.redirect_host}</span>
        </span>
        {/* ADR 0010: an approved client acts as the user, with no narrower scope (M4). */}
        <span className={styles.meta}>Gets full access to Cortex as you</span>
      </div>
      <div className={styles.requestActions}>
        <div className={styles.timing}>
          {ago ? (
            <span className={styles.timeLeft} title={request.requested_at}>
              {ago}
            </span>
          ) : null}
          <span className={styles.timeLeft} title={request.expires_at}>
            {left}
          </span>
        </div>
        <div className={styles.buttons}>
          <Button disabled={blocked} onClick={() => void onDecide(request, false)}>
            {deciding === "deny" ? "Denying…" : "Deny"}
          </Button>
          {asking ? null : (
            <Button variant="primary" disabled={blocked} onClick={() => setAsking(true)}>
              Approve
            </Button>
          )}
        </div>
      </div>
      {asking ? (
        <form className={styles.codeForm} onSubmit={(event) => void confirm(event)} onKeyDown={onKeyDown}>
          <label htmlFor={inputId} className={styles.codeLabel}>
            Code shown in your browser
          </label>
          <div className={styles.codeRow}>
            <input
              id={inputId}
              ref={input}
              type="text"
              className={styles.codeInput}
              value={code}
              placeholder="XXXX-XXXX"
              maxLength={9}
              autoFocus
              autoComplete="off"
              spellCheck={false}
              aria-invalid={mismatch}
              aria-describedby={mismatch ? errorId : undefined}
              onChange={(event) => {
                setCode(event.target.value);
                setMismatch(false);
              }}
            />
            <Button disabled={deciding !== undefined} onClick={cancel}>
              Cancel
            </Button>
            <Button type="submit" variant="primary" disabled={blocked || code.trim() === ""}>
              {deciding === "approve" ? "Approving…" : "Confirm"}
            </Button>
          </div>
          {mismatch ? (
            <p id={errorId} role="alert" className={styles.codeError}>
              The code does not match this request. Use the code shown on the browser page where you started the
              connection.
            </p>
          ) : null}
        </form>
      ) : null}
    </div>
  );
}

interface ClientRowProps {
  client: ConnectedClientDto;
  confirming: boolean;
  revoking: boolean;
  onAsk: () => void;
  onCancel: () => void;
  onConfirm: () => void;
}

function ClientRow({ client, confirming, revoking, onAsk, onCancel, onConfirm }: ClientRowProps) {
  const hosts = client.redirect_hosts.join(", ");
  return (
    <div role="row" className={`${styles.row} ${styles.data}`}>
      <span role="cell" className={styles.clientName} title={client.client_name}>
        {client.client_name}
      </span>
      <span role="cell" className={styles.host} title={hosts}>
        {hosts || "—"}
      </span>
      <span role="cell" title={client.authorized_at}>
        {formatAuthorized(client.authorized_at)}
      </span>
      <span role="cell" className={styles.rowActions}>
        {confirming || revoking ? (
          <>
            {/* The row already names the client; the question stays short so the row fits. */}
            <span className={styles.confirmText} title={`Revoke access of ${client.client_name}?`}>
              Revoke access?
            </span>
            <Button size="sm" disabled={revoking} onClick={onCancel}>
              Cancel
            </Button>
            <Button size="sm" className={styles.danger} disabled={revoking} onClick={onConfirm}>
              {revoking ? "Revoking…" : "Confirm revoke"}
            </Button>
          </>
        ) : (
          <Button size="sm" onClick={onAsk}>
            Revoke
          </Button>
        )}
      </span>
    </div>
  );
}

/** The MCP screen body: the server's addresses, the requests waiting for the user, and the clients already approved. */
export function McpView({ mcp, notice = null }: { mcp: McpStatusDto | null; notice?: McpNoticeDto | null }) {
  const { pending, clients, error, refresh, decide, revoke } = useMcp();
  const [deciding, setDeciding] = useState<Record<string, "approve" | "deny">>({});
  const [decisionError, setDecisionError] = useState<ErrorDto | null>(null);
  const [confirming, setConfirming] = useState<string | null>(null);
  const [revoking, setRevoking] = useState<string | null>(null);
  const [revokeError, setRevokeError] = useState<ErrorDto | null>(null);
  const now = useNow((pending?.length ?? 0) > 0);

  // Opening the screen shows what the Core has now, not what it had at the last event.
  useEffect(() => {
    void refresh();
  }, [refresh]);

  // A request that ran out of time is gone from the Core: read the list again once.
  const expired = (pending ?? []).filter((request) => Date.parse(request.expires_at) <= now).length;
  useEffect(() => {
    if (expired > 0) void refresh();
  }, [expired, refresh]);

  const onDecide = async (
    request: PendingAuthorizationDto,
    approve: boolean,
    userCode?: string,
  ): Promise<"mismatch" | undefined> => {
    setDecisionError(null);
    setDeciding((held) => ({ ...held, [request.request_id]: approve ? "approve" : "deny" }));
    try {
      await decide(request.request_id, approve, userCode);
    } catch (reason) {
      const failure = toErrorDto(reason);
      // A wrong code is the row's to show, under its input; anything else is the section's.
      if (approve && failure.code === "oauth.code_mismatch") return "mismatch";
      setDecisionError(failure);
    } finally {
      setDeciding((held) => {
        const { [request.request_id]: _done, ...rest } = held;
        return rest;
      });
    }
    return undefined;
  };

  const onRevoke = async (client: ConnectedClientDto) => {
    setRevokeError(null);
    setRevoking(client.client_id);
    try {
      await revoke(client.client_id);
    } catch (reason) {
      setRevokeError(toErrorDto(reason));
    } finally {
      setRevoking(null);
      setConfirming(null);
    }
  };

  return (
    <div className={styles.area}>
      {error ? (
        <div className={styles.notice}>
          <ErrorNotice error={error} />
        </div>
      ) : null}
      <Server mcp={mcp} notice={notice} />
      {mcp ? <LocalToken /> : null}

      <section className={styles.section} aria-labelledby="mcp-requests">
        <div className={styles.sectionHead}>
          <h2 id="mcp-requests" className={styles.sectionTitle}>
            Authorization requests
          </h2>
          {pending ? <span className={styles.sectionCount}>{`${pending.length} pending`}</span> : null}
        </div>
        {decisionError ? (
          <div className={styles.sectionNotice}>
            <ErrorNotice error={decisionError} onDismiss={() => setDecisionError(null)} />
          </div>
        ) : null}
        {pending === null ? (
          error ? null : (
            <p className={styles.empty} data-loading>Loading requests…</p>
          )
        ) : pending.length === 0 ? (
          <p className={styles.empty}>No authorization requests. They appear here when a remote client asks to connect.</p>
        ) : (
          <>
            {pending.length > 1 ? (
              <p role="status" className={styles.warning}>
                More than one request is waiting. Approve only the one whose code your browser shows; deny the others.
              </p>
            ) : null}
            <div className={styles.requests}>
              {pending.map((request) => (
                <RequestRow
                  key={request.request_id}
                  request={request}
                  now={now}
                  deciding={deciding[request.request_id]}
                  onDecide={onDecide}
                />
              ))}
            </div>
          </>
        )}
      </section>

      <section className={styles.section} aria-labelledby="mcp-clients">
        <div className={styles.sectionHead}>
          <h2 id="mcp-clients" className={styles.sectionTitle}>
            Connected clients
          </h2>
          {clients ? <span className={styles.sectionCount}>{`${clients.length} connected`}</span> : null}
        </div>
        {revokeError ? (
          <div className={styles.sectionNotice}>
            <ErrorNotice error={revokeError} onDismiss={() => setRevokeError(null)} />
          </div>
        ) : null}
        {clients === null ? (
          error ? null : (
            <p className={styles.empty} data-loading>Loading clients…</p>
          )
        ) : clients.length === 0 ? (
          <p className={styles.empty}>No connected clients. A client is listed here after you approve it.</p>
        ) : (
          <div role="table" aria-label="Connected clients">
            <div role="row" className={`${styles.row} ${styles.head}`}>
              {["Client", "Returns to", "Authorized", ""].map((name, index) => (
                <span key={index} role="columnheader">
                  {name}
                </span>
              ))}
            </div>
            {clients.map((client) => (
              <ClientRow
                key={client.client_id}
                client={client}
                confirming={confirming === client.client_id}
                revoking={revoking === client.client_id}
                onAsk={() => setConfirming(client.client_id)}
                onCancel={() => setConfirming(null)}
                onConfirm={() => void onRevoke(client)}
              />
            ))}
          </div>
        )}
      </section>
    </div>
  );
}
