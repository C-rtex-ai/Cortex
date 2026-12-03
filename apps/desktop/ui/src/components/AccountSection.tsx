import { Fragment, useId, useState } from "react";

import type { LinkedIdentityDto, ProviderId } from "../api/types";
import { useAccount } from "../state/AccountProvider";
import { useGitHub } from "../state/GitHubProvider";
import { AccountPhoto } from "./AccountMenu";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./SettingsView.module.css";

const PROVIDERS: ProviderId[] = ["google", "github"];
const PROVIDER_NAMES: Record<ProviderId, string> = { google: "Google", github: "GitHub" };

type Confirming =
  | { kind: "link"; provider: ProviderId }
  | { kind: "unlink"; identity: LinkedIdentityDto }
  | { kind: "sign_out" };

/**
 * The "My Account" part of Settings (Session 02). Signing in is optional; the browser does the signing in, and this
 * shows who is signed in and with which methods, never a token. GitHub repositories are a separate connection that
 * signing in never grants (`GitHubBlock`): it starts only after the person reads the consent.
 */
export function AccountSection() {
  const { account, avatar, loaded, error, attempt, busy, signIn, link, cancel, unlink, signOut, retry, dismissError } =
    useAccount();
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const lastMethodId = useId();
  const profile = account?.state === "signed_in" ? account.profile : null;
  const identities = profile?.identities ?? [];

  return (
    <>
      {error?.code === "auth.cancelled" ? (
        <p className={styles.text} role="status">
          Cancelled. Nothing changed.
        </p>
      ) : error ? (
        <ErrorNotice error={error} onDismiss={dismissError} />
      ) : null}

      {account === null && !loaded ? (
        <p className={styles.hint} data-loading>Loading…</p>
      ) : profile ? (
        <>
          <dl className={styles.facts}>
            <dt>Name</dt>
            <dd>
              <AccountPhoto src={avatar} name={profile.displayName ?? profile.email} /> {profile.displayName ?? "—"}
            </dd>
            <dt>Email</dt>
            <dd>{profile.email ?? "—"}</dd>
          </dl>
          <h3 className={styles.title}>Sign-in methods</h3>
          <dl className={styles.facts}>
            {identities.map((identity) => (
              <Fragment key={identity.id}>
                <dt>{PROVIDER_NAMES[identity.provider]}</dt>
                <dd>
                  {identity.email ?? "—"}{" "}
                  <Button
                    size="sm"
                    disabled={busy || identities.length === 1}
                    aria-describedby={identities.length === 1 ? lastMethodId : undefined}
                    onClick={() => setConfirming({ kind: "unlink", identity })}
                  >
                    Unlink {PROVIDER_NAMES[identity.provider]}
                  </Button>
                </dd>
              </Fragment>
            ))}
          </dl>
          {identities.length === 1 ? (
            <p id={lastMethodId} className={styles.hint}>
              Your only sign-in method cannot be unlinked. Link another one first.
            </p>
          ) : null}
          <div className={styles.actions}>
            {PROVIDERS.filter((provider) => !identities.some((identity) => identity.provider === provider)).map(
              (provider) => (
                <Button key={provider} size="sm" disabled={busy} onClick={() => setConfirming({ kind: "link", provider })}>
                  Link {PROVIDER_NAMES[provider]}
                </Button>
              ),
            )}
            <Button size="sm" disabled={busy} onClick={() => setConfirming({ kind: "sign_out" })}>
              Sign out
            </Button>
          </div>
          {account?.remembered ? null : (
            <p className={styles.warning} role="status">
              This computer cannot keep your sign-in safely, so it lasts only until Cortex closes.
            </p>
          )}
        </>
      ) : (
        <>
          {account?.expired ? (
            <p className={styles.warning} role="status">
              Your sign-in expired. Sign in again to use your account.
            </p>
          ) : null}
          {/* A failed read leaves the account unknown: signing in still works, and Retry reads it again. */}
          {account ? <p className={styles.text}>Not signed in.</p> : null}
          <p className={styles.hint}>Optional. Projects and agents work without an account.</p>
          <div className={styles.actions}>
            {PROVIDERS.map((provider) => (
              <Button key={provider} disabled={busy} onClick={() => void signIn(provider)}>
                Sign in with {PROVIDER_NAMES[provider]}
              </Button>
            ))}
            {account ? null : (
              <Button disabled={busy} onClick={() => void retry()}>
                Retry
              </Button>
            )}
          </div>
        </>
      )}

      {attempt ? (
        <div className={styles.warning} role="status">
          {attempt.kind === "sign_in" ? "Finish signing in in your browser." : "Finish linking in your browser."}
          <div className={styles.actions}>
            <Button size="sm" onClick={() => void cancel()}>
              Cancel
            </Button>
          </div>
        </div>
      ) : null}

      <GitHubBlock />

      {confirming?.kind === "link" ? (
        <ConfirmDialog
          title={`Link ${PROVIDER_NAMES[confirming.provider]}?`}
          confirmLabel="Link"
          busyLabel="Linking…"
          // Not awaited: the waiting state, with its Cancel, shows while the browser is open.
          onConfirm={() => void link(confirming.provider)}
          onClose={() => setConfirming(null)}
        >
          Cortex opens your browser. Afterwards you can also sign in with {PROVIDER_NAMES[confirming.provider]}.
        </ConfirmDialog>
      ) : confirming?.kind === "unlink" ? (
        <ConfirmDialog
          title={`Unlink ${PROVIDER_NAMES[confirming.identity.provider]}?`}
          confirmLabel="Unlink"
          busyLabel="Unlinking…"
          destructive
          onConfirm={() => unlink(confirming.identity.id)}
          onClose={() => setConfirming(null)}
        >
          You can no longer sign in with {PROVIDER_NAMES[confirming.identity.provider]}. You can link it again later.
        </ConfirmDialog>
      ) : confirming?.kind === "sign_out" ? (
        <ConfirmDialog
          title="Sign out?"
          confirmLabel="Sign out"
          busyLabel="Signing out…"
          onConfirm={signOut}
          onClose={() => setConfirming(null)}
        >
          Your projects, agents and settings stay on this computer.
        </ConfirmDialog>
      ) : null}
    </>
  );
}

/** What a connection asks GitHub for, in the words of the consent; the permissions are the Core's. */
function permissionText(permissions: { name: string; level: string }[]): string {
  return permissions.map((permission) => `${permission.name} — ${permission.level}`).join(", ");
}

/**
 * The GitHub connection (Session 06): not connected, waiting for the person at GitHub, connected, or expired. The
 * consent comes before any call to GitHub, and the code the person types at GitHub shows only while waiting.
 */
function GitHubBlock() {
  const {
    github,
    loading,
    error,
    attempt,
    busy,
    revokePending,
    askConsent,
    closeConsent,
    connect,
    cancel,
    disconnect,
    retry,
    dismissError,
    openPage,
  } = useGitHub();
  const [disconnecting, setDisconnecting] = useState(false);
  const permissions = permissionText(github?.permissions ?? []);

  let content = null;
  if (attempt.step === "waiting") {
    content = (
      <div className={styles.warning} role="status">
        <p className={styles.text}>Cortex opened GitHub in your browser. Enter this code there.</p>
        <p className={styles.code}>{attempt.prompt.user_code}</p>
        <p className={`${styles.text} ${styles.value}`}>{attempt.prompt.verification_uri}</p>
        <div className={styles.actions}>
          <Button size="sm" onClick={() => void cancel()}>
            Cancel
          </Button>
        </div>
      </div>
    );
  } else if (loading) {
    content = null;
  } else if (github === null) {
    // A failed read leaves the connection unknown: Retry reads it again.
    content = (
      <div className={styles.actions}>
        <Button disabled={busy} onClick={() => void retry()}>
          Retry
        </Button>
      </div>
    );
  } else if (github.state === "connected") {
    content = (
      <>
        <dl className={styles.facts}>
          <dt>Account</dt>
          <dd>{github.login ?? "—"}</dd>
          <dt>Remembered</dt>
          <dd>{github.remembered ? "Yes, kept sealed for the next run" : "No, only until Cortex closes"}</dd>
          {permissions ? (
            <>
              <dt>Permission</dt>
              <dd>{permissions}</dd>
            </>
          ) : null}
        </dl>
        <div className={styles.actions}>
          <Button size="sm" disabled={busy} onClick={() => void openPage("install")}>
            Choose repositories on GitHub
          </Button>
          <Button size="sm" disabled={busy} onClick={() => setDisconnecting(true)}>
            Disconnect
          </Button>
        </div>
      </>
    );
  } else {
    content = (
      <>
        {github.state === "expired" ? (
          <p className={styles.warning} role="status">
            GitHub no longer accepts the saved authorization.
          </p>
        ) : (
          <p className={styles.text}>Not connected.</p>
        )}
        {revokePending ? (
          <p className={styles.hint}>
            Cortex forgot the authorization on this computer. It stands at GitHub until you revoke it there.
          </p>
        ) : null}
        <div className={styles.actions}>
          <Button disabled={busy} onClick={askConsent}>
            {github.state === "expired" ? "Reconnect" : "Connect GitHub repositories"}
          </Button>
          {revokePending ? (
            <Button disabled={busy} onClick={() => void openPage("revoke")}>
              Open GitHub to revoke
            </Button>
          ) : null}
        </div>
      </>
    );
  }

  return (
    <div className={styles.subsection}>
      <h3 className={styles.title}>GitHub repositories</h3>
      <p className={styles.hint}>Signing in with GitHub does not give Cortex access to repositories.</p>
      {error?.code === "github.cancelled" ? (
        <p className={styles.text} role="status">
          Cancelled. Nothing changed.
        </p>
      ) : error?.code === "github.not_configured" ? (
        <p className={styles.warning} role="status">
          This build of Cortex has no GitHub App yet, so it cannot connect to GitHub repositories.
        </p>
      ) : error ? (
        <ErrorNotice error={error} onDismiss={dismissError} />
      ) : null}
      {error?.code === "github.in_progress" && attempt.step === "idle" ? (
        // A connection this window lost track of still holds the code: Cancel ends it.
        <div className={styles.actions}>
          <Button size="sm" onClick={() => void cancel()}>
            Cancel the waiting connection
          </Button>
        </div>
      ) : null}
      {content}
      {attempt.step === "consenting" ? (
        <ConfirmDialog
          title="Connect GitHub?"
          confirmLabel="Continue"
          busyLabel="Connecting…"
          // Resolves once GitHub gave the code; the waiting state, with its Cancel, shows while the browser is open.
          onConfirm={connect}
          onClose={closeConsent}
        >
          <p>Cortex asks GitHub for read-only access to the names and branches of the repositories you choose.</p>
          <ul className={styles.points}>
            {permissions ? <li>{`Permission asked: ${permissions}`}</li> : null}
            <li>Nothing is written to GitHub.</li>
            <li>No code is read from GitHub, and nothing is cloned.</li>
            <li>You can disconnect any time.</li>
          </ul>
        </ConfirmDialog>
      ) : null}
      {disconnecting ? (
        <ConfirmDialog
          title="Disconnect GitHub?"
          confirmLabel="Disconnect"
          busyLabel="Disconnecting…"
          destructive
          onConfirm={disconnect}
          onClose={() => setDisconnecting(false)}
        >
          <p>Your local checkouts, projects and links are not touched. Cortex forgets the authorization on this computer.</p>
          <p>It stays at GitHub until you revoke it there too: Cortex can open that page for you afterwards.</p>
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
