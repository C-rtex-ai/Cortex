# CLAUDE.md

Behavioral guidelines to reduce common LLM coding mistakes. Merge with project-specific instructions as needed.

**Tradeoff:** These guidelines bias toward caution over speed. For trivial tasks, use judgment.

## 1. Think Before Coding

**Don't assume. Don't hide confusion. Surface tradeoffs.**

Before implementing:
- State your assumptions explicitly. If uncertain, ask.
- If multiple interpretations exist, present them - don't pick silently.
- If a simpler approach exists, say so. Push back when warranted.
- If something is unclear, stop. Name what's confusing. Ask.

## 2. Simplicity First

**Minimum code that solves the problem. Nothing speculative.**

- No features beyond what was asked.
- No abstractions for single-use code.
- No "flexibility" or "configurability" that wasn't requested.
- No error handling for impossible scenarios.
- If you write 200 lines and it could be 50, rewrite it.
- use graft tools to read & search for files when graft is available (it is optional for contributors; see CONTRIBUTING.md)
- 
Ask yourself: "Would a senior engineer say this is overcomplicated?" If yes, simplify.

## 3. Surgical Changes

**Touch only what you must. Clean up only your own mess.**

When editing existing code:
- Don't "improve" adjacent code, comments, or formatting.
- Don't refactor things that aren't broken.
- Match existing style, even if you'd do it differently.
- If you notice unrelated dead code, mention it - don't delete it.

When your changes create orphans:
- Remove imports/variables/functions that YOUR changes made unused.
- Don't remove pre-existing dead code unless asked.

The test: Every changed line should trace directly to the user's request.

## 4. Goal-Driven Execution

**Define success criteria. Loop until verified.**

Transform tasks into verifiable goals:
- "Add validation" → "Write tests for invalid inputs, then make them pass"
- "Fix the bug" → "Write a test that reproduces it, then make it pass"
- "Refactor X" → "Ensure tests pass before and after"

For multi-step tasks, state a brief plan:
```
1. [Step] → verify: [check]
2. [Step] → verify: [check]
3. [Step] → verify: [check]
```

Strong success criteria let you loop independently. Weak criteria ("make it work") require constant clarification.

## 5. Linear Workflow

- At session start, verify Linear MCP availability when the task involves project work. If unavailable, ask the user to connect it; do not claim access.
- Before starting a task, find the corresponding Linear issue. Create one only if none exists and the task warrants tracking. For trivial tasks, ask before creating an issue.
- Read the issue description, acceptance criteria, comments, and dependencies before implementation.
- Record significant technical decisions, scope changes, and relevant trade-offs in issue comments.
- Update issue status and progress at meaningful milestones, not after every minor action.
- Report blockers and dependency changes in Linear promptly. Never silently bypass unresolved dependencies.
- When finishing, comment with a concise summary of changes, relevant files, tests executed and their results, and remaining work.
- Mark an issue as completed only when its acceptance criteria are met and required validation passes. Otherwise, report the remaining work and keep the issue open.
- Reuse existing issues, avoid duplicate tracking, and keep Linear updates concise and factual.
- If Linear is unavailable, continue independent work when safe, disclose the limitation, and synchronize updates once access is restored.

**These guidelines are working if:** fewer unnecessary changes in diffs, fewer rewrites due to overcomplication, and clarifying questions come before implementation rather than after mistakes.