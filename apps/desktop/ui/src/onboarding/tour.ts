import type { OnboardingChange } from "../api/types";
import type { Screen } from "../components/Sidebar";

/*
 * The steps of the tour, apart from the window, in their fixed order: the five places of the sidebar, then the
 * Configuration, then the first agent. Each step opens the real screen and points at the real element
 * (`data-tour="<target>"`). The questions of the interview are asked by the CLI tour (`cliTour.ts`).
 */

export interface TourStep {
  id: string;
  /** The screen shown under the step. */
  screen: Screen;
  /** The `data-tour` value of the element the step points at. */
  target: string;
  /** An Iconify icon name. */
  icon: string;
  title: string;
  text: string;
}

export const TOUR_STEPS: TourStep[] = [
  {
    id: "agents",
    screen: "agents",
    target: "agents",
    icon: "tabler:users",
    title: "Agents",
    text: "Each agent is one running copy of an agent CLI, working in a project folder. Start, watch and stop it from its card.",
  },
  {
    id: "tasks",
    screen: "tasks",
    target: "tasks",
    icon: "tabler:list-check",
    title: "Tasks",
    text: "The goals handed over from the Console, split into tasks, with the agent that ran each one and what it left behind.",
  },
  {
    id: "approvals",
    screen: "approvals",
    target: "approvals",
    icon: "tabler:shield-check",
    title: "Approvals",
    text: "When an agent asks for a permission, the request waits here until you allow or deny it.",
  },
  {
    id: "processes",
    screen: "processes",
    target: "processes",
    icon: "tabler:cpu",
    title: "Processes",
    text: "Every process Cortex started for its agents, with its PID, command and owner.",
  },
  {
    id: "runtimes",
    screen: "runtimes",
    target: "runtimes",
    icon: "tabler:stack-2",
    title: "Runtimes",
    text: "The agent CLIs Cortex found on this computer, whether each one is ready, and how to install or sign in.",
  },
  {
    id: "config",
    screen: "settings",
    target: "config",
    icon: "tabler:settings",
    title: "Configuration",
    text: "Behind the gear: General settings, MCP, Skills, Hooks and Behaviours. This tour can be resumed from General.",
  },
  {
    id: "agent",
    screen: "agents",
    target: "new-agent",
    icon: "tabler:plus",
    title: "Create your first agent",
    text: "Pick the CLI the agent runs. Its name and project folder come next, in the Add agent dialog.",
  },
];

/**
 * Where the guided tour keeps its own progress. The Core has three parts and none for this tour.
 * shortcut: it shares the interview part (whose questions the CLI tour asks), so finishing the interview also ends
 * the tour; give the tour its own part in `onboarding.rs` if the two must be told apart.
 */
export const FINISH_TOUR: OnboardingChange[] = [{ kind: "finish_part", part: "interview" }];
export const SKIP_TOUR: OnboardingChange = { kind: "skip_part", part: "interview" };

export interface Box {
  top: number;
  left: number;
  width: number;
  height: number;
}

/**
 * Where the card goes: to the right of the element when it fits (the sidebar), otherwise under it, right-aligned
 * (the header); always inside the window. Without an element it is centered.
 */
export function placeCard(target: Box | null, card: { width: number; height: number }, view: { width: number; height: number }) {
  const margin = 12;
  const gap = 14;
  const clamp = (value: number, max: number) => Math.max(margin, Math.min(value, max - margin));
  if (target === null) {
    return { top: (view.height - card.height) / 2, left: (view.width - card.width) / 2 };
  }
  const right = target.left + target.width + gap;
  if (right + card.width + margin <= view.width) {
    return { top: clamp(target.top - 4, view.height - card.height), left: right };
  }
  return {
    top: clamp(target.top + target.height + gap, view.height - card.height),
    left: clamp(target.left + target.width - card.width, view.width - card.width),
  };
}

/**
 * The values an answer becomes once `option` is pressed (`null`: the "none" choice of a multiple question), or `null`
 * when nothing is to be saved: releasing the last option would save "none", which has to be chosen, never fallen into.
 */
export function toggledValues(saved: string[] | null, option: string | null, multiple: boolean): string[] | null {
  if (option === null) return [];
  if (!multiple) return [option];
  const held = saved ?? [];
  if (!held.includes(option)) return [...held, option];
  const left = held.filter((value) => value !== option);
  return left.length > 0 ? left : null;
}
