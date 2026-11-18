import type { SkillDto } from "./api/types";

/** A skill as the `/` menu of the instruction field offers it. */
export interface SlashCommand {
  name: string;
  description: string;
  /** Where it is from: the project's name, or "global". */
  origin: string;
  /** What the runtime is told to read when the skill is called. */
  path: string;
}

/** Every skill once by name (the first found wins, a project's before the global one), in name order. */
export function slashCommands(skills: SkillDto[], originOf: (skill: SkillDto) => string): SlashCommand[] {
  const byName = new Map<string, SlashCommand>();
  for (const skill of skills) {
    if (byName.has(skill.name)) continue;
    byName.set(skill.name, {
      name: skill.name,
      description: skill.description,
      origin: originOf(skill),
      path: skill.content_path,
    });
  }
  return [...byName.values()].sort((a, b) => a.name.localeCompare(b.name));
}

/** The `/word` being typed at `cursor`: where it starts, and what follows the slash. `null` while there is none. */
export function slashToken(text: string, cursor: number): { start: number; query: string } | null {
  const match = /(^|\s)\/([^\s/]*)$/.exec(text.slice(0, cursor));
  if (!match) return null;
  return { start: cursor - match[2].length - 1, query: match[2] };
}

/** Commands whose name starts with `query` first, then those that only contain it. */
export function matchCommands(commands: SlashCommand[], query: string): SlashCommand[] {
  const wanted = query.toLowerCase();
  if (wanted === "") return commands;
  const starts = commands.filter((command) => command.name.toLowerCase().startsWith(wanted));
  const contains = commands.filter(
    (command) => !command.name.toLowerCase().startsWith(wanted) && command.name.toLowerCase().includes(wanted),
  );
  return [...starts, ...contains];
}

/**
 * A structured Agent has no `/` of its own: the skills named in the instruction (`/name`) become one line that
 * tells it which files to read first, and the instruction follows unchanged. Text with no known `/name` is sent as it is.
 */
export function expandSkillCalls(text: string, commands: SlashCommand[]): string {
  const called: SlashCommand[] = [];
  for (const match of text.matchAll(/(^|\s)\/([^\s/]+)/g)) {
    const command = commands.find((candidate) => candidate.name === match[2]);
    if (command && !called.includes(command)) called.push(command);
  }
  if (called.length === 0) return text;
  const lines = called.map((command) => `- ${command.name}: read ${command.path} and follow it`);
  return `Use these skills for this instruction:\n${lines.join("\n")}\n\n${text}`;
}
