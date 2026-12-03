// Dev-only preview: the real App on a seeded FakeCore, so every area can be seen and screenshotted in a browser.
// Open /preview.html (full seed) or /preview.html?seed=empty (no agents). Never part of the desktop build.
import "@fontsource/inter/latin-400.css";
import "@fontsource/inter/latin-500.css";
import "@fontsource/inter/latin-600.css";
import "@fontsource/jetbrains-mono/latin-400.css";
import "@fontsource/jetbrains-mono/latin-500.css";
import "../styles/tokens.css";
import "../styles/global.css";

import { createRoot } from "react-dom/client";

import { App } from "../App";
import type { OutputLineDto, RuntimeUsageDto } from "../api/types";
import {
  FakeCore,
  makeAgent,
  makeAttempt,
  makeChanges,
  makeInsights,
  makeInstruction,
  makeObjective,
  makeProject,
  makeSkill,
  makeWork,
} from "../test/fakeCore";
import { storedTheme } from "../theme";

document.documentElement.dataset.theme = storedTheme();

const params = new URLSearchParams(location.search);
const now = Date.now();
const ago = (minutes: number) => new Date(now - minutes * 60_000).toISOString();
const ahead = (minutes: number) => new Date(now + minutes * 60_000).toISOString();

const landing = makeProject({ project_id: "project-1", name: "Landing-Machine", root_path: "C:\\Projects\\Landing-Machine" });
const api = makeProject({ project_id: "project-2", name: "Billing-API", root_path: "C:\\Projects\\Billing-API" });
const core = new FakeCore({ projects: [landing, api], agents: [] });

// What Projects shows: a repository with work in progress, a measured code graph and a detected stack.
const finding = (name: string, kind: "language" | "framework" | "tool", evidence: string) => ({
  name,
  kind,
  confidence: "high" as const,
  evidence: [evidence],
  more_evidence: 0,
});
core.insights.set(
  landing.project_id,
  makeInsights(landing, {
    stack: [
      finding("TypeScript", "language", "tsconfig.json"),
      finding("Rust", "language", "Cargo.toml"),
      finding("React", "framework", "package.json"),
      finding("Tauri", "framework", "src-tauri/tauri.conf.json"),
      finding("Vite", "tool", "vite.config.ts"),
      finding("Vitest", "tool", "package.json"),
      finding("npm", "tool", "package-lock.json"),
      finding("Docker", "tool", "Dockerfile"),
    ],
    instructions: [
      makeInstruction({
        path: "CLAUDE.md",
        format: "claude_md",
        format_label: "CLAUDE.md (Claude Code instructions)",
        bytes: 4_812,
        state: "included",
        preview: "# Landing-Machine\n\n- Use the design tokens in src/styles/tokens.css.\n- Every section ships with a test.\n",
      }),
      makeInstruction({ path: "AGENTS.md", bytes: 1_204, state: "pending", preview: "# Agents\n\nRun npm test before you finish.\n" }),
      makeInstruction({
        path: "packages/ui/CLAUDE.md",
        format: "claude_md",
        format_label: "CLAUDE.md (Claude Code instructions)",
        folder: "packages/ui",
        bytes: 640,
        state: "excluded",
        preview: "Prefer CSS modules.\n",
      }),
    ],
  }),
);
core.behaviours.behaviors = [
  {
    name: "careful-retries",
    scope: { kind: "global", target: null },
    enabled: true,
    settings: [
      { field: "retry.max_retries", value: "3" },
      { field: "retry.backoff_ms", value: "2000 ms" },
    ],
  },
  {
    name: "landing-review",
    scope: { kind: "project", target: landing.project_id },
    enabled: true,
    settings: [{ field: "review.required", value: "yes" }],
  },
  {
    name: "release-idle",
    scope: { kind: "global", target: null },
    enabled: false,
    settings: [{ field: "idle.release_after_secs", value: "30 min" }],
  },
];
const changed = (path: string, kind: "added" | "modified" | "deleted" | "untracked", staged = false) => ({
  path,
  display_path: path,
  original_path: null,
  kind,
  staged,
  unstaged: !staged,
});
core.changes.set(
  landing.project_id,
  makeChanges({
    upstream: "origin/main",
    ahead: 3,
    behind: 0,
    clean: false,
    files: [
      changed("src/components/Hero.tsx", "modified", true),
      changed("src/components/Pricing.tsx", "modified"),
      changed("src/components/Testimonials.tsx", "added", true),
      changed("src/styles/legacy.css", "deleted"),
      changed("docs/launch-notes.md", "untracked"),
    ],
  }),
);
core.history.set(landing.project_id, [
  { id: "9f3c2a1e", short_id: "9f3c2a1", author: "Ana Souza", date: ago(42), subject: "feat(hero): animated headline and CTA" },
  { id: "4be81d07", short_id: "4be81d0", author: "Forge", date: ago(180), subject: "fix(pricing): yearly toggle keeps the plan" },
  { id: "c07a55b2", short_id: "c07a55b", author: "Quill", date: ago(60 * 26), subject: "docs: launch checklist" },
  { id: "1d2e3f4a", short_id: "1d2e3f4", author: "Ana Souza", date: ago(60 * 50), subject: "chore: bump vite to 8" },
]);
core.codeGraphs = [
  {
    project_id: landing.project_id,
    state: "ready",
    reason: "objective_finished",
    updated_at: ago(12),
    started_at: ago(13),
    duration_ms: 41_000,
    nodes: 17_136,
    edges: 54_562,
    corpus_tokens: 1_142_400,
    query_tokens: 1_615,
    error_code: null,
    error: null,
  },
];

const runtime = (runtime_id: string, display_name: string) => ({
  runtime_id,
  display_name,
  model_hint: null,
  capabilities: ["interactive_input", "interrupt", "streaming", "turn_completion"],
  health: "available" as const,
});
core.runtimes.push(
  runtime("codex", "Codex"),
  runtime("opencode", "OpenCode"),
  runtime("kilo", "Kilo"),
  runtime("cursor", "Cursor"),
  runtime("antigravity", "Antigravity"),
);

if (params.get("seed") !== "empty") {
  const orchestrator = makeAgent({
    agent_id: "agent-orch",
    display_name: "Atlas",
    role: "orchestrator",
    runtime_id: "claude-code",
    state: "READY",
  });
  const builder = makeAgent({
    agent_id: "agent-build",
    display_name: "Forge",
    runtime_id: "codex",
    state: "BUSY",
    work: makeWork({ turn: "running", task_id: "task-hero", updated_at: ago(1) }),
  });
  const reviewer = makeAgent({ agent_id: "agent-review", display_name: "Lens", runtime_id: "opencode", state: "READY" });
  const writer = makeAgent({ agent_id: "agent-docs", display_name: "Quill", runtime_id: "kilo", state: "STOPPED", project_id: "project-2" });
  core.agents.push(orchestrator, builder, reviewer, writer);

  let seq = 0;
  const line = (entry: Record<string, unknown>, minutes: number): OutputLineDto => ({
    seq: ++seq,
    stream: "event",
    text: JSON.stringify({ at: ago(minutes), ...entry }),
    at: ago(minutes),
  });
  core.output.set("agent-build", [
    line({ kind: "message", from: { type: "task", task_id: "task-hero", title: "Build the hero section" }, text: "Build the hero section with the new headline and CTA." }, 6),
    line({ kind: "reasoning", text: "The hero lives in src/sections/Hero.tsx. I will read it first, then swap the headline and add the CTA button that links to /signup." }, 5),
    line({ kind: "tool", call_id: "c1", tool: "read", name: "Read", target: "src/sections/Hero.tsx" }, 5),
    line({ kind: "tool_end", call_id: "c1", ok: true, output: null }, 5),
    line({ kind: "tool", call_id: "c2", tool: "edit", name: "Edit", target: "src/sections/Hero.tsx" }, 4),
    line({ kind: "tool_end", call_id: "c2", ok: true, output: "export function Hero() {\n  return <h1 className=\"hero\">Ship faster</h1>;\n}" }, 4),
    line({ kind: "tool", call_id: "c3", tool: "execute", name: "Bash", target: "npm test -- hero" }, 2),
    line({ kind: "tool_end", call_id: "c3", ok: true, output: "✓ hero renders the CTA (12 ms)\nTests: 4 passed" }, 2),
    line({ kind: "plan", completed: 2, total: 3 }, 1),
  ]);
  core.output.set("agent-orch", [
    line({ kind: "message", from: { type: "user" }, text: "Make the landing page convert better." }, 20),
    line({ kind: "reasoning", text: "Split it: hero copy, pricing table, then a review pass." }, 19),
    line({ kind: "message", from: { type: "agent", agent_id: "agent-orch", name: "Atlas" }, text: "Plan ready: 3 tasks. Forge builds, Lens reviews." }, 18),
    { seq: ++seq, stream: "stdout", text: "I split it into three tasks: the hero, the pricing table and a review pass. Forge starts on the hero now.", at: ago(17) },
    line({ kind: "message", from: { type: "user" }, text: "Keep the CTA green." }, 3),
    line({ kind: "message", from: { type: "user" }, text: "Correction to my previous message (replace it with this):\nKeep the CTA green and above the fold." }, 3),
  ]);

  core.agentMessages = [
    {
      message_id: "m1",
      sequence: 1,
      from_agent_id: "agent-orch",
      to_agent_id: "agent-build",
      kind: "request",
      topic: "hero",
      task_id: "task-hero",
      state: "ACKED",
      body: "Start with the hero, keep the CTA above the fold.",
      sent_at: ago(6),
    },
    {
      message_id: "m2",
      sequence: 2,
      from_agent_id: "agent-build",
      to_agent_id: "agent-review",
      kind: "request",
      topic: "review",
      task_id: "task-hero",
      state: "PENDING",
      body: "Hero is done, can you review src/sections/Hero.tsx?",
      sent_at: ago(1),
    },
  ];

  core.objectives.push(
    makeObjective(
      [
        {
          task_id: "task-hero",
          title: "Build the hero section",
          description: "Swap the headline for **Ship faster** and add a CTA that links to `/signup`. Keep it above the fold on a 13\" laptop.",
          type: "code",
          status: "RUNNING",
          assigned_agent_id: "agent-build",
          attempts: [makeAttempt("agent-build")],
          started_at: ago(6),
        },
        { task_id: "task-pricing", title: "Pricing table with three plans", status: "READY", dependencies: ["task-hero"] },
        { task_id: "task-review", title: "Review copy and accessibility", status: "BLOCKED", dependencies: ["task-hero"] },
        { task_id: "task-seo", title: "Meta tags and Open Graph image", status: "COMPLETED", finished_at: ago(60) },
      ],
      { objective_id: "objective-1", project_id: "project-1", title: "Make the landing page convert better" },
    ),
  );

  core.objectives.push(
    makeObjective(
      [{ task_id: "task-invoice", title: "Invoice PDF shows the wrong VAT", status: "BLOCKED", type: "bug", cause: { code: "verification.failed", message: "2 tests failed" } }],
      { objective_id: "objective-2", project_id: "project-2", title: "Invoice PDF shows the wrong VAT" },
    ),
  );

  core.groupPosts = [
    { sequence: 1, author_kind: "user", author_agent_id: null, author_name: "You", to_agent_id: null, to_name: null, text: "Team, the landing page needs a better hero.", mentions: [], references: [], at: ago(22) },
    { sequence: 2, author_kind: "agent", author_agent_id: "agent-orch", author_name: "Atlas", to_agent_id: null, to_name: null, text: "On it. **Forge** builds the hero, **Lens** reviews it.", mentions: [], references: [], at: ago(21) },
    { sequence: 3, author_kind: "agent", author_agent_id: "agent-build", author_name: "Forge", to_agent_id: "agent-review", to_name: "Lens", text: "Hero is done, can you review it?", mentions: [], references: [{ kind: "task", task_id: "task-hero", label: "Build the hero section", detail: "RUNNING", missing: false }], at: ago(2) },
    { sequence: 4, author_kind: "user", author_agent_id: null, author_name: "You", to_agent_id: null, to_name: null, text: "Also check the pricing copy.", mentions: [], references: [], at: ago(1) },
    { sequence: 5, author_kind: "user", author_agent_id: null, author_name: "You", to_agent_id: null, to_name: null, text: "Correction to my message #4 (replace it with this):\nAlso check the pricing copy and the FAQ.", mentions: [], references: [], at: ago(1) },
  ];

  const usage = (runtime_id: string, display_name: string, used: number, weekly: number): RuntimeUsageDto =>
    ({
      runtime_id,
      display_name,
      refreshing: false,
      status: "available",
      windows: [
        { label: "5h", duration_minutes: 300, used_percent: used, remaining_percent: 100 - used, resets_at: ahead(140) },
        { label: "Weekly", duration_minutes: 10080, used_percent: weekly, remaining_percent: 100 - weekly, resets_at: ahead(3 * 1440) },
      ],
      amounts: [],
      plan: "Pro",
      consumption: { period_days: 7, input_tokens: 4_200_000, output_tokens: 310_000, cost_usd: 12.4 },
      balance_usd: null,
      policy: null,
      observed_at: ago(1),
      stale: false,
      note: null,
      reason: null,
    }) as unknown as RuntimeUsageDto;
  core.usage = {
    runtimes: [
      usage("claude-code", "Claude Code", 38, 61),
      usage("codex", "Codex", 12, 27),
      usage("opencode", "OpenCode", 5, 9),
      usage("kilo", "Kilo", 70, 44),
      usage("cursor", "Cursor", 22, 35),
      usage("antigravity", "Antigravity", 0, 3),
    ],
  };

  core.skills = [
    makeSkill({ name: "frontend-design", description: "Distinctive, production-grade interfaces that avoid generic AI looks.", skill_id: "global/claude/frontend-design" }),
    makeSkill({ name: "unit-testing", description: "Fast, isolated tests with clear names and one behaviour each." }),
    makeSkill({ name: "security-review", description: "Reviews a change for injection, secrets and unsafe defaults.", state: "changed", approved_version: "1.0.0" }),
    makeSkill({ name: "release-notes", description: "Writes the release notes from the merged pull requests.", state: "disabled", origin: { kind: "project", project_id: "project-1" }, skill_id: "project/project-1/release-notes" }),
  ];

  const settingsFile = "C:\\Users\\you\\.claude\\settings.json";
  core.cliHooks = {
    hooks: [
      { id: "h1", runtime: "claude-code", project: null, file: settingsFile, event: "PreToolUse", matcher: "Bash", commands: ["node ~/.claude/hooks/guard.js"], enabled: true, preview: '{\n  "matcher": "Bash",\n  "hooks": [\n    { "type": "command", "command": "node ~/.claude/hooks/guard.js" }\n  ]\n}' },
      { id: "h2", runtime: "claude-code", project: null, file: settingsFile, event: "Stop", matcher: null, commands: ["powershell -File notify.ps1"], enabled: true, preview: '{\n  "hooks": [\n    { "type": "command", "command": "powershell -File notify.ps1" }\n  ]\n}' },
      { id: "h3", runtime: "cursor", project: "Landing", file: "C:\\Projects\\landing\\.cursor\\hooks.json", event: "beforeShellExecution", matcher: null, commands: ["./scripts/check.sh"], enabled: true, preview: '{\n  "command": "./scripts/check.sh"\n}' },
      { id: "h4", runtime: "codex", project: null, file: "C:\\Users\\you\\.codex\\hooks.json", event: "PostToolUse", matcher: "apply_patch", commands: ["npm run lint -- --fix"], enabled: false, preview: '{\n  "matcher": "apply_patch",\n  "hooks": [\n    { "type": "command", "command": "npm run lint -- --fix" }\n  ]\n}' },
    ],
    problems: [],
  };
}

const root = document.getElementById("root");
if (!root) throw new Error("preview.html has no #root element");
createRoot(root).render(<App client={core} />);
document.addEventListener("contextmenu", (event) => event.preventDefault());

// A live exchange a moment after load, so the Agents page draws its arrow and the reader comes over.
if (params.get("seed") !== "empty") {
  const delay = Number(params.get("message") ?? 2500);
  setTimeout(() => {
    core.sendAgentMessage({ from_agent_id: "agent-build", to_agent_id: "agent-docs", topic: "docs", body: "Can you document the hero props?" });
  }, delay);
}
