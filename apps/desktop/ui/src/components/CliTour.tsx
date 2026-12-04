import { useEffect, useId, useRef, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";

import type { GuideActionKind } from "../onboarding/model";
import { allInPlace, tourScreens } from "../onboarding/cliTour";
import { plainError } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useOnboarding } from "../state/OnboardingProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { trapFocus, useModalFocus } from "./AddAgentDialog";
import styles from "./CliTour.module.css";
import { TourArt } from "./TourArt";
import { TourQuestion } from "./TourQuestion";
import { WindowControls } from "./WindowControls";

/** How long the pieces of a step take to leave, with their stagger, before the next step comes in. */
const LEAVE_MS = 320;

function prefersReducedMotion(): boolean {
  return typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
}

const piece = (order: number) => ({ "--n": order }) as CSSProperties;

function Chevron({ direction }: { direction: "left" | "right" }) {
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={direction === "right" ? "M7 3.5 12.5 9 7 14.5" : "M11 3.5 5.5 9 11 14.5"} />
    </svg>
  );
}

function Tick() {
  return (
    <svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M3.5 9.5 7.5 13.5 14.5 5" />
    </svg>
  );
}

/**
 * The tour: one step on the whole window, with its picture, a short title and sentence, the button that goes on and,
 * when it makes sense, one to leave it for later. It reads what Cortex has seen (`tourScreens`), so a step is never
 * shown as done because a button was pressed, and the button of a step still to do opens the real screen or dialog.
 * Closing it, with Escape or the cross, changes nothing; only finishing or skipping the tour does.
 */
export function CliTour({
  at,
  onAt,
  onClose,
  onAction,
}: {
  /** The screen the tour opens on, so a person who went to do a step comes back to it. */
  at: number;
  onAt: (index: number) => void;
  onClose: () => void;
  onAction: (kind: GuideActionKind) => void;
}) {
  const { onboarding, update, pending, error, dismissError } = useOnboarding();
  const { setup } = useRuntimeSetup();
  const { state } = useAgents();
  const screens = tourScreens(onboarding, { setup, agents: state.loaded ? state.agents : null });
  const last = screens.length - 1;
  const [shown, setShown] = useState(Math.min(Math.max(at, 0), last));
  const [direction, setDirection] = useState<1 | -1>(1);
  const [leaving, setLeaving] = useState<{ to: number; direction: 1 | -1 } | null>(null);
  const [failed, setFailed] = useState(false);
  const titleId = useId();
  const descriptionId = useId();
  const grainId = `${useId().replace(/:/g, "")}-grain`;
  const primaryButton = useRef<HTMLButtonElement>(null);
  useModalFocus(primaryButton, false, onClose);

  useEffect(() => {
    primaryButton.current?.focus();
  }, [shown]);

  useEffect(() => {
    if (!leaving) return;
    const timer = setTimeout(() => {
      setDirection(leaving.direction);
      setShown(leaving.to);
      setLeaving(null);
    }, LEAVE_MS);
    return () => clearTimeout(timer);
  }, [leaving]);

  const go = (to: number) => {
    if (leaving || to < 0 || to > last || to === shown) return;
    const way = to > shown ? 1 : -1;
    setFailed(false);
    dismissError();
    onAt(to);
    if (prefersReducedMotion()) {
      setDirection(way);
      setShown(to);
    } else {
      setLeaving({ to, direction: way });
    }
  };

  const screen = screens[shown];
  const target = leaving ? leaving.to : shown;
  const partOpen = onboarding?.parts.guide === "open";
  const everythingInPlace = allInPlace(screens);

  /** Ends the tour after the Core kept it; when it could not, the tour stays and says why. */
  const settle = async (kind: "finish_part" | "skip_part") => {
    setFailed(false);
    if (await update({ kind, part: "guide" })) {
      onAt(0);
      onClose();
    } else {
      setFailed(true);
    }
  };

  const primary =
    screen.id === "welcome"
      ? { label: "Start the tour", icon: "next", run: () => go(1) }
      : screen.id === "ready"
        ? everythingInPlace && partOpen
          ? { label: "Finish the tour", icon: "done", run: () => settle("finish_part") }
          : { label: "Back to the guide", icon: "next", run: onClose }
        : screen.action
          ? { label: screen.action.label, icon: "next", run: () => onAction(screen.action!.kind) }
          : { label: "Next", icon: "next", run: () => go(shown + 1) };

  // The last screen has nothing to skip; it offers to begin again instead. Going back to the start saves nothing.
  const skip =
    screen.id === "welcome" && partOpen
      ? { label: "Skip the tour", run: () => settle("skip_part") }
      : screen.skippable
        ? { label: "Not now", run: () => go(shown + 1) }
        : screen.id === "ready"
          ? { label: "Restart the tour", run: () => go(0) }
          : null;

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (pending || leaving) return;
    void primary.run();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    trapFocus(event);
    if (event.target instanceof HTMLButtonElement && event.target.closest("fieldset")) return;
    if (event.key === "ArrowRight") go(shown + 1);
    if (event.key === "ArrowLeft") go(shown - 1);
  };

  const stepStates = screens.filter((candidate) => candidate.state !== null).map((candidate) => candidate.state!);
  const runtimes = (setup?.runtimes ?? []).slice(0, 5).map((runtime) => ({
    name: runtime.display_name,
    ready: runtime.status === "ready",
  }));
  // Only what the tour itself tried to keep: an error the guide under it left is not the tour's to show.
  const problem = failed && error ? plainError(error) : null;

  return createPortal(
    <form
      className={styles.root}
      role="dialog"
      aria-modal="true"
      aria-labelledby={titleId}
      aria-describedby={descriptionId}
      noValidate
      style={{ "--i": target, "--count": screens.length } as CSSProperties}
      onSubmit={submit}
      onKeyDown={onKeyDown}
    >
      <div className={styles.backdrop} aria-hidden="true">
        <div className={styles.grid} />
        <svg className={styles.rings} viewBox="-500 -500 1000 1000" focusable="false">
          <circle r="190" className={styles.ringSoft} />
          <circle r="290" className={styles.ringDash} />
          <circle r="390" className={styles.ringSoft} />
          <circle r="480" className={styles.ringDash} />
          <circle cx="290" cy="0" r="7" className={styles.ringNode} />
          <circle cx="-195" cy="195" r="5" className={styles.ringNode} />
          <circle cx="0" cy="-390" r="6" className={styles.ringNode} />
          <circle cx="340" cy="-232" r="4" className={styles.ringNode} />
        </svg>
        <svg className={styles.grain} focusable="false">
          <filter id={grainId} x="0" y="0" width="100%" height="100%">
            <feTurbulence type="fractalNoise" baseFrequency="0.85" numOctaves="2" stitchTiles="stitch" />
            <feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0.6 0 0 0 0" />
          </filter>
          <rect width="100%" height="100%" filter={`url(#${grainId})`} />
        </svg>
        <div className={styles.vignette} />
      </div>
      <div
        className={styles.progress}
        role="progressbar"
        aria-label="Tour progress"
        aria-valuemin={1}
        aria-valuemax={screens.length}
        aria-valuenow={target + 1}
      >
        <span className={styles.progressFill} />
      </div>
      <div className={styles.bar} data-tauri-drag-region="deep">
        {shown > 0 ? (
          <button type="button" className={`${styles.iconButton} ${styles.back}`} aria-label="Previous step" title="Previous step" onClick={() => go(shown - 1)}>
            <Chevron direction="left" />
          </button>
        ) : null}
        {shown > 0 && screen.id !== "ready" ? (
          <button type="button" className={`${styles.iconButton} ${styles.restart}`} aria-label="Restart the tour" title="Restart the tour" onClick={() => go(0)}>
            <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
              <path d="M2.5 8a5.5 5.5 0 1 0 1.9-4.15" />
              <path d="M2.5 2.5v3.2h3.2" />
            </svg>
          </button>
        ) : null}
        <span className={styles.spacer} />
        <button type="button" className={`${styles.iconButton} ${styles.close}`} aria-label="Leave the tour" title="Leave the tour" onClick={onClose}>
          <svg width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" aria-hidden="true">
            <path d="M2 2l10 10M12 2 2 12" />
          </svg>
        </button>
        <WindowControls />
      </div>
      <div key={shown} className={styles.stage} data-phase={leaving ? "leaving" : "entering"} data-dir={(leaving ? leaving.direction : direction) === 1 ? "fwd" : "back"}>
        <div className={`${styles.item} ${styles.art}`} style={piece(0)}>
          <TourArt id={screen.id} state={screen.state} steps={stepStates} runtimes={runtimes} />
        </div>
        <div className={styles.copy}>
          <h2 id={titleId} className={`${styles.item} ${styles.title}`} style={piece(1)}>
            {screen.title}
          </h2>
          <p id={descriptionId} className={`${styles.item} ${styles.description}`} style={piece(2)}>
            {screen.description}
          </p>
          {screen.question ? (
            <div className={styles.item} style={piece(3)}>
              <TourQuestion
                question={screen.question}
                className={styles.question}
                onSaved={(kept) => {
                  setFailed(!kept);
                  if (kept) dismissError();
                }}
              />
            </div>
          ) : null}
          <div className={`${styles.item} ${styles.actions}`} style={piece(4)}>
            <button ref={primaryButton} type="submit" className={styles.primary} disabled={pending}>
              {primary.label}
              {primary.icon === "done" ? <Tick /> : <Chevron direction="right" />}
            </button>
            {skip ? (
              <button type="button" className={styles.ghost} disabled={pending} onClick={() => void skip.run()}>
                {skip.label}
              </button>
            ) : null}
          </div>
          {problem ? (
            <p className={styles.problem} role="alert">
              {problem.title} {problem.next}
            </p>
          ) : null}
        </div>
      </div>
      <p className={styles.live} role="status">
        {`Step ${shown + 1} of ${screens.length}: ${screen.title}`}
      </p>
    </form>,
    document.body,
  );
}
