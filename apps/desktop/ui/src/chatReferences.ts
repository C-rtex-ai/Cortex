import { useCallback } from "react";

import type { AgentDto, ReferenceInput, TaskDto } from "./api/types";
import { useGroup } from "./state/GroupProvider";
import { useTasks } from "./state/TasksProvider";

/** What opens a menu of the message field: `/` skills, `@` agents, tasks and files. */
export type Trigger = "/" | "@";

/** A file or task picked for a message, as its chip shows it. */
export interface ReferenceChoice {
  reference: ReferenceInput;
  /** A file's path, or a task's title. */
  label: string;
  /** A file's project, or a task's status. */
  detail: string;
}

/** Most files and most tasks one `@` offers. */
const OFFERED = 8;

const TOKENS: Record<Trigger, RegExp> = {
  "/": /(^|\s)\/([^\s/]*)$/,
  "@": /(^|\s)@([^\s@]*)$/,
};

/** The `/word` or `@word` being typed at `cursor`, among `triggers`: where it starts and what follows. */
export function triggerToken(
  text: string,
  cursor: number,
  triggers: Trigger[],
): { trigger: Trigger; start: number; query: string } | null {
  const before = text.slice(0, cursor);
  for (const trigger of triggers) {
    const match = TOKENS[trigger].exec(before);
    if (match) return { trigger, start: cursor - match[2].length - 1, query: match[2] };
  }
  return null;
}

/** Whether `name`, as `@name`, is in `text` the way the Core finds a mention: any case, a whole name. */
export function mentions(text: string, name: string): boolean {
  if (name.trim() === "") return false;
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return new RegExp(`@${escaped}(?![\\p{L}\\p{N}_-])`, "iu").test(text);
}

/** `text` without its `@name` mentions (and the space after each). */
export function withoutMention(text: string, name: string): string {
  const escaped = name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  return text.replace(new RegExp(`@${escaped}(?![\\p{L}\\p{N}_-]) ?`, "giu"), "");
}

/** Agents whose name starts with `query` first, then those that only contain it. */
export function matchAgents<T extends Pick<AgentDto, "display_name">>(agents: T[], query: string): T[] {
  const wanted = query.toLowerCase();
  const name = (agent: T) => agent.display_name.toLowerCase();
  return [
    ...agents.filter((agent) => name(agent).startsWith(wanted)),
    ...agents.filter((agent) => !name(agent).startsWith(wanted) && name(agent).includes(wanted)),
  ];
}

/** Tasks still to do or running come before finished ones. */
const FINISHED = new Set(["COMPLETED", "FAILED", "CANCELLED"]);

/** The tasks whose title or id holds `query`: open ones first, newest first. */
export function matchTasks(tasks: TaskDto[], query: string): TaskDto[] {
  const wanted = query.toLowerCase();
  return tasks
    .filter((task) => task.title.toLowerCase().includes(wanted) || task.task_id.toLowerCase().startsWith(wanted))
    .sort(
      (a, b) =>
        Number(FINISHED.has(a.status)) - Number(FINISHED.has(b.status)) || b.created_at.localeCompare(a.created_at),
    );
}

/** The same file or task. */
export function sameReference(a: ReferenceInput, b: ReferenceInput): boolean {
  return a.kind === "file" && b.kind === "file"
    ? a.project_id === b.project_id && a.path === b.path
    : a.kind === "task" && b.kind === "task" && a.task_id === b.task_id;
}

/** One key per file or task. */
export function referenceKey(reference: ReferenceInput): string {
  return reference.kind === "file" ? `file:${reference.project_id}:${reference.path}` : `task:${reference.task_id}`;
}

/** The tasks and files an `@query` offers besides the agents: the matching tasks the window holds, then the matching files of the projects. */
export function useReferenceFinder(): (query: string) => Promise<ReferenceChoice[]> {
  const { searchFiles } = useGroup();
  const { objectives } = useTasks();
  return useCallback(
    async (query: string) => {
      const tasks = matchTasks((objectives ?? []).flatMap((objective) => objective.tasks), query)
        .slice(0, OFFERED)
        .map(
          (task): ReferenceChoice => ({
            reference: { kind: "task", task_id: task.task_id },
            label: task.title,
            detail: task.status,
          }),
        );
      const files = (await searchFiles(query)).slice(0, OFFERED).map(
        (file): ReferenceChoice => ({
          reference: { kind: "file", project_id: file.project_id, path: file.path },
          label: file.path,
          detail: file.project_name,
        }),
      );
      return [...tasks, ...files];
    },
    [objectives, searchFiles],
  );
}
