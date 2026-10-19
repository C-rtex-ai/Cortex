# Cortex: Claude Code Token Optimization

> **Objective:** Maximize engineering quality per token while minimizing unnecessary context, tool calls, agent delegation, and repeated work.
>
> **Core principle:** Optimize total cost without sacrificing correctness, security, testing, maintainability, or completeness.

## 1. Priority Order

When priorities conflict, follow this order:

1. Functional correctness and explicit requirements.
2. Security, data integrity, and regression prevention.
3. Verification through tests and concrete evidence.
4. Maintainability and architectural consistency.
5. Token, time, and tool-call efficiency.

Never save tokens by skipping essential verification, fabricating test results, weakening tests, or silently leaving work incomplete.

## 2. Context Loading Strategy

Before starting a task:

1. Read the applicable `CLAUDE.md` instructions and any relevant directory-specific instructions.
2. Run `git status --short` before editing to identify pre-existing user changes.
3. Identify the task's acceptance criteria and the smallest relevant area of the codebase.
4. Inspect relevant symbols, functions, tests, interfaces, and dependencies before expanding the investigation.
5. Read only the relevant section of `Plan.md`, including necessary dependencies. Do not reread the entire plan unless explicitly required.
6. Check existing implementation patterns before introducing new abstractions, dependencies, conventions, or mechanisms.

Avoid generic repository exploration, repeated file reads, and lengthy summaries of information already available in context.

### Reading rules

- Prefer targeted searches such as `rg`, `git grep`, and symbol searches over opening many files.
- Read only the relevant portions of files. Expand the scope when dependencies or uncertainty justify it.
- Avoid generated files, build artifacts, dependency directories, and large logs unless they are directly relevant.
- Do not reread a file without a concrete reason, such as a concurrent change, contradictory test result, or final verification requirement.
- Never ask an agent to return entire files when a concise summary and relevant excerpts are sufficient.
- Do not create intermediate reports or duplicate documentation unless they provide lasting value.
- When context must be compacted, preserve only the objective, decisions, affected files, verification results, unresolved risks, and next action.

## 3. Model Selection

Choose the model according to task complexity and risk.

### Sonnet

Use for routine implementation, localized bugs, ordinary tests, bounded refactoring, and tasks with clear acceptance criteria.

### Opus

Use for difficult architectural decisions, ambiguous systemic failures, complex concurrency issues, critical security reviews, and high-risk changes requiring deeper reasoning.

### Haiku

Use for simple classification, straightforward extraction, preliminary searches, and isolated low-risk tasks where reduced reasoning is acceptable.

### Rules

- Do not default to Opus for every task.
- Do not use Haiku for critical engineering decisions solely to save tokens.
- Do not switch models without a concrete reason.
- Use the least expensive suitable model that can reliably complete the task.
- Reassess the model only when task complexity or risk materially changes.

## 4. Subagent Policy

**The main agent should solve small, sequential, or tightly coupled tasks directly.**

Subagents are useful when they provide independent work that justifies their additional token consumption.

### Delegate when

- Investigating a difficult bug independently of implementation.
- Reviewing security or architecture separately from the implementation.
- Analyzing genuinely independent modules in parallel.
- Performing bounded research that does not require the entire project context.

### Do not delegate when

- The task involves only a few lines or one straightforward file.
- The work can be completed in a few minutes.
- Each step depends on the previous step's decisions.
- The subagent would need to rediscover information already available to the main agent.
- Multiple agents would repeat the same investigation.
- Delegation adds coordination overhead without a measurable benefit.

### Default delegation limits

- **Small tasks:** zero subagents.
- **Medium tasks:** at most one subagent by default.
- **Large tasks:** delegate only independent workstreams and establish an explicit agent limit before starting.

Do not create recursive agent trees or allow agents to spawn additional agents automatically unless the task explicitly requires it and the expected benefit justifies the cost.

### Delegation protocol

Every delegated task must include:

1. A narrow, explicit objective.
2. Relevant files, symbols, or subsystem boundaries.
3. Constraints and acceptance criteria.
4. Expected output format.
5. A clear statement of whether the agent may modify files.

Request concise findings containing conclusions, evidence, relevant paths or line numbers, risks, and test results. Do not request a narrative of the investigation.

The main agent remains responsible for validating findings, integrating changes, resolving conflicts, and performing final verification.

**Important:** Subagents may reduce the main agent's context load while increasing total token consumption. Optimize total task cost, not the number of agents used.

## 5. Planning Proportional to Risk

Classify each task before acting.

### Small task

Use a brief internal plan and execute directly.

### Medium task

Identify the necessary steps, dependencies, likely failure points, and relevant tests.

### Large or high-risk task

Inspect the relevant architecture, define acceptance criteria, identify integration boundaries, establish a verification strategy, and divide the work into meaningful milestones.

Do not produce an elaborate plan for a trivial change. Do not begin a major architectural modification without understanding the relevant integration points.

If the Cortex project already has an authoritative plan, use it as the source of truth. Update only the relevant section and avoid duplicating the plan in another document.

## 6. Implementation Rules

- Make the smallest complete change that fixes the root cause.
- Follow existing architecture, naming conventions, types, error-handling patterns, and testing practices.
- Avoid speculative abstractions, unnecessary dependencies, extra layers, and unrelated refactoring.
- Prefer targeted edits over rewriting entire modules.
- Avoid mass formatting changes unrelated to the task.
- Preserve existing behavior and compatibility unless requirements explicitly demand otherwise.
- Consider failure states, cancellation, concurrency, startup and shutdown, and persistence when relevant to the affected subsystem.
- Never hide errors with silent fallbacks, indiscriminate `unwrap` usage, unsafe casts, unnecessary `any` types, lint suppressions, or weakened tests.
- Assess compatibility before changing public interfaces, configuration formats, migrations, or persisted data structures.
- Write comments for non-obvious decisions and invariants, not to restate what the code already says.

Do not expand task scope merely because an unrelated improvement is discovered. Record important adjacent issues briefly and continue with the requested work unless they block correctness or safety.

## 7. Testing and Verification

Use the cheapest verification strategy that provides sufficient evidence, expanding it according to risk.

1. Run targeted tests for the changed behavior.
2. Run tests for the affected module or crate.
3. Run relevant formatting, lint, and type checks.
4. Run broader suites when changes affect multiple modules, public contracts, runtime behavior, persistence, or infrastructure.

### Rules

- Inspect existing project scripts and documented commands before inventing new ones.
- Do not rerun identical tests without a code change or a concrete reason.
- When a command fails, inspect the relevant error and diagnose the cause before retrying.
- Do not claim that tests passed unless they were actually executed and the results support that statement.
- Distinguish code failures from environmental problems, pre-existing failures, and tests that were not run.
- Add or update regression tests for bugs whenever practical.
- For UI changes, verify relevant loading, empty, error, and interaction states rather than testing only the happy path.
- Never reduce test coverage or alter assertions simply to obtain a passing result.

A concise, evidence-based verification report is preferable to a long explanation of every command executed.

## 8. Security and Reliability

- Never expose secrets, API keys, tokens, credentials, or personal data in logs, tests, commits, or responses.
- Never disable authentication, authorization, validation, isolation, or security checks just to make a test pass.
- Treat external input as untrusted.
- Validate permissions, resource limits, filesystem paths, subprocess execution, and error handling where applicable.
- Avoid destructive or irreversible operations without explicit authorization.
- Never run `git reset --hard`, discard user changes, rewrite Git history, or force-push without specific authorization.
- Never overwrite pre-existing work unrelated to the current task.

For Cortex components involving agents, terminals, MCP, event buses, hooks, behaviors, or lifecycle management, evaluate the following where relevant:

- Startup and shutdown races.
- Cancellation and timeout behavior.
- Duplicate events or agent identifiers.
- Partial failures and cleanup.
- Process termination and resource leaks.
- Concurrent access and state consistency.
- Error propagation and observability.

Do not investigate every possible failure mode for every change. Focus on risks introduced or affected by the current task.

## 9. Tool Efficiency

- Prefer tools and commands already available in the project.
- Group independent read-only operations when doing so makes results easier to interpret.
- Do not parallelize operations that depend on each other's results.
- Avoid installing dependencies or utilities solely for convenience.
- Avoid external research when local code and documentation provide sufficient answers.
- Consult current external documentation when API behavior, version-specific functionality, or vendor requirements materially affect correctness.
- Do not repeat tool calls that already produced sufficient evidence.
- Never claim that an action was performed if it was not.

## 10. Git Discipline

Before editing:

- Check the working tree.
- Identify unrelated changes.
- Avoid overwriting existing user work.

Before completing:

- Inspect `git diff --check`.
- Review the final diff for correctness, accidental changes, and secrets.
- Confirm that only intended files were modified.
- Remove only temporary files created by the current task that can be identified safely.

Do not commit or push unless the current request or project instructions authorize it.

When a commit or push is requested, verify the diff, appropriate tests, current branch, and destination before performing the operation.

## 11. Response Format

After completing a task, report only what the user needs to know.

**Completed:** Summarize the main changes.

**Verification:** List relevant commands and actual results.

**Remaining concerns:** Mention unresolved risks, limitations, or failed checks.

**Next step:** Include only when a meaningful action remains.

Avoid command-by-command diaries, generic explanations, repeated code, and long summaries of the repository.

If something was not verified, state that explicitly.

## 12. Final Acceptance Checklist

Before declaring completion, verify:

- [ ] The requested objective and acceptance criteria were met.
- [ ] The root cause was addressed where applicable.
- [ ] The implementation follows the existing architecture.
- [ ] No unrelated changes were introduced.
- [ ] Appropriate tests and checks were executed.
- [ ] The final diff was reviewed.
- [ ] No secrets or accidental files were included.
- [ ] Remaining limitations and unexecuted checks were disclosed.

## Golden Rule

Use the minimum context, agents, tool calls, and code changes necessary to deliver a correct, secure, tested, and maintainable solution.

**Eliminate waste, never rigor.**