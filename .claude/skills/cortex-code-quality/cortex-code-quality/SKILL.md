---
name: cortex-code-quality
description: "Apply Cortex-specific code quality rules during implementation and review: minimal localized changes, clear ownership, predictable errors, structured logs, justified dependencies, and proportionate tests."
---

# Cortex Code Quality

Use this skill when implementing, modifying, reviewing, or refactoring Cortex code. It is a project rule set, not a generic style guide. Preserve Cortex's existing architecture and conventions; do not invent a new architecture while solving a local task.

## Operating rule

Make the smallest complete change that solves the requested problem and remains easy to remove or extend. Prefer existing code, types, boundaries, utilities, error conventions, logging helpers, and test fixtures. Before editing, inspect the nearest implementation and its callers so the change follows the repository's actual patterns.

Do not broaden scope because nearby code could be cleaner. A change is justified only when it is required for the requested behavior, required for correctness, required for a failing test, or required to preserve an existing public contract.

## Cortex boundaries

Keep responsibilities aligned with the Cortex model:

- UI or transport adapts input and output; it does not own core agent state.
- Application orchestration coordinates a use case; it does not become a second domain model.
- Core owns domain behavior and invariants.
- Agent Runtime owns agent lifecycle and execution state.
- Process Manager owns process coordination and process lifecycle.
- Context Manager owns context assembly, limits, and persistence policy.
- Event Bus owns event publication and subscription mechanics.
- The MCP server and the `cortex` CLI are thin surfaces over the same `*_as` use cases: no rule, no state, no second transport. A new operation gets its MCP tool and its CLI row together (see the `cortex-mcp` skill).
- Agents talk to each other through the Cortex message bus (`cortex agents message`, `post_message`), never through temporary or shared files.

Use these names only when the repository already contains the corresponding boundary. Do not create a new manager merely because a function crosses two layers. Keep Core, V1.5, and V2 concerns separated when those boundaries exist; do not pull future-version behavior into the current path “for flexibility.”

## Before changing code

1. Identify the requested behavior, affected boundary, and observable contract.
2. Find the existing owner, entry point, type, helper, and tests for that behavior.
3. Trace callers and error handling one level outward and dependencies one level inward.
4. Check whether the repository already has a pattern for validation, result types, errors, logs, configuration, and test setup.
5. Write the smallest change surface mentally before opening a new file.

If the current owner can support the behavior without becoming incoherent, modify it. Do not create a parallel implementation because the existing one is imperfect.

## Responsibility and structure

Each function, class, module, and component should have one primary reason to change.

- Keep orchestration thin: sequence existing operations and translate boundaries.
- Keep domain logic out of controllers, route handlers, UI components, and generic utilities.
- Keep I/O at explicit boundaries; pass values or domain objects into pure logic where practical.
- Split a function only when the extracted unit has a meaningful name, independent reasoning, or independent testing value.
- Do not split code solely to reduce line count.
- Keep state transitions explicit. Do not hide lifecycle changes in unrelated helpers.

### Avoid God Objects

Reject or reduce objects that know about agent identity, process management, context construction, tools, persistence, events, and transport at once. `AgentManager`, `CortexService`, or similarly broad names are not valid ownership boundaries by themselves.

When a large object must change, move only the specifically related responsibility to its existing or clearly named owner. Preserve the public seam, migrate callers incrementally, and avoid a broad rewrite.

### Avoid manager hell

Do not answer every dependency or workflow with another `*Manager`, `*Coordinator`, `*Service`, or `*Helper`. Before adding one, state its single responsibility, owned state, public operations, and why an existing owner cannot perform it. If those cannot be stated precisely, keep the logic local or use an existing boundary.

Prefer nouns that describe domain ownership (`ContextStore`, `AgentLifecycle`, `ProcessSupervisor`) over vague containers. Do not create `BaseManager`, `ManagerFactory`, or manager registries to compensate for unclear boundaries.

## Abstraction and reuse

Reuse existing code first. Search by behavior and domain vocabulary, not only by filename. An abstraction is allowed when it removes real duplication, encodes a stable Cortex invariant, isolates a volatile integration, or makes a required behavior independently testable.

Do not abstract:

- one use case that has no demonstrated second caller;
- two snippets that only look similar but have different ownership or failure semantics;
- speculative V2 extension points;
- configuration knobs without a current requirement;
- wrappers that only rename an existing call;
- generic `utils`, `common`, `base`, or `shared` modules with unclear ownership.

Duplication is preferable to a wrong abstraction until the repetition is understood. When reuse is appropriate, preserve the existing API unless the task explicitly changes it.

## Change discipline

- Make edits incremental and localized.
- Preserve formatting and unrelated code.
- Never rewrite an entire file for a small change.
- Do not reformat, rename, migrate, or refactor unrelated code in the same patch.
- Do not replace a working implementation with a new pattern only because it is more fashionable.
- Do not add compatibility layers, feature flags, extension points, or migrations without a concrete need.
- Keep public API changes explicit and update all affected callers deliberately.
- If a cleanup is useful but not required, leave it out and mention it only when it blocks the requested work.

## Naming and types

Names must reveal Cortex meaning, ownership, and lifecycle semantics. Prefer `agentId`, `processId`, `contextWindow`, `lifecycleState`, `failureReason`, and `publishAgentEvent` over vague names such as `data`, `item`, `manager`, `run`, or `handle` when the domain meaning is known.

- Use the repository's established casing and file naming conventions.
- Use verbs for operations and nouns for values and owners.
- Distinguish identifiers, entities, snapshots, commands, events, and results in names and types.
- Do not use names that conceal side effects (`get*` that writes, `build*` that starts work, `handle*` that owns policy).
- Prefer the narrowest existing type that expresses the contract.
- Avoid `any`, unchecked casts, nullable values, and stringly typed states when a local type or discriminated union is practical.
- Do not introduce elaborate generic types to avoid a small, readable conditional.
- Validate external or untrusted data at the boundary; do not spread defensive checks through trusted core logic.
- Keep lifecycle states and event names consistent with the existing Agent Runtime vocabulary.

## Errors

Use the Cortex error convention already present in the repository. If none exists, keep the boundary simple and consistent rather than introducing a hierarchy for one case.

- Separate expected domain outcomes from unexpected defects.
- Return or throw according to the surrounding API contract; never silently switch conventions.
- Preserve the original cause and add stable context such as operation, entity ID, and error code.
- Use stable machine-readable error codes for caller decisions; keep human messages concise.
- Translate errors only at a meaningful boundary. Do not catch an error merely to rethrow it unchanged.
- Never swallow an error, return a fake success, or continue with partial state unless the contract explicitly allows it.
- Ensure failed lifecycle transitions leave the agent or process in a known state.
- Do not expose secrets, raw credentials, full prompts, tokens, or internal stack traces in user-facing errors.

## Structured logging

Use the existing Cortex logger and log level policy. Logs are for diagnosis, not a substitute for control flow.

Prefer structured events containing only fields useful for correlation and diagnosis:

```ts
logger.info("agent.lifecycle.transition", {
  agentId,
  from: previousState,
  to: nextState,
  operation: "start",
  outcome: "success",
});
```

When relevant, include `processId`, `taskId`, `requestId`, `component`, `errorCode`, and `durationMs`. Use stable event names and consistent field names. Log transitions, boundary failures, retries, and meaningful outcomes—not every internal line.

Never log secrets, access tokens, credentials, full user prompts, raw provider responses, or high-volume payloads. Do not add duplicate logs at every layer for the same failure. A lower layer records technical context; the boundary records the user-visible outcome.

## Dependencies

Add a dependency only when it materially reduces complexity or supplies a capability Cortex should not maintain itself. Before adding one:

1. Check whether the repository or platform already provides the capability.
2. Check whether an existing dependency already covers it.
3. Confirm the dependency fits the target runtime, licensing, security, bundle, and maintenance constraints.
4. Explain the concrete use and why a small local implementation is worse.

Do not add a package for trivial utilities, speculative future features, one-off formatting, or convenience wrappers. Do not upgrade unrelated packages in a feature patch.

## Tests

Tests must protect behavior and contracts, not inflate coverage.

- Add or update tests when behavior, state transitions, error handling, public interfaces, persistence, event delivery, or security-sensitive boundaries change.
- Prefer focused unit tests for pure domain logic and integration tests for real boundary behavior.
- Cover the highest-risk success path, the relevant failure path, and important lifecycle or concurrency edges.
- Reuse existing fixtures and factories; do not build a second test framework inside the project.
- Do not test implementation details, private call counts, or logs unless they are part of the contract.
- Do not create artificial tests that only assert a mock returned what the test configured it to return.
- Do not weaken assertions, skip failures, or over-mock to make a test pass.
- If no test is added, the change should be low risk and the reason should be evident from the diff.

## Performance

Optimize only when there is evidence: a failing budget, profiler result, measured regression, production signal, or clear algorithmic defect. Preserve correctness and readability first.

Avoid speculative caching, batching, memoization, pooling, parallelism, or custom data structures. When optimizing, record the measured bottleneck, keep the optimization local, and add a regression test or benchmark when the project supports it.

## Security boundary

Follow Cortex's dedicated security rules and existing security utilities. This skill does not replace security review. Do not duplicate security guidance here, weaken validation, bypass authorization, expose sensitive data in logs/errors, or introduce a new secret/configuration path to solve a convenience problem. Escalate security-sensitive changes for the appropriate security review.

## Documentation

Document only knowledge that is necessary to use, operate, extend, or safely review the changed behavior and that cannot be made clear by naming and code. Update existing documentation when a public contract, lifecycle, configuration, migration, or operational behavior changes.

Do not add comments that restate code, long block comments for ordinary control flow, or standalone documentation for an internal one-line change. Prefer a precise name and a small type over explanatory prose.

## Cortex anti-patterns

Reject these patterns during implementation or review:

- `AgentManager` owning runtime, context, tools, persistence, events, and process lifecycle.
- A new `*Manager` or `*Service` created only to move code out of a large file.
- A generic `utils.ts`, `helpers.ts`, or `common/` dumping ground.
- A new abstraction justified by a hypothetical V2 plugin or provider.
- UI or transport code mutating Agent Runtime state directly.
- A lifecycle transition represented by unrelated booleans instead of the established state model.
- Catching every error and returning `{ success: false }` without cause, code, or state cleanup.
- Logging entire prompts, provider responses, credentials, or opaque objects by default.
- Adding a dependency for a function that can be expressed clearly with existing platform APIs.
- A broad rename, formatter run, or architecture migration mixed into a feature fix.
- Tests that assert mocks rather than Cortex behavior.
- Performance machinery added without a measurement or a stated budget.

## Review criteria

A review is acceptable only when the diff answers “yes” to the applicable questions:

1. Is the change surface the smallest one that solves the request?
2. Does every changed line belong to the requested behavior or its required contract?
3. Is each responsibility owned by the correct Cortex boundary?
4. Did the change reuse existing code, types, errors, logs, and fixtures where appropriate?
5. Are names specific enough to reveal domain meaning and side effects?
6. Are errors observable, consistent, and safe for callers and users?
7. Are logs structured, useful, correlated, and free of sensitive payloads?
8. Are new abstractions and dependencies justified by present evidence?
9. Are tests proportional to risk and focused on behavior?
10. Is performance work evidence-based?
11. Did the change avoid unrelated refactoring and full-file rewrites?
12. Is documentation updated only where the contract or operation requires it?

If an answer is “no,” reduce, relocate, or justify the change before approval.

## Pre-commit checklist

- [ ] The requested behavior is clear and the diff is minimal.
- [ ] Existing owners, patterns, types, errors, logger, and fixtures were reused.
- [ ] No unnecessary file, component, class, manager, utility, abstraction, or dependency was added.
- [ ] No God Object or manager chain was introduced.
- [ ] Public contracts and lifecycle transitions remain explicit and consistent.
- [ ] Error paths preserve cause, context, stable codes, and valid state.
- [ ] Logs use structured event names and contain no secrets or oversized payloads.
- [ ] Tests cover the changed risk without artificial assertions or excessive mocking.
- [ ] No speculative performance work or unrelated refactoring is included.
- [ ] Security-sensitive behavior follows the dedicated security rules.
- [ ] Required documentation is updated; redundant comments are absent.
- [ ] Formatting, linting, type checks, and targeted tests pass according to the repository's normal commands.

## Short examples

### Reuse and locality

**DO**

```ts
return contextManager.buildForAgent(agentId, request);
```

Use the existing owner and preserve its boundary.

**DON'T**

```ts
// New generic ContextHelper with a second token-counting implementation.
return new ContextHelper().makeContext(agent, request);
```

Do not create a parallel helper or duplicate domain policy.

### Errors

**DO**

```ts
throw new AgentLifecycleError("AGENT_NOT_READY", {
  agentId,
  cause: error,
});
```

Preserve cause and give callers a stable code.

**DON'T**

```ts
try {
  await runtime.start(agentId);
} catch {
  return { success: false };
}
```

Do not hide the cause or pretend the lifecycle outcome is fully known.

### Change scope

**DO**: add the new branch beside the existing behavior, update the focused test, and leave unrelated cleanup for a separate change.

**DON'T**: reformat the module, rename neighboring APIs, introduce a new base class, and migrate all callers while implementing one feature.

### Logging

**DO**

```ts
logger.warn("process.execution.failed", {
  processId,
  errorCode: error.code,
  outcome: "failure",
});
```

**DON'T**

```ts
logger.error("execution failed", { request, providerResponse, token });
```

Do not log secrets or uncontrolled payloads.
