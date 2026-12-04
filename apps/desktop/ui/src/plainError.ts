/**
 * What a person reads when something fails: what happened, what to do next, and a fix when one click can do it.
 * The Core's own words (message, remediation, code) are written for engineers: they name config keys, ids and enum
 * values. They never show by default; the screens keep them behind "Show details".
 */

/** A fix the shell can do in one click. */
export type FixId = "open-runtimes" | "open-processes" | "open-mcp";

export interface PlainError {
  /** What happened. */
  title: string;
  /** What to do next. */
  next: string;
  fix?: { id: FixId; label: string };
  /** A state conflict is a neutral warning, not a failure. */
  warning?: boolean;
}

/** The fields of a Core error or failure that decide the plain text. */
export interface ErrorLike {
  code: string;
  message: string;
  category?: "user" | "integration" | "internal";
  remediation?: string | null;
}

const OPEN_RUNTIMES = { id: "open-runtimes", label: "Set up agent CLIs" } as const;
const OPEN_PROCESSES = { id: "open-processes", label: "See what is running" } as const;
const OPEN_MCP = { id: "open-mcp", label: "Open the MCP page" } as const;

/** By Core code. Stable codes only; anything else falls back below. */
const PLAIN: Record<string, PlainError> = {
  // Starting and running agents
  "runtime.not_installed": {
    title: "The agent CLI is not installed.",
    next: "Install it in Runtimes, then start the agent again.",
    fix: OPEN_RUNTIMES,
  },
  "runtime.unsupported_install": {
    title: "The agent CLI is installed in a way Cortex cannot run.",
    next: "Install the standard version in Runtimes, then start the agent again.",
    fix: OPEN_RUNTIMES,
  },
  "runtime.start_failed": {
    title: "The agent could not start.",
    next: "Check that its CLI is installed and signed in, then press Start again.",
    fix: OPEN_RUNTIMES,
  },
  "runtime.exited_unexpectedly": {
    title: "The agent stopped unexpectedly.",
    next: "Press Start to run it again. If it keeps stopping, open Show details.",
  },
  "runtime.turn_failed": {
    title: "The agent could not finish its reply.",
    next: "Try again. If it keeps failing, check that the CLI is signed in.",
  },
  "runtime.turn_in_progress": {
    title: "The agent is still answering.",
    next: "Wait for the reply to end, or stop the agent.",
  },
  "runtime.send_failed": { title: "The message did not reach the agent.", next: "Try sending it again." },
  "runtime.interrupt_failed": {
    title: "The agent could not be interrupted.",
    next: "The reply keeps running. Try again, or stop the agent.",
  },
  "runtime.stop_failed": { title: "The agent did not stop cleanly.", next: "Try Stop again." },
  "runtime.set_model_failed": {
    title: "The agent could not switch to that model.",
    next: "Check that the CLI is signed in and offers the model, then try again.",
    fix: OPEN_RUNTIMES,
  },
  "runtime.models_unavailable": {
    title: "The list of models could not be read.",
    next: "The default model is used. Check that the CLI is signed in to see the list.",
  },
  "runtime.invalid_config": { title: "The agent's settings are not valid.", next: "Edit the agent and check its model." },
  "runtime.unsupported_in_terminal_mode": {
    title: "That is not available for a terminal agent.",
    next: "Type in the agent's terminal instead, or use an agent with the Structured interaction.",
  },
  "runtime.capability_missing": {
    title: "This agent's CLI cannot do that.",
    next: "Use an agent on a different CLI.",
  },
  "recovery.cortex_restart": {
    title: "Cortex closed while this agent was running.",
    next: "Press Start to run it again.",
  },
  "resource.limit_reached": {
    title: "Too many agents are running at once.",
    next: "Stop one, then start this agent again.",
    fix: OPEN_PROCESSES,
  },
  "agent.state_conflict": {
    title: "The agent is not in a state that allows that.",
    next: "Check its state on the card, then try again.",
    warning: true,
  },
  "agent.busy": { title: "The agent is busy with another command.", next: "Wait until it finishes, then try again." },
  "agent.not_found": { title: "This agent no longer exists.", next: "Refresh the list." },
  "agent.runtime_not_registered": {
    title: "This agent's CLI is not known to Cortex.",
    next: "Pick another CLI for the agent.",
  },
  "project.invalid_root": {
    title: "That folder cannot be used.",
    next: "Enter the full path of a folder that already exists.",
  },
  "project.not_found": { title: "This project no longer exists.", next: "Refresh and pick another project." },
  "project.in_use": {
    title: "This project still has agents.",
    next: "Remove its agents first, then remove the project.",
  },
  "project.unreadable_root": {
    title: "Cortex cannot read that folder.",
    next: "Choose a folder your account can open, or fix its permissions, then try again.",
  },
  // The instruction files of a project (Session 04)
  "instruction.changed_since_listed": {
    title: "That file changed after it was listed.",
    next: "Press Look again, read the new version, then include it.",
  },
  "instruction.unavailable": {
    title: "That file cannot be given to agents.",
    next: "Fix the file in the project, then press Look again.",
  },
  "instruction.not_found": {
    title: "That file is no longer in the project.",
    next: "Press Look again to see the files that are there now.",
  },

  // Starting Cortex
  "config.invalid": {
    title: "Cortex's settings file has a mistake.",
    next: "Fix the file, or reset it to start with the defaults. The old file is kept.",
  },
  "storage.corrupt_record": {
    title: "A Cortex data file is damaged.",
    next: "Move it aside to start without what it held, or restore it from a backup. The damaged file is kept.",
  },
  "instance.already_running": {
    title: "Cortex is already running.",
    next: "Close the other Cortex window, then open Cortex again.",
  },
  "dirs.invalid_data_dir": {
    title: "Cortex cannot use its data folder.",
    next: "Choose a folder that exists and that you can write to.",
  },
  "dirs.unresolved": {
    title: "Cortex cannot find where to keep its data.",
    next: "Sign out and in again, or choose a data folder.",
  },
  "ipc.failed": {
    title: "Cortex could not reach its background service.",
    next: "Close Cortex and open it again.",
  },

  // MCP and approvals
  "mcp.start_failed": {
    title: "The MCP server could not start.",
    next: "Another program may be using its port. Change the port in the config file, then restart Cortex.",
  },
  "mcp.bind_failed": {
    title: "The MCP server could not start.",
    next: "Another program may be using its port. Change the port in the config file, then restart Cortex.",
  },
  // Collaboration between agents. Neutral warnings: the switch cannot work yet, nothing broke.
  "collaboration.mcp_off": {
    title: "Collaboration needs the MCP server, which is off.",
    next: "Turn the MCP server on in the config file, then restart Cortex. The MCP page shows which setting.",
    fix: OPEN_MCP,
    warning: true,
  },
  "collaboration.cli_missing": {
    title: "The cortex command is missing from this install.",
    next: "Reinstall Cortex, then restart it.",
    warning: true,
  },
  "oauth.request_not_found": {
    title: "That request is no longer waiting.",
    next: "Ask the tool to connect again.",
  },
  "oauth.code_mismatch": {
    title: "That code does not match.",
    next: "Use the code shown on the browser page where you started the connection.",
  },
  "approval.not_found": { title: "That permission request is gone.", next: "It was answered or expired. Refresh." },
  "approval.already_decided": { title: "That permission request was already answered.", next: "Nothing more to do." },

  // Skills
  "skill.invalid_manifest": {
    title: "That skill is not valid.",
    next: "Fix the skill's manifest file, then rescan.",
  },
  "skill.not_found": { title: "That skill is gone.", next: "Rescan to see the skills that are there now." },
  "skill.changed_since_listed": {
    title: "That skill changed on disk after it was listed.",
    next: "Rescan, check the new version, then enable it again.",
  },

  // Tasks
  "task.state_conflict": {
    title: "The task is not in a state that allows that.",
    next: "Refresh the list and check its status.",
  },
  "task.not_found": { title: "This task no longer exists.", next: "Refresh the list." },
  "objective.state_conflict": {
    title: "The objective is not in a state that allows that.",
    next: "Refresh the list and check its status.",
  },
  "objective.not_found": { title: "This objective no longer exists.", next: "Refresh the list." },
  "task.cancelled": { title: "This task was cancelled.", next: "Send the instruction again to retry." },
  "task.retries_exhausted": {
    title: "The task failed too many times.",
    next: "Check that the agent works, then send the instruction again.",
  },
  "task.dependency_failed": {
    title: "A task it depends on failed.",
    next: "Fix that task first, then send this one again.",
  },
  "task.dependency_cancelled": {
    title: "A task it depends on was cancelled.",
    next: "Send the instruction again.",
  },
  "task.agent_not_eligible": {
    title: "The chosen agent cannot run this task.",
    next: "Move the task to another agent.",
  },
  "verification.failed": {
    title: "The check for this task failed.",
    next: "Open Show details to see why, then retry or approve it.",
  },
  "verification.timed_out": {
    title: "The check for this task took too long.",
    next: "Retry it, or approve it if you trust the result.",
  },
  "verification.not_configured": {
    title: "The agent finished, but this project has no check that could confirm the result.",
    next: "Read the result and the project's changes, then approve, retry or cancel it.",
  },
  "verification.not_run": {
    title: "The check for this task could not run.",
    next: "Open Show details to see why, then retry or approve it.",
  },
  "orchestrator.attempt_lost": {
    title: "Cortex lost track of this attempt.",
    next: "Retry the task.",
  },

  // Why a task waits
  "waiting.objective_paused": {
    title: "This task is paused with its objective.",
    next: "Resume the objective to let it run.",
  },
  "waiting.dependencies": {
    title: "It is waiting for earlier tasks to finish.",
    next: "Nothing to do. It starts when they complete.",
  },
  "waiting.dependency_blocked": {
    title: "An earlier task is blocked.",
    next: "Approve, retry or cancel that task to continue.",
  },
  "waiting.retry_backoff": {
    title: "It failed and will retry shortly.",
    next: "Nothing to do. Cortex retries by itself.",
  },
  "waiting.parallel_limit": {
    title: "Cortex is running as many tasks as it allows.",
    next: "It starts when one finishes.",
  },
  "waiting.project_limit": {
    title: "This project is running as many tasks as it allows.",
    next: "It starts when one finishes.",
  },
  "waiting.runtime_limit": {
    title: "That CLI is running as many tasks as it allows.",
    next: "It starts when one finishes.",
  },
  "waiting.paths_leased": {
    title: "Another task is changing the same files.",
    next: "It starts when that task ends.",
  },
  "waiting.assigned_agent_missing": {
    title: "The agent chosen for this task no longer exists.",
    next: "Move the task to another agent, or cancel it.",
  },
  "waiting.assigned_agent_ineligible": {
    title: "The agent chosen for this task cannot run it.",
    next: "Move the task to another agent.",
  },
  "waiting.agent_unavailable": {
    title: "The agent for this task is busy or stopped.",
    next: "Start the agent, or wait until it is free.",
  },
  "waiting.no_eligible_agent": {
    title: "No agent in this project can run this task yet.",
    next: "Add an agent to this project, then start it.",
  },
  "waiting.no_available_agent": {
    title: "Every suitable agent is busy or stopped.",
    next: "Start an agent, or wait for one to finish.",
  },
  "waiting.not_routable": {
    title: "No agent is allowed to take this task.",
    next: "Check the agents of this project, or move the task by hand.",
  },
  "waiting.blocked": {
    title: "This task is blocked and needs a decision.",
    next: "Approve, retry or cancel it.",
  },

  // Signing in to the Cortex account (Session 02)
  "auth.cancelled": { title: "Signing in was cancelled.", next: "Nothing changed. Try again when you are ready." },
  "auth.timed_out": {
    title: "Signing in took too long.",
    next: "Try again and finish in the browser within five minutes.",
  },
  "auth.in_progress": {
    title: "Another sign-in is still waiting for the browser.",
    next: "Finish or cancel it, then try again.",
  },
  "auth.provider_unavailable": {
    title: "Signing in with this provider is not available yet.",
    next: "Use the other provider, or try again later.",
  },
  "auth.linking_unavailable": {
    title: "Adding or removing sign-in methods is not available yet.",
    next: "Keep using the method you have. Try again later.",
  },
  "auth.unreachable": {
    title: "Cortex could not reach the sign-in service.",
    next: "Check your internet connection, then try again.",
  },
  "auth.service_failed": {
    title: "The sign-in service gave an answer Cortex did not expect.",
    next: "Try again in a moment.",
  },
  "auth.not_signed_in": { title: "You are not signed in.", next: "Sign in first, then try again." },
  "auth.session_expired": { title: "Your sign-in has expired.", next: "Sign in again. Your projects are not affected." },
  "auth.identity_in_use": {
    title: "That account is already used by another Cortex account.",
    next: "Sign in with it instead, or link a different account.",
  },
  "auth.already_linked": { title: "That sign-in method is already linked.", next: "Nothing to do." },
  "auth.last_method": {
    title: "Your only sign-in method cannot be removed.",
    next: "Link another method first, or sign out instead.",
  },
  "auth.identity_not_found": {
    title: "That sign-in method is no longer linked.",
    next: "The list is up to date now. Try again if needed.",
  },
  "auth.account_mismatch": {
    title: "The browser signed in to a different account.",
    next: "Nothing changed. Try again with the account you are signed in with.",
  },
  "auth.email_not_confirmed": {
    title: "The email of that account is not confirmed.",
    next: "Confirm the email with the provider first, then try again.",
  },
  "auth.vault_unavailable": {
    title: "This computer cannot keep your sign-in safely.",
    next: "You stay signed in until Cortex closes.",
  },
  "auth.session_unreadable": {
    title: "Your saved sign-in could not be read.",
    next: "Sign in again.",
  },
  "auth.browser_failed": {
    title: "Cortex could not open your browser.",
    next: "Check that a default browser is set, then try again.",
  },
  "auth.callback_failed": {
    title: "The browser came back with an error.",
    next: "Try signing in again.",
  },
  "auth.unknown_provider": { title: "Cortex does not know that sign-in provider.", next: "Use Google or GitHub." },
  "auth.not_saved": {
    title: "Your sign-in could not be saved.",
    next: "You stay signed in until Cortex closes. Try again later.",
  },
};

const BY_CATEGORY: Record<NonNullable<ErrorLike["category"]>, PlainError> = {
  user: { title: "That did not work.", next: "Check what you entered and try again." },
  integration: {
    title: "A tool Cortex relies on did not respond.",
    next: "Check that it is installed and signed in, then try again.",
  },
  internal: { title: "Something went wrong inside Cortex.", next: "Try again. If it keeps happening, restart Cortex." },
};

const LONGEST_PLAIN_TEXT = 200;

/**
 * Identifier-like words, ids, JSON and low-level codes: what a person should not have to read. A folder path is not
 * here: it is the person's own, and a file name with an extension is caught by the identifier rule.
 */
const TECHNICAL: RegExp[] = [
  /`/,
  /\b[a-z]{2,}(?:\.[a-z_][a-z0-9_]{1,})+\b/, // config.json, mcp.enabled, runtime.not_installed
  /\b[a-z0-9]+_[a-z0-9_]+\b/, // snake_case
  /\b[A-Z]{4,}\b/, // READY, BLOCKED, ENOENT, JSON
  /\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b/i,
  /\b[0-9a-f]{12,}\b/i,
  /\b0x[0-9a-f]+/i,
  /[{}[\]]/,
  /\bexit(?:ed)?(?: with)? code\b|\bpanicked\b|\bstack\b|\bexception\b/i,
];

/** A link is something a person can follow, not jargon: it does not count against a sentence. */
const LINK = /\bhttps?:\/\/[^\s)]+/g;

/** Whether a Core sentence is fit to show as it is. */
export function isPlainText(text: string | null | undefined): text is string {
  if (!text || text.trim() === "") return false;
  const readable = text.replace(LINK, "link");
  return text.length <= LONGEST_PLAIN_TEXT && !TECHNICAL.some((pattern) => pattern.test(readable));
}

/**
 * The plain-English version of an error. The Core's own sentence is used when it already reads as plain English: it
 * knows the specifics. When it does not (config keys, ids, enum values, JSON), the text kept here for the code is used,
 * and for a code that has none, a general sentence for its category. Nothing technical shows by default.
 */
export function plainError(error: ErrorLike): PlainError {
  const known = PLAIN[error.code];
  const general = BY_CATEGORY[error.category ?? "internal"];
  return {
    title: isPlainText(error.message) ? error.message : (known?.title ?? general.title),
    next: isPlainText(error.remediation) ? error.remediation : (known?.next ?? general.next),
    fix: known?.fix,
    warning: known?.warning,
  };
}

/** Every code that has its own text; the rest is the fallback of `plainError`. */
export const KNOWN_ERROR_CODES = Object.keys(PLAIN);

/**
 * One sentence for why a task waits or ended: what happened and what to do. The Core's sentence when it reads as plain
 * English; else the text kept here for the code; else `fallback`.
 */
export function plainReason(code: string, message: string, fallback: string): string {
  if (isPlainText(message)) return message;
  const known = PLAIN[code];
  return known ? `${known.title} ${known.next}` : fallback;
}

const APPROVAL_REASONS: Record<string, string> = {
  "approval.read_inside_workspace": "Reads a file inside the project",
  "approval.edit_inside_workspace": "Changes a file inside the project",
  "approval.shell_command": "Runs a shell command",
  "approval.dangerous_command": "Looks like a dangerous command",
  "approval.outside_workspace": "Reaches outside the project",
  "approval.protected_path": "Changes a file that decides what runs (git, agent or editor settings)",
  "approval.secret_file": "Touches a file that usually holds credentials",
  "approval.no_path": "Does not say which file it touches",
  "approval.cortex_cli": "Runs the cortex command of collaboration",
  "approval.cortex_skill": "Reads the collaboration skill",
};

/** Why a permission request carries its risk, in words; a code this version does not know says only that a rule applied. */
export function plainApprovalReason(code: string): string {
  return APPROVAL_REASONS[code] ?? "A safety rule applies";
}

const HOOK_OUTCOMES: Record<string, string> = {
  "hook.timeout": "Timed out",
  "hook.failed": "Failed",
  "hook.action_failed": "Its action failed",
  "hook.queue_full": "Skipped: too many waiting",
  "hook.saturated": "Skipped: too many running",
  "hook.recursion_blocked": "Blocked: it would trigger itself",
  "hook.depth_exceeded": "Blocked: chained too deeply",
  "hook.panicked": "Crashed",
};

/** What a failed hook run says in words; a code this version does not know is just "Failed". */
export function plainHookOutcome(code: string | null): string {
  return (code && HOOK_OUTCOMES[code]) || "Failed";
}
