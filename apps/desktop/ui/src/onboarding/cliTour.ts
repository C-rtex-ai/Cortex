import type { OnboardingDto, OnboardingQuestion } from "../api/types";
import { guideSteps, type GuideActionKind, type Observed, type StepState } from "./model";

/*
 * The screens of the tour, apart from the window: what each one says, which picture it shows and what its button
 * does. The three middle screens are the steps of `guideSteps`, so what they say is what Cortex has seen: a screen
 * never claims a CLI, an agent or a run that was not observed, and a button never marks one done.
 */

export type TourArtId = "welcome" | "cli" | "agent" | "start" | "ready";

export interface TourScreen {
  id: TourArtId;
  title: string;
  description: string;
  /** What Cortex has seen of the step this screen is about; `null` for the screens that are not a step. */
  state: StepState | null;
  /** What the main button does instead of moving on: the real screen or dialog of a step that is still to do. */
  action: { kind: GuideActionKind; label: string } | null;
  /** A step still to do can be left for later. */
  skippable: boolean;
  /** The question of the interview asked with this step: its answer rewords the step. */
  question: OnboardingQuestion | null;
}

/** Each first step asks the question whose answer it reads (`guideSteps` in `model.ts`). */
const STEP_QUESTIONS: Record<"cli" | "agent" | "start", OnboardingQuestion> = {
  cli: "tools",
  agent: "project_kind",
  start: "work_style",
};

/** A step is titled by what is left to do, and by what is true once Cortex has seen it done. */
const STEP_TITLES = {
  cli: { open: "Bring an agent CLI", done: "Your CLI is ready" },
  agent: { open: "Create your first agent", done: "Your agent is in place" },
  start: { open: "Put it to work", done: "Your agent is running" },
} as const;

export function tourScreens(onboarding: OnboardingDto | null, observed: Observed): TourScreen[] {
  const steps = guideSteps(onboarding, observed);
  const inPlace = steps.filter((step) => step.state === "done").length;
  const allInPlace = inPlace === steps.length;
  return [
    {
      id: "welcome",
      title: "Every agent, one window",
      description: "Cortex runs your agent CLIs as managed agents. You start, watch and stop them from here.",
      state: null,
      action: null,
      skippable: false,
      question: null,
    },
    ...steps.map<TourScreen>((step) => ({
      id: step.id,
      title: STEP_TITLES[step.id][step.state === "done" ? "done" : "open"],
      description: step.text,
      state: step.state,
      action: step.state === "todo" ? step.action : null,
      skippable: step.state === "todo",
      question: STEP_QUESTIONS[step.id],
    })),
    {
      id: "ready",
      title: allInPlace ? "You are set" : "Almost there",
      description: allInPlace
        ? "A CLI is ready, an agent exists and one is running. Nothing else is needed to begin."
        : `${inPlace} of ${steps.length} steps are in place. Pick up the rest whenever you like: Resume guide stays on Agents.`,
      state: null,
      action: null,
      skippable: false,
      question: null,
    },
  ];
}

/** Every step screen is in place: the tour can be finished and not only closed. */
export function allInPlace(screens: TourScreen[]): boolean {
  const steps = screens.filter((screen) => screen.state !== null);
  return steps.length > 0 && steps.every((screen) => screen.state === "done");
}
