import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type CSSProperties, type FormEvent, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";

import type { RuntimeDto, RuntimeSetupDto } from "../api/types";
import opencodeLogo from "../assets/brand/opencode.svg";
import { FINISH_TOUR, SKIP_TOUR, TOUR_STEPS, placeCard, type Box } from "../onboarding/tour";
import { plainError } from "../plainError";
import { useAgents } from "../state/AgentsProvider";
import { useOnboarding } from "../state/OnboardingProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { trapFocus, useModalFocus } from "./AddAgentDialog";
import { Button } from "./Button";
import { ConfirmDialog } from "./ConfirmDialog";
import { areaOf, type PageId } from "../navigation";
import styles from "./Tour.module.css";

// shortcut: icons and brand marks load from the Iconify API at run time, so they are blank offline; bundle them if that matters.
const ICONIFY = (import.meta.env.ICONIFY_API_URL as string | undefined) || "https://api.iconify.design";
const iconUrl = (name: string) => `${ICONIFY}/${name.replace(":", "/")}.svg`;

/** How long a step takes to leave before the next one comes in. */
const LEAVE_MS = 120;
const CARD_WIDTH = 344;
/** Room left around the element the spotlight frames. */
const PAD = 4;

/** A monochrome Iconify icon in the color of the text around it. */
function Icon({ name, className }: { name: string; className?: string }) {
  return (
    <span
      className={`${styles.icon} ${className ?? ""}`}
      aria-hidden="true"
      style={{ "--icon": `url("${iconUrl(name)}")` } as CSSProperties}
    />
  );
}

/** The CLIs a first agent can run, with their official marks; the Core decides which this build has. */
const BRANDS: { id: string; name: string; logo: string }[] = [
  { id: "claude-code", name: "Claude Code", logo: iconUrl("logos:claude-icon") },
  { id: "codex", name: "Codex", logo: iconUrl("logos:codex-dark") },
  { id: "opencode", name: "OpenCode", logo: opencodeLogo },
];

interface AgentOption {
  id: string | null;
  name: string;
  logo: string | null;
  /** Why it cannot be picked; `null` when it can. */
  unavailable: string | null;
  ready: boolean;
}

function agentOptions(runtimes: RuntimeDto[], loaded: boolean, setup: RuntimeSetupDto | null): AgentOption[] {
  const ready = (id: string) => setup?.runtimes.some((item) => item.runtime_id === id && item.status === "ready") ?? false;
  const listed = (id: string) => runtimes.some((runtime) => runtime.runtime_id === id);
  const missing = loaded ? "Not in this build" : "Loading…";
  return [
    ...BRANDS.map((brand) => ({ ...brand, unavailable: listed(brand.id) ? null : missing, ready: ready(brand.id) })),
    ...runtimes
      .filter((runtime) => !BRANDS.some((brand) => brand.id === runtime.runtime_id))
      .map((runtime) => ({ id: runtime.runtime_id, name: runtime.display_name, logo: null, unavailable: null, ready: ready(runtime.runtime_id) })),
    // The Core has no runtime for an arbitrary command yet: it is shown, and plainly not offered.
    { id: null, name: "Custom CLI", logo: null, unavailable: "Not in this build", ready: false },
  ];
}

const sameBox = (a: Box | null, b: Box | null) =>
  a === b || (a !== null && b !== null && a.top === b.top && a.left === b.left && a.width === b.width && a.height === b.height);

/**
 * The tour: one card over the real window that walks the five places of the sidebar, the Configuration and the first
 * agent, in that order. Each step opens its screen and frames the element it explains; the questions are asked
 * by the CLI tour, with the first steps. Leaving it early takes a confirmed skip (Escape asks
 * too), and it can be taken again from Settings.
 */
export function Tour({
  onNavigate,
  onClose,
  onCreateAgent,
}: {
  onNavigate: (page: PageId) => void;
  onClose: () => void;
  /** Ends the tour on the New agent dialog, with this runtime chosen. */
  onCreateAgent: (runtimeId: string) => void;
}) {
  const { update, pending, error, dismissError } = useOnboarding();
  const { setup } = useRuntimeSetup();
  const { state } = useAgents();
  const [index, setIndex] = useState(0);
  const [leavingTo, setLeavingTo] = useState<number | null>(null);
  const [target, setTarget] = useState<Box | null>(null);
  const [cardHeight, setCardHeight] = useState(0);
  const [view, setView] = useState({ width: window.innerWidth, height: window.innerHeight });
  const [confirming, setConfirming] = useState(false);
  const [failed, setFailed] = useState(false);
  const titleId = useId();
  const textId = useId();
  const card = useRef<HTMLFormElement>(null);
  const primary = useRef<HTMLButtonElement>(null);
  const step = TOUR_STEPS[index];
  const last = TOUR_STEPS.length - 1;
  const askSkip = useCallback(() => setConfirming(true), []);
  useModalFocus(primary, confirming, askSkip);

  // The screen under the step is the real one; `onNavigate` is the Shell's and changes on each of its renders.
  useEffect(() => onNavigate(step.screen), [step.screen]);
  useEffect(() => primary.current?.focus(), [index]);

  // Measured once the screen under it has rendered (two frames), and again whenever the window changes size.
  useLayoutEffect(() => {
    const measure = () => {
      // A page of a closed group, or of the collapsed sidebar, is out of sight: its group is pointed at instead.
      const element =
        document.querySelector<HTMLElement>(`[data-tour="${step.target}"]`) ??
        document.querySelector<HTMLElement>(`[data-tour="area-${areaOf(step.screen)}"]`);
      const rect = element?.getBoundingClientRect();
      const next = rect && rect.width > 0 ? { top: rect.top, left: rect.left, width: rect.width, height: rect.height } : null;
      setTarget((held) => (sameBox(held, next) ? held : next));
      setCardHeight(card.current?.offsetHeight ?? 0);
      setView({ width: window.innerWidth, height: window.innerHeight });
    };
    let frame = requestAnimationFrame(() => {
      frame = requestAnimationFrame(measure);
    });
    window.addEventListener("resize", measure);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("resize", measure);
    };
  }, [step.target, index]);

  useEffect(() => {
    if (leavingTo === null) return;
    const timer = setTimeout(() => {
      setIndex(leavingTo);
      setLeavingTo(null);
    }, LEAVE_MS);
    return () => clearTimeout(timer);
  }, [leavingTo]);

  const go = (to: number) => {
    if (leavingTo !== null || to < 0 || to > last || to === index) return;
    setFailed(false);
    dismissError();
    if (typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      setIndex(to);
    } else {
      setLeavingTo(to);
    }
  };

  /** Keeps every change of `FINISH_TOUR` in order; `false` at the first the Core refused. */
  const finish = async () => {
    for (const change of FINISH_TOUR) {
      if (!(await update(change))) return false;
    }
    return true;
  };

  const submit = async (event: FormEvent) => {
    event.preventDefault();
    if (pending || leavingTo !== null) return;
    if (index < last) {
      go(index + 1);
      return;
    }
    setFailed(false);
    if (await finish()) onClose();
    else setFailed(true);
  };

  const create = (runtimeId: string) => {
    // The dialog opens whatever the Core answers: a tour that could not be kept comes back at the next start.
    void finish();
    onCreateAgent(runtimeId);
  };

  const onKeyDown = (event: KeyboardEvent<HTMLFormElement>) => {
    trapFocus(event);
    if (event.target instanceof HTMLButtonElement && event.target.closest("fieldset")) return;
    if (event.key === "ArrowRight") go(index + 1);
    if (event.key === "ArrowLeft") go(index - 1);
  };

  const problem = failed && error ? plainError(error) : null;
  const position = placeCard(target, { width: CARD_WIDTH, height: cardHeight }, view);

  return createPortal(
    <div className={styles.root} data-ready={cardHeight > 0 ? "" : undefined}>
      {/* The title bar stays live, so the window can still be moved and closed. */}
      <div className={styles.blocker} />
      {target ? (
        <div
          className={styles.spotlight}
          aria-hidden="true"
          style={{ top: target.top - PAD, left: target.left - PAD, width: target.width + PAD * 2, height: target.height + PAD * 2 }}
        >
          <span key={step.id} className={styles.ping} />
        </div>
      ) : (
        <div className={styles.dim} aria-hidden="true" />
      )}
      <form
        ref={card}
        className={styles.card}
        style={{ top: position.top, left: position.left, width: CARD_WIDTH }}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        noValidate
        onSubmit={(event) => void submit(event)}
        onKeyDown={onKeyDown}
      >
        <div className={styles.head}>
          <Icon name="hugeicons:neural-network" className={styles.mark} />
          <span className={styles.kicker}>Cortex tour</span>
          <span className={styles.counter}>
            {index + 1}/{TOUR_STEPS.length}
          </span>
        </div>
        <div className={styles.track} aria-hidden="true">
          {TOUR_STEPS.map((candidate, position) => (
            <span key={candidate.id} className={styles.segment} data-on={position <= (leavingTo ?? index) ? "" : undefined} />
          ))}
        </div>
        <div key={index} className={styles.body} data-phase={leavingTo === null ? "in" : "out"}>
          <h2 id={titleId} className={styles.title}>
            <Icon name={step.icon} className={styles.titleIcon} />
            {step.title}
          </h2>
          <p id={textId} className={styles.text}>
            {step.text}
          </p>
          {step.id === "agent" ? (
            <ul className={styles.agents} aria-label="Agent CLIs">
              {agentOptions(state.runtimes, state.loaded, setup).map((option) => (
                <li key={option.name}>
                  <button
                    type="button"
                    className={styles.agent}
                    disabled={option.unavailable !== null || option.id === null}
                    onClick={() => option.id && create(option.id)}
                  >
                    {option.logo ? (
                      <img className={styles.logo} src={option.logo} alt="" width={20} height={20} />
                    ) : (
                      <Icon name="tabler:terminal-2" className={styles.logo} />
                    )}
                    <span className={styles.agentName}>{option.name}</span>
                    <span className={styles.agentState} data-ready={option.ready ? "" : undefined}>
                      {option.unavailable ?? (option.ready ? "Ready" : "Not set up")}
                    </span>
                  </button>
                </li>
              ))}
            </ul>
          ) : null}
        </div>
        {problem ? (
          <p className={styles.problem} role="alert">
            {problem.title} {problem.next}
          </p>
        ) : null}
        <div className={styles.foot}>
          <button type="button" className={styles.skip} onClick={askSkip}>
            Skip tour
          </button>
          <span className={styles.spacer} />
          {index > 0 ? (
            <Button onClick={() => go(index - 1)} aria-label="Previous step">
              <Icon name="tabler:chevron-left" />
            </Button>
          ) : null}
          <Button ref={primary} type="submit" variant="primary" disabled={pending}>
            {index === last ? "Finish tour" : "Next"}
            <Icon name={index === last ? "tabler:check" : "tabler:chevron-right"} />
          </Button>
        </div>
      </form>
      <p className={styles.live} role="status">
        {`Step ${index + 1} of ${TOUR_STEPS.length}: ${step.title}`}
      </p>
      {confirming ? (
        <ConfirmDialog
          title="Skip the tour?"
          confirmLabel="Skip tour"
          busyLabel="Skipping…"
          onConfirm={async () => {
            if (await update(SKIP_TOUR)) onClose();
            else setFailed(true);
          }}
          onClose={() => setConfirming(false)}
        >
          <p>You can take it again at any time from Settings, under Getting started. Answers you gave are kept.</p>
        </ConfirmDialog>
      ) : null}
    </div>,
    document.body,
  );
}
