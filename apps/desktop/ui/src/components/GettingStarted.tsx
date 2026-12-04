import { Fragment, useEffect, useId, useRef, useState, type FormEvent, type ReactNode } from "react";

import { toErrorDto } from "../api/errors";
import type { ErrorDto, OnboardingChange, OnboardingDto, OnboardingPart } from "../api/types";
import {
  PARTS,
  PART_TITLES,
  QUESTIONS,
  answerView,
  describeAnswer,
  firstTaskStep,
  guideSteps,
  partStatus,
  progress,
  questionAt,
  resumeIndex,
  type QuestionSpec,
  type AnswerView,
} from "../onboarding/model";
import { useOptionalAccount } from "../state/AccountProvider";
import { useAgents } from "../state/AgentsProvider";
import { useOnboarding } from "../state/OnboardingProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { preferencesUpdate, useSettings } from "../state/SettingsProvider";
import { useTasks } from "../state/TasksProvider";
import { Button } from "./Button";
import { ErrorNotice } from "./ErrorNotice";
import styles from "./GettingStarted.module.css";

/** Sends one step to the Core; `true` once it was kept. */
type Send = (change: OnboardingChange) => Promise<boolean>;

const SKIP_PART: Record<OnboardingPart, string> = {
  interview: "Skip the interview for now",
  guide: "Skip the first steps for now",
  notifications: "Skip notices for now",
};

function QuestionForm({
  spec,
  index,
  saved,
  pending,
  send,
  fromSummary,
  onBack,
  onNext,
}: {
  spec: QuestionSpec;
  index: number;
  saved: AnswerView;
  pending: boolean;
  send: Send;
  /** Opened from the summary: Back returns to it and so does what follows a save. */
  fromSummary: boolean;
  onBack: () => void;
  onNext: () => void;
}) {
  const [picked, setPicked] = useState<string[]>(saved.kind === "answered" ? saved.values : []);
  const [none, setNone] = useState(saved.kind === "answered" && saved.values.length === 0);
  const group = useId();
  // Saving nothing is not an option on its own: "none of these" has to be chosen, so an empty answer is never an accident.
  const canSave = spec.multiple ? picked.length > 0 || none : picked.length === 1;

  const toggle = (id: string) => {
    if (!spec.multiple) {
      setPicked([id]);
      return;
    }
    setNone(false);
    setPicked((held) => (held.includes(id) ? held.filter((other) => other !== id) : [...held, id]));
  };
  const toggleNone = () => {
    const next = !none;
    setNone(next);
    if (next) setPicked([]);
  };

  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!canSave || pending) return;
    if (await send({ kind: "answer", question: spec.id, values: none ? [] : picked })) onNext();
  };
  const skip = async () => {
    if (await send({ kind: "skip_question", question: spec.id })) onNext();
  };

  return (
    <form className={styles.form} onSubmit={(event) => void save(event)}>
      <p className={styles.counter}>
        Question {index + 1} of {QUESTIONS.length}
      </p>
      <fieldset className={styles.question}>
        <legend className={styles.legend}>{spec.title}</legend>
        <p className={styles.hint}>{spec.reason}</p>
        {spec.options.map((option) => (
          <label key={option.id} className={styles.option}>
            <input
              type={spec.multiple ? "checkbox" : "radio"}
              name={group}
              checked={picked.includes(option.id)}
              onChange={() => toggle(option.id)}
            />
            <span>
              {option.label}
              {option.hint ? <span className={styles.optionHint}>{option.hint}</span> : null}
            </span>
          </label>
        ))}
        {spec.none ? (
          <label className={`${styles.option} ${styles.separator}`}>
            <input type="checkbox" checked={none} onChange={toggleNone} />
            <span>{spec.none}</span>
          </label>
        ) : null}
      </fieldset>
      <div className={styles.actions}>
        <Button onClick={onBack} disabled={(index === 0 && !fromSummary) || pending}>
          {fromSummary ? "Back to answers" : "Back"}
        </Button>
        {saved.kind === "answered" ? (
          <Button onClick={onNext} disabled={pending}>
            Next
          </Button>
        ) : (
          <Button onClick={() => void skip()} disabled={pending}>
            Skip for now
          </Button>
        )}
        <Button type="submit" variant="primary" disabled={!canSave || pending}>
          Save and continue
        </Button>
      </div>
      <p className={styles.hint}>
        Skipping saves nothing and the question stays open for later.
        {spec.none ? ` “${spec.none}” is an answer; skipping is not.` : ""}
      </p>
    </form>
  );
}

function InterviewBody({
  onboarding,
  pending,
  send,
  onSettled,
}: {
  onboarding: OnboardingDto;
  pending: boolean;
  send: Send;
  onSettled: () => void;
}) {
  const [index, setIndex] = useState(() => resumeIndex(onboarding));
  // A question opened from the summary goes back to the summary; one reached by walking on goes to the next.
  const [fromSummary, setFromSummary] = useState(false);
  const spec = questionAt(index);
  const finished = onboarding.parts.interview === "done";
  const toSummary = () => {
    setFromSummary(false);
    setIndex(QUESTIONS.length);
  };
  const next = () => (fromSummary ? toSummary() : setIndex((current) => current + 1));
  const back = () => (fromSummary ? toSummary() : setIndex((current) => Math.max(0, current - 1)));

  return (
    <>
      <p className={styles.hint}>
        Your answers stay on this computer and only change the wording of the next steps.
        {onboarding.remembered ? "" : " This run keeps them only until Cortex closes."}
      </p>
      {spec ? (
        <QuestionForm
          key={spec.id}
          spec={spec}
          index={index}
          saved={answerView(onboarding, spec.id)}
          pending={pending}
          send={send}
          fromSummary={fromSummary}
          onBack={back}
          onNext={next}
        />
      ) : (
        <>
          <dl className={styles.answers} aria-label="Your answers">
            {QUESTIONS.map((question, position) => {
              const view = answerView(onboarding, question.id);
              return (
                <Fragment key={question.id}>
                  <dt>{question.title}</dt>
                  <dd>{describeAnswer(question, view)}</dd>
                  <Button
                    size="sm"
                    aria-label={`${view.kind === "answered" ? "Change" : "Answer"}: ${question.title}`}
                    disabled={pending}
                    onClick={() => {
                      setFromSummary(true);
                      setIndex(position);
                    }}
                  >
                    {view.kind === "answered" ? "Change" : "Answer"}
                  </Button>
                </Fragment>
              );
            })}
          </dl>
          <div className={styles.actions}>
            <Button onClick={() => setIndex(QUESTIONS.length - 1)} disabled={pending}>
              Back
            </Button>
            {finished ? (
              <span className={styles.text}>Interview finished.</span>
            ) : (
              <Button
                variant="primary"
                disabled={pending}
                onClick={() => void send({ kind: "finish_part", part: "interview" }).then((ok) => ok && onSettled())}
              >
                Finish interview
              </Button>
            )}
          </div>
        </>
      )}
    </>
  );
}

function GuideBody({
  onboarding,
  pending,
  send,
  onTour,
  onSettled,
}: {
  onboarding: OnboardingDto;
  pending: boolean;
  send: Send;
  onTour: () => void;
  onSettled: () => void;
}) {
  const { setup } = useRuntimeSetup();
  const { state } = useAgents();
  const steps = guideSteps(onboarding, { setup, agents: state.loaded ? state.agents : null });
  const inPlace = steps.filter((step) => step.state === "done").length;
  const allDone = inPlace === steps.length;
  const checking = steps.some((step) => step.state === "checking");
  const finished = onboarding.parts.guide === "done";

  return (
    <>
      <p className={styles.hint}>
        A short tour of what to set up first. Each step is checked against what Cortex sees now. Pressing a button never
        marks one done.
      </p>
      <p className={styles.text} role="status">
        {checking ? "Checking what is already in place…" : `${inPlace} of ${steps.length} steps are in place.`}
      </p>
      <div className={styles.actions}>
        <Button variant={allDone && !finished ? "secondary" : "primary"} onClick={onTour}>
          {finished ? "Review the tour" : "Take the tour"}
        </Button>
        {allDone && !finished ? (
          <Button
            variant="primary"
            disabled={pending}
            onClick={() => void send({ kind: "finish_part", part: "guide" }).then((ok) => ok && onSettled())}
          >
            Finish first steps
          </Button>
        ) : null}
      </div>
      {finished ? <p className={styles.text}>First steps finished.</p> : null}
    </>
  );
}

const NOTICES = [
  { key: "notify_task_completed", label: "A task completes" },
  { key: "notify_task_failed", label: "A task fails" },
  { key: "notify_approval_required", label: "An agent asks for your approval" },
] as const;

function NoticesBody({
  onboarding,
  pending,
  send,
  onSettled,
}: {
  onboarding: OnboardingDto;
  pending: boolean;
  send: Send;
  onSettled: () => void;
}) {
  const { preferences, savePreferences, error } = useSettings();
  const [failure, setFailure] = useState<ErrorDto | null>(null);
  const [saving, setSaving] = useState(false);
  const finished = onboarding.parts.notifications === "done";

  // These are the real preferences, saved as Settings saves them: this part never keeps a copy of its own.
  const change = async (key: (typeof NOTICES)[number]["key"], value: boolean) => {
    if (!preferences) return;
    setSaving(true);
    setFailure(null);
    try {
      await savePreferences(preferencesUpdate(preferences, { [key]: value }));
    } catch (reason) {
      setFailure(toErrorDto(reason));
    } finally {
      setSaving(false);
    }
  };

  if (preferences === null) {
    return error ? <ErrorNotice error={error} /> : <p className={styles.text} data-loading>Loading your preferences…</p>;
  }
  return (
    <>
      <p className={styles.text}>Choose which notices Cortex shows in the window.</p>
      <fieldset className={styles.question}>
        <legend className={styles.legend}>Show a notice when</legend>
        {NOTICES.map(({ key, label }) => (
          <label key={key} className={styles.option}>
            <input
              type="checkbox"
              checked={preferences[key]}
              disabled={saving}
              onChange={(event) => void change(key, event.target.checked)}
            />
            <span>{label}</span>
          </label>
        ))}
      </fieldset>
      {failure ? <ErrorNotice error={failure} onDismiss={() => setFailure(null)} /> : null}
      <p className={styles.hint}>
        Saved as you change them; the same switches are in Settings.
        {preferences.remembered ? "" : " This run keeps them only until Cortex closes."}
      </p>
      {finished ? (
        <p className={styles.text}>Notices finished.</p>
      ) : (
        <div className={styles.actions}>
          <Button
            variant="primary"
            disabled={pending || saving}
            onClick={() => void send({ kind: "finish_part", part: "notifications" }).then((ok) => ok && onSettled())}
          >
            Done
          </Button>
        </div>
      )}
    </>
  );
}

function PartSection({
  part,
  onboarding,
  expanded,
  onToggle,
  pending,
  send,
  onTour,
  onSettled,
}: {
  part: OnboardingPart;
  onboarding: OnboardingDto;
  expanded: boolean;
  onToggle: () => void;
  pending: boolean;
  send: Send;
  onTour: () => void;
  onSettled: () => void;
}) {
  const id = useId();
  const state = onboarding.parts[part];
  const verb = state === "open" ? "Open" : state === "skipped" ? "Do it now" : "Review";
  let body: ReactNode = null;
  if (expanded) {
    body =
      part === "interview" ? (
        <InterviewBody onboarding={onboarding} pending={pending} send={send} onSettled={onSettled} />
      ) : part === "guide" ? (
        <GuideBody onboarding={onboarding} pending={pending} send={send} onTour={onTour} onSettled={onSettled} />
      ) : (
        <NoticesBody onboarding={onboarding} pending={pending} send={send} onSettled={onSettled} />
      );
  }
  return (
    <li className={styles.part} aria-labelledby={`${id}-title`}>
      <div className={styles.partHead}>
        <h3 id={`${id}-title`} className={styles.partTitle}>
          {PART_TITLES[part]}
        </h3>
        <span className={styles.status}>{partStatus(onboarding, part)}</span>
        <Button
          size="sm"
          aria-expanded={expanded}
          aria-controls={expanded ? `${id}-body` : undefined}
          aria-label={`${expanded ? "Hide" : verb}: ${PART_TITLES[part]}`}
          onClick={onToggle}
        >
          {expanded ? "Hide" : verb}
        </Button>
      </div>
      {expanded ? (
        <div id={`${id}-body`} className={styles.body}>
          {body}
          {state === "open" ? (
            <div className={styles.actions}>
              <Button
                size="sm"
                disabled={pending}
                onClick={() => void send({ kind: "skip_part", part }).then((ok) => ok && onSettled())}
              >
                {SKIP_PART[part]}
              </Button>
            </div>
          ) : null}
        </div>
      ) : null}
    </li>
  );
}

/**
 * The getting-started guide: a quick interview, the first steps and the notices, three parts that are independent
 * and each skippable. It shows what the Core kept (loading, unreadable, first visit, resume, finished) and sends
 * every step to the Core; the rules are the Core's and the words and the derived steps are in `onboarding/model.ts`.
 * Leaving it, by Close or through the sidebar, changes nothing: only a skip or a finish does. The Cortex account is
 * mentioned as optional, with the way to Settings (`onOpenSettings`); it is not a part of the guide.
 */
export function GettingStarted({
  onClose,
  onTour,
  onOpenSettings,
  onTaskAction,
}: {
  onClose: () => void;
  onTour: () => void;
  onOpenSettings?: () => void;
  /** Opens the New task dialog or the Tasks screen, for the first task. */
  onTaskAction?: (kind: "new-task" | "open-tasks") => void;
}) {
  const { onboarding, loaded, error, pending, update, reload, dismissError } = useOnboarding();
  const firstTask = firstTaskStep(useTasks().objectives);
  const account = useOptionalAccount()?.account ?? null;
  // `undefined`: follow the first open part. A part the person opened or closed themselves stays as they left it.
  const [pinned, setPinned] = useState<OnboardingPart | null | undefined>(undefined);
  const heading = useRef<HTMLHeadingElement>(null);
  useEffect(() => heading.current?.focus(), [loaded]);

  const firstOpen = onboarding ? (PARTS.find((part) => onboarding.parts[part] === "open") ?? null) : null;
  const shown = pinned === undefined ? firstOpen : pinned;

  if (!loaded || (onboarding === null && error === null)) {
    return (
      <div className={styles.area}>
        <div className={styles.page}>
          <h2 ref={heading} tabIndex={-1} className={styles.heading}>
            Getting started
          </h2>
          <p className={styles.text} role="status">
            Loading your progress…
          </p>
        </div>
      </div>
    );
  }

  if (onboarding === null) {
    return (
      <div className={styles.area}>
        <div className={styles.page}>
          <h2 ref={heading} tabIndex={-1} className={styles.heading}>
            Getting started
          </h2>
          {error ? <ErrorNotice error={error} /> : null}
          <p className={styles.text}>
            Cortex could not read the saved progress of this guide. Try again, or start over: only this guide&apos;s progress
            is replaced, your settings are not touched.
          </p>
          <div className={styles.actions}>
            <Button variant="primary" onClick={() => void reload()}>
              Try again
            </Button>
            <Button disabled={pending} onClick={() => void update({ kind: "reset" })}>
              Start over
            </Button>
            <Button onClick={onClose}>Close</Button>
          </div>
        </div>
      </div>
    );
  }

  const settled = () => setPinned(undefined);
  const summary = progress(onboarding);
  const [title, lead] = onboarding.finished
    ? ["You are all set", "Every part is done or skipped. Reopen any of them below."]
    : onboarding.started
      ? ["Welcome back", "Pick up where you left off. Each part can be skipped and reopened later."]
      : ["Welcome to Cortex", "Three short parts. Skip any of them and come back later, here or from Settings."];

  return (
    <div className={styles.area}>
      <div className={styles.page}>
        <h2 ref={heading} tabIndex={-1} className={styles.heading}>
          {title}
        </h2>
        <p className={styles.lead}>{lead}</p>
        <p className={styles.progress} role="status">
          {summary.text}
        </p>
        {error ? (
          <div className={styles.notice}>
            <ErrorNotice error={error} onDismiss={dismissError} />
          </div>
        ) : null}
        <ol className={styles.parts} aria-label="Parts of the guide">
          {PARTS.map((part) => (
            <PartSection
              key={part}
              part={part}
              onboarding={onboarding}
              expanded={shown === part}
              onToggle={() => setPinned(shown === part ? null : part)}
              pending={pending}
              send={update}
              onTour={onTour}
              onSettled={settled}
            />
          ))}
        </ol>
        <section className={styles.actions} aria-labelledby="first-task">
          <p className={styles.hint}>
            <strong id="first-task">Your first task</strong>
            {` · ${firstTask.state === "done" ? "Done" : firstTask.state === "checking" ? "Checking" : "To do"}. `}
            {firstTask.text}
          </p>
          {firstTask.action && onTaskAction ? (
            <Button size="sm" onClick={() => onTaskAction(firstTask.action!.kind)}>
              {firstTask.action.label}
            </Button>
          ) : null}
        </section>
        {account ? (
          <div className={styles.actions}>
            <p className={styles.hint}>
              {account.state === "signed_in" ? "Signed in to your Cortex account." : "Not signed in."} Optional:
              projects and agents work without an account.
            </p>
            {onOpenSettings ? (
              <Button size="sm" onClick={onOpenSettings}>
                Account settings
              </Button>
            ) : null}
          </div>
        ) : null}
        <div className={styles.footer}>
          {onboarding.finished ? null : (
            <Button disabled={pending} onClick={() => void update({ kind: "skip_all" }).then(settled)}>
              Skip the rest for now
            </Button>
          )}
          <Button variant={onboarding.finished ? "primary" : "secondary"} onClick={onClose}>
            {onboarding.finished ? "Back to Agents" : "Close"}
          </Button>
        </div>
        {onboarding.remembered ? null : (
          <p className={styles.hint}>
            This run keeps its data in a fixed folder, so the progress of this guide lasts only until Cortex closes.
          </p>
        )}
      </div>
    </div>
  );
}
