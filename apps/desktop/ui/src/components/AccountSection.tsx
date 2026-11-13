import { Fragment, useId, useState } from "react";

import type { LinkedIdentityDto, ProviderId } from "../api/types";
import { useAccount } from "../state/AccountProvider";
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
 * shows who is signed in and with which methods, never a token. GitHub repositories are a separate permission that
 * signing in never grants, so their row always says "Not connected" here.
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
        <p className={styles.hint}>Loading…</p>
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

      <dl className={styles.facts}>
        <dt>GitHub repositories</dt>
        <dd>Not connected</dd>
      </dl>
      <p className={styles.hint}>A separate permission, asked only when you connect a repository.</p>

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
