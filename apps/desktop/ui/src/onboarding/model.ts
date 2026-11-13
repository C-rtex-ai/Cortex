import type {
  AgentDto,
  ObjectiveDto,
  OnboardingDto,
  OnboardingPart,
  OnboardingPartState,
  OnboardingQuestion,
  RuntimeSetupDto,
} from "../api/types";

/*
 * What the getting-started guide knows, apart from the window: the words of the interview, where the person is in
 * it, when the app opens on it, and what its steps say given what Cortex has observed. No component state and no
 * calls to the Core live here, so every rule can be tested on its own. The ids are the Core's closed vocabulary
 * (`crates/cortex-infrastructure/src/onboarding.rs`); the Core refuses any other value.
 */

export interface OptionSpec {
  id: string;
  label: string;
  hint?: string;
}

export interface QuestionSpec {
  id: OnboardingQuestion;
  title: string;
  /** Why it is asked: what the answer changes. */
  reason: string;
  /** Several options may be picked, and picking none is an answer. */
  multiple: boolean;
  /** The explicit "none" choice of a multiple question: it saves an empty answer, which is not a skip. */
  none?: string;
  options: OptionSpec[];
}

export const QUESTIONS: QuestionSpec[] = [
  {
    id: "tools",
    title: "Which agent CLIs do you use?",
    reason: "Cortex mentions the ones you use first when it shows what to set up. It does not check that they are installed.",
    multiple: true,
    none: "None of these yet",
    options: [
      { id: "claude-code", label: "Claude Code" },
      { id: "codex", label: "Codex" },
      { id: "opencode", label: "OpenCode" },
      { id: "other", label: "Another tool" },
    ],
  },
  {
    id: "project_kind",
    title: "What will you start with?",
    reason: "It changes how the step that adds your first agent is worded.",
    multiple: false,
    options: [
      { id: "existing", label: "A project I already have" },
      { id: "new", label: "A new project" },
      { id: "exploring", label: "Just trying Cortex" },
    ],
  },
  {
    id: "work_style",
    title: "How do you want to work with agents?",
    reason: "It decides which part of the window the guide points you to. It changes no permission and turns nothing on.",
    multiple: false,
    options: [
      { id: "terminal", label: "In the agent's terminal", hint: "I type to the CLI myself." },
      { id: "console", label: "From a console", hint: "I send instructions and read the structured output." },
      { id: "orchestrator", label: "By handing over tasks", hint: "I create a task on the Tasks screen and review the result." },
    ],
  },
];

export function questionAt(index: number): QuestionSpec | undefined {
  return QUESTIONS[index];
}

export const PART_TITLES: Record<OnboardingPart, string> = {
  interview: "Quick interview",
  guide: "First steps",
  notifications: "Notices",
};

export const PARTS: OnboardingPart[] = ["interview", "guide", "notifications"];

/** What the person did with a question, as the window reads it. */
export type AnswerView =
  | { kind: "unanswered" }
  | { kind: "skipped" }
  | { kind: "answered"; values: string[] };

export function answerView(onboarding: OnboardingDto | null, question: OnboardingQuestion): AnswerView {
  const answer = onboarding?.answers[question];
  if (!answer) return { kind: "unanswered" };
  return answer.state === "skipped" ? { kind: "skipped" } : { kind: "answered", values: answer.values };
}

/** The values of a saved answer; `null` for a question that was skipped or never reached. */
export function savedValues(onboarding: OnboardingDto | null, question: OnboardingQuestion): string[] | null {
  const view = answerView(onboarding, question);
  return view.kind === "answered" ? view.values : null;
}

/** One line for the summary: what was said, or plainly that nothing was. */
export function describeAnswer(spec: QuestionSpec, view: AnswerView): string {
  if (view.kind === "unanswered") return "Not answered";
  if (view.kind === "skipped") return "Skipped for now";
  if (view.values.length === 0) return spec.none ?? "None";
  // In the order the options are listed, whatever order they were saved in; an id this window lacks is shown as is.
  const known = spec.options.filter((option) => view.values.includes(option.id)).map((option) => option.label);
  const unknown = view.values.filter((id) => !spec.options.some((option) => option.id === id));
  return [...known, ...unknown].join(", ");
}

/**
 * Where the interview resumes: the first question that was never reached. A skipped question is not asked again on
 * its own (that would be nagging); the summary offers it. All reached: `QUESTIONS.length`, the summary.
 */
export function resumeIndex(onboarding: OnboardingDto | null): number {
  const index = QUESTIONS.findIndex((spec) => answerView(onboarding, spec.id).kind === "unanswered");
  return index === -1 ? QUESTIONS.length : index;
}

/** The state of a part in words, so it is never told by color alone. */
export function partStatus(onboarding: OnboardingDto, part: OnboardingPart): string {
  const state: OnboardingPartState = onboarding.parts[part];
  if (state === "done") return "Done";
  if (state === "skipped") return "Skipped for now";
  if (part !== "interview") return "Not finished";
  return Object.keys(onboarding.answers).length > 0 ? "In progress" : "Not started";
}

/** How many parts are handled, counted by what the person did and not by a step they were made to take. */
export function progress(onboarding: OnboardingDto): { handled: number; total: number; text: string } {
  const states = PARTS.map((part) => onboarding.parts[part]);
  const done = states.filter((state) => state === "done").length;
  const skipped = states.filter((state) => state === "skipped").length;
  return {
    handled: done + skipped,
    total: states.length,
    text: `${done} of ${states.length} parts done${skipped > 0 ? `, ${skipped} skipped` : ""}`,
  };
}

/**
 * Whether the app opens on the guide at start: only when its progress can be kept (otherwise it could never be
 * resumed and would come back at every run), it is not over, and either the person already began it or this is a
 * workspace that was never set up. An install that already exists is not started and not first-run: it is left alone,
 * and the guide stays one click away in Settings.
 */
export function shouldAutoOpen(onboarding: OnboardingDto, firstRun: boolean): boolean {
  return onboarding.remembered && !onboarding.finished && (onboarding.started || firstRun);
}

export type GuideActionKind = "open-runtimes" | "new-agent" | "open-console";
export type StepState = "checking" | "todo" | "done";

export interface GuideStep {
  id: "cli" | "agent" | "start";
  title: string;
  state: StepState;
  text: string;
  action: { kind: GuideActionKind; label: string } | null;
}

/** What Cortex has actually seen; `null` until the Core has answered. */
export interface Observed {
  setup: RuntimeSetupDto | null;
  agents: AgentDto[] | null;
}

const RUNNING = new Set(["READY", "BUSY"]);

function plural(count: number, one: string, many: string): string {
  return `${count} ${count === 1 ? one : many}`;
}

function toolLabel(id: string): string {
  return QUESTIONS[0].options.find((option) => option.id === id)?.label ?? id;
}

function cliStep(onboarding: OnboardingDto | null, setup: RuntimeSetupDto | null): GuideStep {
  const base = { id: "cli" as const, title: "An agent CLI" };
  if (setup === null) {
    return { ...base, state: "checking", text: "Checking which agent CLIs Cortex can find…", action: null };
  }
  const ready = setup.runtimes.filter((item) => item.status === "ready");
  if (ready.length > 0) {
    const names = ready.map((item) => item.display_name);
    return { ...base, state: "done", text: `${names.join(", ")} ${names.length === 1 ? "is" : "are"} ready.`, action: null };
  }
  const action = { kind: "open-runtimes" as const, label: "Open Runtimes" };
  if (setup.installing) {
    return { ...base, state: "todo", text: "An install is running. Runtimes shows its progress.", action };
  }
  const saved = savedValues(onboarding, "tools");
  const known = (saved ?? []).filter((id) => setup.runtimes.some((item) => item.runtime_id === id));
  let text = "No agent CLI is ready yet. Runtimes shows what Cortex found and how to install or sign in.";
  if (saved !== null && saved.length === 0) {
    text = setup.runtimes.some((item) => item.can_install)
      ? "You have none yet. Cortex can install one for you from Runtimes."
      : "You have none yet. Runtimes shows how to get one.";
  } else if (known.length > 0) {
    text = `You use ${known.map(toolLabel).join(", ")}. Runtimes shows whether Cortex can find ${known.length === 1 ? "it" : "them"} and what is left to do.`;
  }
  return { ...base, state: "todo", text, action };
}

function agentStep(onboarding: OnboardingDto | null, agents: AgentDto[] | null): GuideStep {
  const base = { id: "agent" as const, title: "Your first agent" };
  if (agents === null) {
    return { ...base, state: "checking", text: "Checking the agents of this workspace…", action: null };
  }
  if (agents.length > 0) {
    return { ...base, state: "done", text: `${plural(agents.length, "agent", "agents")} in this workspace.`, action: null };
  }
  const kind = savedValues(onboarding, "project_kind")?.[0];
  const text =
    kind === "existing"
      ? "Add an agent and pick the folder of your project. The agent works in that folder."
      : kind === "new"
        ? "Add an agent and pick or create the folder the new project will live in."
        : kind === "exploring"
          ? "Add an agent on any folder you do not mind experimenting in."
          : "An agent is one running copy of the CLI, working in a project folder you choose.";
  return { ...base, state: "todo", text, action: { kind: "new-agent", label: "New agent" } };
}

function startStep(onboarding: OnboardingDto | null, agents: AgentDto[] | null): GuideStep {
  const base = { id: "start" as const, title: "Start it" };
  if (agents === null) {
    return { ...base, state: "checking", text: "Checking the agents of this workspace…", action: null };
  }
  if (agents.some((agent) => RUNNING.has(agent.state))) {
    return { ...base, state: "done", text: "An agent is running.", action: null };
  }
  if (agents.length === 0) {
    return { ...base, state: "todo", text: "Add an agent first, then start it from its card.", action: null };
  }
  const style = savedValues(onboarding, "work_style")?.[0];
  if (style === "console") {
    return {
      ...base,
      state: "todo",
      text: "Press Start on the card, then send instructions from the Console in the right panel.",
      action: { kind: "open-console", label: "Open Console" },
    };
  }
  if (style === "orchestrator") {
    return {
      ...base,
      state: "todo",
      text: "Press Start on the card, then create a task on the Tasks screen. Cortex hands it to an agent that is ready.",
      action: { kind: "open-console", label: "Open Console" },
    };
  }
  return {
    ...base,
    state: "todo",
    text:
      style === "terminal"
        ? "Press Start on the card. The CLI's own terminal opens there and you type to it directly."
        : "Press Start on the card. The Console in the right panel takes instructions; tasks are made on the Tasks screen.",
    action: null,
  };
}

/** The step after the setup: a first task, from creating it to the review that completes it. */
export interface FirstTaskStep {
  state: StepState;
  text: string;
  action: { kind: "new-task" | "open-tasks"; label: string } | null;
}

/**
 * Where the first task stands, from the Objectives the Core holds (`null` before the first read). Done only once a
 * task is `COMPLETED`, which takes evidence (a passed check or a person's approval), never because it was created.
 */
export function firstTaskStep(objectives: ObjectiveDto[] | null): FirstTaskStep {
  if (objectives === null) return { state: "checking", text: "Checking the tasks of this workspace…", action: null };
  const tasks = objectives.flatMap((objective) => objective.tasks);
  if (tasks.some((task) => task.status === "COMPLETED")) {
    return { state: "done", text: "A task completed, confirmed by a check or by your approval.", action: null };
  }
  if (tasks.some((task) => task.status === "BLOCKED")) {
    return {
      state: "todo",
      text: "A task finished its turn and waits for your review: read what it did, then approve, retry or cancel it.",
      action: { kind: "open-tasks", label: "Review it" },
    };
  }
  if (tasks.some((task) => task.status === "CREATED" || task.status === "READY" || task.status === "RUNNING")) {
    return {
      state: "todo",
      text: "Your task is under way. Its progress and any permission it asks for show on the Tasks screen.",
      action: { kind: "open-tasks", label: "Open Tasks" },
    };
  }
  return {
    state: "todo",
    text: "Describe a task, let Cortex pick a ready agent or choose one, then review what it did. Cortex never commits.",
    action: { kind: "new-task", label: "New task" },
  };
}

/**
 * The steps of the guide. Each one is done only when Cortex has seen it (a CLI that answered ready, an agent that
 * exists, one that runs), never because a button was pressed: the guide does not claim a setup that did not happen.
 */
export function guideSteps(onboarding: OnboardingDto | null, observed: Observed): GuideStep[] {
  return [
    cliStep(onboarding, observed.setup),
    agentStep(onboarding, observed.agents),
    startStep(onboarding, observed.agents),
  ];
}
