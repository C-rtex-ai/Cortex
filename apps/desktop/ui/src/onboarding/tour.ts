import type { OnboardingChange } from "../api/types";
import type { PageId } from "../navigation";

/*
 * The steps of the tour, apart from the window, in their fixed order: the pages of the core loop, where they live in
 * the five areas (ADR 0044), then the Extensions, then the first agent. Each step opens the real page and points at the
 * real element (`data-tour="<target>"`: an area of the main sidebar, or a page of the area's sidebar). The questions of
 * the interview are asked by the CLI tour (`cliTour.ts`).
 */

export interface TourStep {
  id: string;
  /** The page shown under the step. */
  screen: PageId;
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
    screen: "workspace/agents",
    target: "workspace/agents",
    icon: "tabler:users",
    title: "Agents",
    text: "Each agent is one running copy of an agent CLI, working in a project folder. Start, watch and stop it from its card.",
  },
  {
    id: "tasks",
    screen: "workspace/tasks",
    target: "workspace/tasks",
    icon: "tabler:list-check",
    title: "Tasks",
    text: "The goals handed over from the Console, split into tasks, with the agent that ran each one and what it left behind.",
  },
  {
    id: "approvals",
    screen: "control/approvals",
    target: "area-control",
    icon: "tabler:shield-check",
    title: "Approvals",
    text: "In Control. When an agent asks for a permission, the request waits in Approvals until you allow or deny it. Permissions, beside it, holds the rules that decide by themselves.",
  },
  {
    id: "processes",
    screen: "activity/processes",
    target: "area-activity",
    icon: "tabler:cpu",
    title: "Processes",
    text: "In Activity: every process Cortex started for its agents, with its PID, command and owner.",
  },
  {
    id: "runtimes",
    screen: "settings/runtimes",
    target: "settings/runtimes",
    icon: "tabler:stack-2",
    title: "Runtimes",
    text: "In Settings: the agent CLIs Cortex found on this computer, whether each one is ready, and how to install or sign in. This tour can be resumed from Settings › General.",
  },
  {
    id: "extensions",
    screen: "extensions/mcp",
    target: "area-extensions",
    icon: "tabler:puzzle",
    title: "Extensions",
    text: "What extends the agents: MCP, Skills, Hooks and Behaviours.",
  },
  {
    id: "agent",
    screen: "workspace/agents",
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
