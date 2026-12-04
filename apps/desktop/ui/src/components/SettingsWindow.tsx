import { useCallback, useRef, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { Cpu, LifeBuoy, Palette, TerminalSquare, UserRound, X, type LucideIcon } from "lucide-react";

import type { CoreStatusDto } from "../api/types";
import { PAGE_LABELS, type PageId } from "../navigation";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import { RuntimesView } from "./RuntimesView";
import { SettingsView } from "./SettingsView";
import styles from "./SettingsWindow.module.css";

const SECTIONS: { page: PageId; icon: LucideIcon; blurb: string }[] = [
  { page: "settings/general", icon: Palette, blurb: "Theme, cards and notices" },
  { page: "settings/models", icon: Cpu, blurb: "Default model and router" },
  { page: "settings/runtimes", icon: TerminalSquare, blurb: "The agent CLIs" },
  { page: "settings/account", icon: UserRound, blurb: "Your Cortex account" },
  { page: "settings/help", icon: LifeBuoy, blurb: "Tour and diagnostics" },
];

interface SettingsWindowProps {
  core: CoreStatusDto;
  /** The section on screen. */
  at: PageId;
  onAt: (page: PageId) => void;
  onClose: () => void;
  /** The CLIs were never set up: Runtimes offers the first-run choice. */
  firstRun: boolean;
  onFirstRunDone: () => void;
  /** Opens the guided tour over the window. */
  onOpenGuide: () => void;
}

/**
 * Settings as a window inside the window (WIT-61): it stays in place over the page, with its sections in a sidebar of
 * their own. Escape or the close button returns to the page it was opened over.
 */
export function SettingsWindow({ core, at, onAt, onClose, firstRun, onFirstRunDone, onOpenGuide }: SettingsWindowProps) {
  const close = useRef<HTMLButtonElement>(null);
  const runtimeSetup = useRuntimeSetup();
  const { preferences, openLogsFolder } = useSettings();
  useModalFocus(close, false, onClose);

  const trap = useCallback((event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Tab") return;
    const focusable = [...event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled), input, select, textarea, [tabindex='0']")];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (event.shiftKey && document.activeElement === first) {
      event.preventDefault();
      last?.focus();
    } else if (!event.shiftKey && document.activeElement === last) {
      event.preventDefault();
      first?.focus();
    }
  }, []);

  const title = PAGE_LABELS[at];

  return createPortal(
    <div className={styles.backdrop} onMouseDown={(event) => event.target === event.currentTarget && onClose()}>
      <div className={styles.dragStrip} data-tauri-drag-region aria-hidden="true" />
      <div className={styles.window} role="dialog" aria-modal="true" aria-label="Settings" onKeyDown={trap}>
        <nav className={styles.nav} aria-label="Settings sections">
          <span className={styles.navTitle}>Settings</span>
          {SECTIONS.map(({ page, icon: Icon, blurb }) => (
            <button
              key={page}
              type="button"
              className={`${styles.navItem} ${page === at ? styles.navOn : ""}`}
              aria-current={page === at ? "page" : undefined}
              data-tour={page}
              onClick={() => onAt(page)}
            >
              <span className={styles.navIcon} aria-hidden="true">
                <Icon size={15} strokeWidth={1.9} />
              </span>
              <span className={styles.navText}>
                <span>{PAGE_LABELS[page]}</span>
                <span className={styles.navBlurb}>{blurb}</span>
              </span>
            </button>
          ))}
        </nav>
        <section className={styles.content} aria-label={title}>
          <header className={styles.head}>
            <h1 className={styles.title}>{title}</h1>
            {at === "settings/runtimes" ? (
              <Button
                onClick={() => void runtimeSetup.check()}
                disabled={runtimeSetup.installing || runtimeSetup.checking || runtimeSetup.pending !== null}
              >
                Check again
              </Button>
            ) : null}
            <button ref={close} type="button" className={styles.close} aria-label="Close settings" onClick={onClose}>
              <X size={16} aria-hidden="true" />
            </button>
          </header>
          <div className={styles.body} key={at}>
            {at === "settings/general" ? <SettingsView page="general" /> : null}
            {at === "settings/models" ? <SettingsView page="models" /> : null}
            {at === "settings/account" ? <SettingsView page="account" /> : null}
            {at === "settings/runtimes" ? <RuntimesView firstRun={firstRun} onFirstRunDone={onFirstRunDone} /> : null}
            {at === "settings/help" ? (
              <div className={styles.help}>
                <div className={styles.helpCard}>
                  <LifeBuoy size={22} strokeWidth={1.6} className={styles.helpIcon} aria-hidden="true" />
                  <h2 className={styles.helpTitle}>Take the tour again</h2>
                  <p className={styles.helpText}>A two-minute walk through agents, chats and tasks.</p>
                  <Button variant="primary" onClick={onOpenGuide}>
                    Start the tour
                  </Button>
                </div>
                <div className={styles.helpCard}>
                  <TerminalSquare size={22} strokeWidth={1.6} className={styles.helpIcon} aria-hidden="true" />
                  <h2 className={styles.helpTitle}>Something went wrong?</h2>
                  <p className={styles.helpText}>
                    Cortex v{core.version}. The logs folder has what support needs to look into it.
                  </p>
                  <Button onClick={() => void openLogsFolder()} disabled={!preferences}>
                    Open logs folder
                  </Button>
                </div>
              </div>
            ) : null}
          </div>
        </section>
      </div>
    </div>,
    document.body,
  );
}
