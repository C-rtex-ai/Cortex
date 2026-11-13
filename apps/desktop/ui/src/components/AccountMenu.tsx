import { useEffect, useId, useRef, useState } from "react";

import type { ProviderId } from "../api/types";
import { useOptionalAccount } from "../state/AccountProvider";
import { ConfirmDialog } from "./ConfirmDialog";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./AccountMenu.module.css";

/** The id of Settings' My Account section, which "Manage account" brings into view. */
export const MY_ACCOUNT_ID = "settings-my-account";

const PROVIDERS: [ProviderId, string][] = [
  ["google", "Google"],
  ["github", "GitHub"],
];

/**
 * The account's photo in its circle, or the initial of `name` when there is none or it does not load. Decorative: the
 * name next to it is the label.
 */
export function AccountPhoto({ src, name }: { src: string | null; name: string | null }) {
  const [failed, setFailed] = useState<string | null>(null);
  return (
    <span className={styles.avatar} aria-hidden="true">
      {src && failed !== src ? (
        <img src={src} alt="" aria-hidden="true" onError={() => setFailed(src)} />
      ) : name ? (
        name.charAt(0).toUpperCase()
      ) : (
        "—"
      )}
    </span>
  );
}

/**
 * The account row of the sidebar footer and its popover. Signed in, it shows the account's photo and name (or its
 * email); otherwise the beta participant's name, when the beta service has it, or a dash. "Manage account" opens
 * Settings at My Account; "Sign in" and "Switch account" offer the providers; "Sign out" asks first. While a sign-in
 * waits for the browser, the row says so and the popover offers to cancel it.
 */
export function AccountMenu({ name = null, onOpenSettings }: { name?: string | null; onOpenSettings?: () => void }) {
  const account = useOptionalAccount();
  const profile = account?.account?.state === "signed_in" ? account.account.profile : null;
  const shown = profile ? (profile.displayName ?? profile.email) : name;
  const attempt = account?.attempt ?? null;
  const error = account?.error && account.error.code !== "auth.cancelled" ? account.error : null;
  // The account, when no action runs and no attempt waits for the browser: the conflicting items wait for it.
  const ready = account && !account.busy ? account : null;
  const [confirming, setConfirming] = useState(false);
  const [open, setOpen] = useState(false);
  const [view, setView] = useState<"main" | "providers">("main");
  const focusFirst = useRef(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const menuId = useId();

  useEffect(() => {
    if (!open) return;
    const onMouseDown = (event: MouseEvent) => {
      if (!root.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", onMouseDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onMouseDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  useEffect(() => {
    if (!focusFirst.current) return;
    focusFirst.current = false;
    menu.current?.querySelector<HTMLButtonElement>(`.${styles.item}`)?.focus();
  }, [view]);

  /** Swaps the popover's items, keeping the focus inside it (the focused item goes) and then on the first new one. */
  const show = (next: "main" | "providers") => () => {
    menu.current?.focus();
    focusFirst.current = true;
    setView(next);
  };

  /** Closes the popover, then runs the action. */
  const closing = (action: () => void) => () => {
    setOpen(false);
    action();
  };

  const manage = () => {
    onOpenSettings?.();
    // Settings renders with the navigation; then My Account comes into view and takes the focus.
    setTimeout(() => {
      const section = document.getElementById(MY_ACCOUNT_ID);
      section?.scrollIntoView?.({ block: "start" });
      section?.focus();
    });
  };

  const items: (readonly [string, (() => void) | null])[] =
    view === "providers"
      ? [
          ...PROVIDERS.map(([provider, label]): [string, (() => void) | null] => [
            `Continue with ${label}`,
            ready ? closing(() => void ready.signIn(provider)) : null,
          ]),
          ["Back", show("main")],
        ]
      : [
          ...(profile ? [] : ([["Sign in", ready ? show("providers") : null]] as const)),
          ["Manage account", onOpenSettings ? closing(manage) : null],
          ...(profile
            ? ([
                ["Switch account", ready ? show("providers") : null],
                ["Sign out", ready ? closing(() => setConfirming(true)) : null],
              ] as const)
            : []),
          ...(attempt && account
            ? ([
                [attempt.kind === "link" ? "Cancel linking" : "Cancel sign-in", closing(() => void account.cancel())],
              ] as const)
            : []),
        ];

  return (
    <div
      ref={root}
      className={styles.account}
      // The focus leaving the row and its menu closes it, like a click outside.
      onBlur={(event) => {
        const next = event.relatedTarget;
        if (!(next instanceof Node) || !event.currentTarget.contains(next)) setOpen(false);
      }}
    >
      <button
        ref={trigger}
        type="button"
        className={styles.trigger}
        aria-label="Account menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => {
          setView("main");
          setOpen((value) => !value);
        }}
      >
        <AccountPhoto src={profile ? (account?.avatar ?? null) : null} name={shown} />
        <span className={styles.who}>
          <span className={styles.name}>{shown ?? "—"}</span>
          <span className={styles.role}>
            {attempt ? "Finish in your browser" : error ? "Account error" : profile ? "Signed in" : "—"}
          </span>
        </span>
        <svg
          width="12"
          height="12"
          viewBox="0 0 16 16"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.5"
          strokeLinecap="round"
          strokeLinejoin="round"
          aria-hidden="true"
        >
          <path d="M4 10l4-4l4 4" />
        </svg>
      </button>
      {open ? (
        // A disclosure, not an ARIA menu. Focusable so that a click on its padding keeps the focus inside and does
        // not close it. An item that cannot run now stays in place, inert.
        <div ref={menu} className={styles.menu} id={menuId} role="group" aria-label="Account" tabIndex={-1}>
          {error && account ? <ErrorNotice error={error} onDismiss={account.dismissError} /> : null}
          {items.map(([item, action]) => (
            <button
              key={item}
              type="button"
              className={styles.item}
              aria-disabled={action ? undefined : "true"}
              onClick={action ?? undefined}
            >
              {item}
            </button>
          ))}
        </div>
      ) : null}
      {confirming && account ? (
        <ConfirmDialog
          title="Sign out?"
          confirmLabel="Sign out"
          busyLabel="Signing out…"
          onConfirm={account.signOut}
          onClose={() => setConfirming(false)}
        >
          Your projects, agents and settings stay on this computer.
        </ConfirmDialog>
      ) : null}
    </div>
  );
}
