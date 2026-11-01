---
name: cortex-agent-runtime
description: Implement and review the Cortex Agent Runtime: agent identity, lifecycle state machines, execution/process ownership, spawning, supervision, capabilities, messaging, cancellation, timeouts, backpressure, concurrency, recovery, shutdown, error propagation, invariants, and runtime contracts. Use when changing the code that creates, runs, supervises, communicates with, or terminates Cortex agents or their executions.
---

# Cortex Agent Runtime

You are implementing the execution kernel of Cortex. Treat this skill as an implementation constraint, not as generic architecture documentation. Before changing runtime code, locate the existing Cortex contracts, module boundaries, tests, and event/message abstractions. Extend the existing design when it is sound; do not invent a second runtime model.

## Operating rule

The runtime owns the lifecycle of an agent execution and the process resources required to run it. It does not own product policy, UI behavior, arbitrary business workflows, provider-specific protocol details, or every system concern. Keep the runtime small, explicit, observable, and replaceable.

When a requirement is ambiguous:

1. Preserve the distinction between agent, execution/task, and process.
2. Make the smallest change that preserves the contracts below.
3. Prefer an explicit rejected transition over an implicit recovery.
4. Make cancellation and shutdown idempotent.
5. Add or update a focused test for every lifecycle or concurrency rule changed.

Do not duplicate `Plan.md`, a general architecture skill, a security skill, an observability skill, or provider/MCP documentation. Reference their abstractions at the boundary. This skill defines what the runtime must guarantee while using them.

## Cortex runtime model

An Agent is a durable logical identity and configuration. An Execution (or Task) is one attempt to perform work for that agent. A Process is the OS/container/worker resource that hosts an execution. They are related, but they are not interchangeable.

```text
Agent identity/configuration
          │ 1..n
          ▼
Execution / Task attempt
          │ 0..1 active host
          ▼
Process / Worker resource
```

Required separation:

| Entity | Answers | Must not contain |
|---|---|---|
| Agent | “Who is this agent and what may it do?” | OS handles, transient exit codes, one task’s result |
| Execution/Task | “What attempt is running, with what input and outcome?” | Global agent configuration, unrelated processes |
| Process | “Which host is alive and what is its OS/runtime condition?” | Product result, agent identity policy, conversation history |

An implementation may use different names, but it must preserve these semantics.

## Identity contract

Every agent has a stable `agentId`. Identity is not derived from a process ID, task ID, display name, or array position.

At minimum, the runtime-facing identity/configuration contains:

```text
AgentIdentity {
  agentId: StableId
  kind: AgentKind
  version: AgentVersion
  ownerScope: OwnerScope
  capabilityProfile: CapabilityProfileId
  contextRef: ContextRef
  metadata: NonOperationalMetadata
}
```

Rules:

- `agentId` is unique within the runtime scope and remains stable across restart.
- `executionId` is unique per attempt; a retry/restart gets a new execution ID unless the existing contract explicitly defines resumability.
- `processId` identifies a host resource only; it is never a logical identity.
- Display names are labels, not keys.
- Mutable runtime state is not silently embedded in identity/configuration.
- Ownership scope is explicit: workspace, session, user, or another existing Cortex scope. Do not infer ownership from the current caller.

## Three state machines

Never use one enum to represent all three state domains. If the code has one enum today, introduce an adapter or a focused migration before adding more transitions.

### Agent lifecycle state

The agent state describes the logical runtime entity, not one task and not one process.

```text
CREATED ──initialize──> INITIALIZING ──ready──> READY
   │                         │                  │
   │                         ├─fail────────────┘
   │                         ▼
   │                       FAILED ──restart──> INITIALIZING
   │
   READY ──start──> RUNNING ──await input/event──> WAITING
     ▲                  │                           │
     └────resume────────┘                           │
                        ├─success──────────────> COMPLETED
                        ├─cancel───────────────> CANCELLED
                        ├─fatal error──────────> FAILED
                        └─terminate/shutdown──> TERMINATED
```

Canonical meanings:

- `CREATED`: identity is registered; initialization has not begun.
- `INITIALIZING`: dependencies, context, and execution resources are being prepared.
- `READY`: startup contract passed; the agent can accept a valid execution.
- `RUNNING`: at least one owned execution is actively progressing. Do not equate this with a process merely being alive.
- `WAITING`: no active computation is occurring because the agent is waiting for input, a capability result, a timer, or an external event. Waiting must have an explicit reason.
- `COMPLETED`: the logical lifecycle finished successfully and cannot accept new work unless the existing contract explicitly supports reuse.
- `FAILED`: the lifecycle ended because a non-recoverable error was recorded. Recovery creates a new attempt or explicitly transitions through restart.
- `CANCELLED`: an authorized cancellation completed. Cancellation is an outcome, not an error log shortcut.
- `TERMINATED`: resources were forcibly or administratively terminated; the runtime must not restart it implicitly.

`COMPLETED`, `FAILED`, `CANCELLED`, and `TERMINATED` are terminal by default. Reuse or restart must be an explicit operation with a new execution boundary.

### Execution/task state

An execution describes one work attempt and may have a shorter lifecycle than its agent.

```text
QUEUED ──dispatch──> STARTING ──started──> RUNNING
   │                     │                  │
   ├─cancel──────────────┘                  ├─await──> WAITING
   ├─reject/full                             │             │
   ▼                                          └─resume─────┘
CANCELLED/REJECTED              ├─success──> SUCCEEDED
                                ├─error────> FAILED
                                ├─deadline─> TIMED_OUT
                                └─cancel───> CANCELLED
```

Task state rules:

- `QUEUED` means accepted but not started; it consumes queue capacity and must be observable.
- `STARTING` covers allocation and handoff; it must not be reported as `RUNNING` prematurely.
- `WAITING` must record a wait reason and ownership of the resume signal.
- `SUCCEEDED`, `FAILED`, `TIMED_OUT`, `CANCELLED`, and `REJECTED` are terminal.
- A timeout is distinct from cancellation and process failure even when the cleanup path overlaps.
- A task result is committed once. Late completions cannot overwrite a terminal result.

### Process/worker state

Process state describes a host resource only.

```text
NOT_STARTED ──spawn──> STARTING ──healthy──> ALIVE
                           │                  │
                           └─spawn error─────> CRASHED
                                              │
                         stop/exit ──────────┘
                              ▼
                        STOPPING ──clean──> STOPPED
                              └─deadline──> KILLED
```

The runtime must distinguish:

- process alive + task failed;
- process crashed + task failed;
- process alive + agent waiting;
- process stopped after successful completion;
- process killed during cancellation or shutdown.

Do not derive logical state solely from a process exit code or heartbeat.

## Transition discipline

Represent lifecycle changes as guarded transitions, not scattered assignments.

```text
transition(entityId, from, event, to, metadata) -> Result<Transition, InvalidTransition>
```

Every transition must:

- validate the current state;
- validate ownership and authorization at the existing boundary;
- assign a monotonic version or sequence when the repository already supports one;
- record the reason and correlation IDs;
- emit the corresponding event once, after the state commit or through the existing transactional equivalent;
- be safe when the same request is delivered twice.

Invalid transitions are rejected deterministically. They do not silently reset state, spawn a second process, or reinterpret a stale event as current.

Use compare-and-swap, a serialized actor/mailbox, a per-execution mutex, or the repository’s existing equivalent to protect each state machine. Do not combine several unrelated locks without documenting lock order.

## Lifecycle contract

### Creation and spawn

Creation registers logical identity and immutable runtime configuration. Spawn creates an execution and, when required, allocates a process/worker.

```text
createAgent(spec)
  -> register identity
  -> validate references and capability profile
  -> state = CREATED

startAgent(agentId, request)
  -> atomically admit one execution
  -> state = INITIALIZING / task = STARTING
  -> prepare context and capability view
  -> spawn or acquire process
  -> perform protocol handshake
  -> pass health/readiness checks
  -> state = READY
  -> task = RUNNING when work starts
```

Spawn rules:

- Admission, task ID allocation, and capacity reservation are one logical operation.
- A failed spawn releases every reservation it acquired.
- Retries use an idempotency key; a duplicate request returns the existing execution or its terminal result.
- A process is not considered usable because `spawn()` returned successfully. It must pass the runtime handshake and readiness contract.
- The runtime does not decide product-level routing, model selection, or user-facing policy unless an existing Cortex contract assigns that responsibility to it.

### Initialization and READY

`READY` is a contract, not a delay. The runtime may enter it only after:

- identity and configuration are validated;
- context has a bounded, defined snapshot;
- capability/tool adapters are installed with the permitted view;
- process communication is connected and protocol-compatible;
- startup health checks pass;
- cancellation and shutdown handlers are registered;
- the execution can accept work without hidden setup.

If any required check fails, transition to `FAILED` with a classified error and perform cleanup. Never expose a half-initialized object as ready.

### Running and waiting

`RUNNING` means work is progressing under an execution ownership token. `WAITING` means the runtime has yielded and registered a concrete continuation condition.

Every wait must define:

```text
WaitReason = INPUT | CAPABILITY | TIMER | MESSAGE | CAPACITY | RETRY_BACKOFF | SHUTDOWN
resumeToken / correlationId
deadline (optional but required for externally controlled waits)
```

No unbounded wait may be introduced without an explicit product contract.

### Completion, failure, cancellation, termination

- Completion commits the result before releasing the execution’s ownership metadata.
- Failure records a stable error class and safe diagnostic context, then releases resources.
- Cancellation requests cooperative stop first, waits for a bounded grace period, then escalates to process termination if permitted.
- Termination is administrative or forced. It must be visible as different from a normal cancellation.
- Cleanup is attempted on every terminal path and is idempotent.

## Ownership and isolation

Use one clear owner per resource:

| Resource | Owner | Other components may do |
|---|---|---|
| Agent registry/identity | Agent runtime registry | Read through a port; request lifecycle operations |
| Execution state | Execution coordinator | Submit commands; observe events |
| Process handle | Process supervisor/adapter | Request stop/kill; observe health |
| Context snapshot | Context boundary | Supply or update through contract |
| Capability invocation | Capability gateway | Invoke through typed request |
| Event publication | EventBus abstraction | Publish/subscribe through ports |

The owner is responsible for serialization, cleanup, and final state. Do not let UI, Core services, a tool adapter, or a random manager mutate runtime state directly.

Isolation requirements:

- One agent execution cannot mutate another execution’s context or result.
- Process handles, cancellation tokens, subscriptions, and timers are scoped and disposed with their owner.
- A child process cannot become a process owner merely because it emits an event.
- Shared pools must enforce quotas and fairness; they must not leak handles across tenants or owner scopes.
- Cross-agent communication uses explicit messages or capability contracts, never shared mutable objects.
- If the host supports process/container isolation, configure it through the existing security boundary; do not recreate policy here.

## Context and runtime state

Keep state layers distinct:

```text
Immutable identity/config
        + execution input snapshot
        + bounded runtime metadata
        + append-only outcome/event references
        = observable execution state
```

The runtime may retain:

- current lifecycle state and version;
- active execution ID and process reference;
- deadlines, cancellation status, wait reason, and capacity reservations;
- bounded error/outcome metadata;
- correlation IDs and references to context/artifacts.

The runtime must not silently become the source of truth for full conversation history, arbitrary application state, credentials, or large outputs. Persist only what is required for restart, recovery, audit, or an explicit product contract. Prefer references to external context/artifacts over copying large payloads.

Snapshot rules:

- Capture the context version used by an execution.
- Do not let a mutable live context change underneath a running execution unless the contract explicitly supports it.
- Make context updates versioned or serialized.
- On restart, state whether the execution resumes from a checkpoint, retries from input, or fails as non-resumable. Never imply resume when only retry is implemented.

## Capabilities and tools

The runtime knows capabilities as abstractions. It does not know whether a capability is implemented by a local function, subprocess, MCP adapter, HTTP client, or another provider.

```text
CapabilityDescriptor {
  name: CapabilityName
  version: Version
  inputSchema: SchemaRef
  outputSchema: SchemaRef
  effects: EffectClass
  timeout: Duration
}

invokeCapability(request: CapabilityRequest)
  -> Promise<CapabilityResult | CapabilityError>
```

The request must carry `agentId`, `executionId`, correlation ID, capability name/version, bounded input, deadline, cancellation signal, and the already-resolved permission/capability view. The adapter enforces its own protocol and converts provider errors into runtime-safe error classes.

Runtime rules:

- Validate capability existence and input before dispatch.
- Enforce deadline and cancellation at the gateway and adapter boundary.
- Bound payload size, concurrency, and response buffering.
- Preserve at-most-once result commit even if a provider retries or responds late.
- Do not import provider-specific types into core lifecycle contracts.
- Do not bypass the capability gateway for convenience.
- Security policy decides whether an operation is allowed; the runtime only carries the approved capability view and enforces execution mechanics. Do not duplicate the security skill.

## Communication boundaries

The runtime communicates through ports, not through concrete Core/EventBus/MessageBus internals.

```text
Core/Application ──commands/queries──> Agent Runtime Port
Agent Runtime ────domain events──────> EventBus Port
Agent Runtime <───control/messages──── MessageBus Port
Process Adapter <─typed protocol─────> Process
```

Rules:

- Core requests lifecycle actions; it does not mutate lifecycle state.
- EventBus carries facts such as `agent.ready`, `execution.started`, `execution.failed`, and `process.crashed`. Events are notifications, not imperative commands.
- MessageBus carries addressed commands or data messages with correlation and causation IDs. Do not use it as an untyped global variable store.
- The runtime must be usable with a fake/in-memory bus in tests.
- Avoid importing the concrete bus implementation into domain state machines.
- Avoid synchronous callbacks that re-enter a state transition while its lock/transaction is held.
- Define delivery semantics at the existing infrastructure boundary. If delivery is at least once, consumers must be idempotent.

Suggested event envelope:

```text
RuntimeEvent {
  eventId: StableId
  type: EventType
  occurredAt: Timestamp
  agentId: StableId
  executionId?: StableId
  processId?: StableId
  correlationId: StableId
  causationId?: StableId
  sequence?: number
  payload: SafeBoundedPayload
}
```

Events must not contain secrets, unrestricted tool inputs, or unbounded output. Redaction belongs at the appropriate security/observability boundary, while the runtime guarantees that sensitive payloads are not emitted accidentally.

## Cortex CLI & Agent Communication

Agents that Cortex runs talk to Cortex, and to each other, through the `cortex` command (`crates/cortex-cli`, ADR 0035 and ADR 0036). Every command is one call of a Cortex MCP tool, sent with the credential of the session it runs in. When you work on Cortex, or as an agent inside it, communicate through these official mechanisms: never through temporary files, ad-hoc shared folders or channels outside Cortex. For how the command relates to the MCP server, see the `cortex-mcp` skill. The text agents receive is the embedded skill `crates/cortex-domain/src/collaboration/SKILL.md`; the command reference is `cortex help` and `docs/reference.md`.

How an agent session uses it:

| Step | Command | What it shows |
| --- | --- | --- |
| Find the CLI | `cortex help` (it is first on the session `PATH` of a collaborating project) | every command and the MCP tool behind it |
| Check connectivity and identity | `cortex status` | `caller` (`agent` or `user`), `me` (agent id, name, state), project, collaboration on/off; exit 3 when Cortex cannot be reached |
| List agents | `cortex agents list`, `cortex agents peers` | state of each agent; who `can_message` and `can_delegate` |
| Inspect another agent | `cortex agents inspect <id>` | state, runtime, config, last failure, current work |
| Send | `cortex agents message <agent> --kind request --message '<text>'` | `message_id`, `sequence`, `duplicate` |
| Read and acknowledge | `cortex agents inbox`, `cortex agents ack <message_id>` | messages, bodies framed as data |
| Delegate | `cortex tasks delegate <agent> --title '<t>' --text '<what>'` | the delegation; its outcome later arrives in the inbox |
| Machine-readable | `cortex --json <command>` | one JSON document on stdout: the tool's result, or `{"error": {kind, code, message, remediation, correlation_id}}` |

Real exchange (`--json`, abbreviated):

```text
$ cortex --json agents message Reviewer --kind request --message 'Please review the parser'
{"duplicate":false,"message":{"message_id":"01a1…","sequence":2,"kind":"request","state":"PENDING",…}}
$ cortex --json agents stop a2
{"error":{"kind":"authorization_error","code":"permission.denied","message":"…","correlation_id":"…"}}
```

Rules that keep it safe (enforced by the Core, not by the command):

- **Identity** comes from `CORTEX_MCP_TOKEN`, the credential the Core issued to this session. There is no sender flag, and `post_message` refuses unknown fields: an agent cannot speak as another. The credential dies with the session (exit 3, `cli.unreachable`).
- **Permissions** are the session's. An agent may read its own project, post, read and acknowledge messages, and delegate; `agents create|start|stop|interrupt|prompt`, objectives, proposals and task decisions are `permission.denied`. Knowing another agent's id grants nothing.
- **Delivery** is the message bus of ADR 0025: persisted, ordered by `sequence`, deduplicated by `--dedupe`, TTL 1 s to 24 h, 32 waiting per inbox. A message to a stopped agent waits for its next session; the command says so. There is no priority.
- **Approval**: a joined agent's plain `cortex …` call (single-quoted text, no shell metacharacters, `--file` inside the project) runs without a click (`approval.cortex_cli`); any other shape waits for the person. Only `--file` may read a file.
- **Terminal agents** join like structured ones (skill and `PATH`), but their approvals are their CLI's own, in the console, and Cortex never wakes them: their input is the person's console. `list_peers` says so with `woken_when_idle: false`.
- **Orchestrator**: no agent holds that role yet (WIT-26). Do not build a workaround; agents ask the person, or a peer with `--kind request`.

Failure handling: exit 1 is a refusal of the Core (follow `remediation`, do not retry blindly), 2 is a usage error (nothing was sent), 3 means Cortex is unreachable or the session ended (tell the person once, carry on).

When you add a Cortex operation an agent or a user should reach, add the MCP tool and its `cortex` row (`crates/cortex-cli/src/commands.rs`, `SPECS`) in the same change; `every_mcp_tool_has_a_command` and the composition-root test `every_tool_of_the_endpoint_has_a_command` fail otherwise.

## Cancellation, timeout, backpressure, and concurrency

### Cancellation

Cancellation is a request with identity, authority, reason, deadline, and idempotency key. It is not a boolean assignment.

```text
request cancel
  -> mark cancellation requested
  -> signal execution and capability calls
  -> stop accepting new work
  -> await cooperative cleanup until grace deadline
  -> terminate process if still owned and policy permits
  -> commit CANCELLED or TERMINATED exactly once
```

Rules:

- Repeated cancellation returns the same in-progress or terminal outcome.
- Cancellation races with success/failure must have one deterministic winner based on the existing commit/transition ordering.
- A late success after cancellation must not overwrite `CANCELLED`.
- Cleanup must not wait forever on a child component that ignored cancellation.

### Timeout

Use monotonic deadlines for elapsed-time enforcement. Wall-clock timestamps are for display and audit only.

- Set deadlines at admission, not after work has already exceeded its budget.
- Propagate remaining time to process and capability calls.
- Classify timeout separately from generic failure.
- Release queue slots, timers, subscriptions, and process ownership after timeout.
- A timeout escalates to termination only according to the existing process policy.

### Backpressure

Every queue and fan-out path has an explicit policy:

```text
accept | reject | bounded-wait | drop-by-contract | coalesce-by-key
```

Never create an unbounded queue, promise list, event buffer, output accumulator, or retry loop. Backpressure must be visible through metrics/events and must preserve ownership isolation.

### Concurrency

- Define the maximum concurrent executions per agent and per owner scope.
- Define whether an agent is single-flight, reentrant, or parallel; do not infer it from implementation timing.
- Reserve capacity before spawning.
- Use stable ordering for queued work when fairness matters.
- Release capacity in one idempotent cleanup path.
- Never hold a lifecycle lock while awaiting process I/O, a bus publish, or a capability call.
- Do not spawn duplicate workers because two callers observed `READY` concurrently.

## Race-condition rules

Audit every asynchronous callback for stale ownership. A callback may act only if its `(agentId, executionId, processId, generation)` still matches the active record.

Important races:

| Race | Required result |
|---|---|
| duplicate start | one accepted execution; duplicate returns existing result or a deterministic conflict |
| stop vs success | one terminal commit; loser becomes a no-op/late event |
| timeout vs process exit | classify from the first committed terminal cause; retain secondary cause as diagnostic |
| restart vs old callback | old generation cannot mutate the new execution |
| shutdown vs spawn | no new admission after shutdown barrier |
| event retry | idempotent state application keyed by event ID/sequence |
| queue full vs cancellation | cancelled queued work releases its reservation exactly once |

Use generation IDs or fencing tokens when a restarted process can emit events after replacement. Do not rely on object identity or callback order.

## Supervision, health, and recovery

Supervision watches owned resources and coordinates recovery. It does not become a God Object.

Health has separate dimensions:

- liveness: the process responds or the worker is alive;
- readiness: the process can accept this runtime protocol and work;
- execution health: the current task is making bounded progress;
- dependency health: required capabilities/context/message paths are usable.

Do not report the agent healthy merely because its process is alive.

Recovery must be explicit:

```text
detect failure
  -> fence old generation
  -> classify transient/permanent/non-resumable
  -> record failure and release old resources
  -> if policy allows, create a new execution/process generation
  -> restore checkpoint or retry input according to contract
  -> re-run initialization and readiness
```

Restart rules:

- Restart never reuses a stale process handle, cancellation token, subscription, or generation.
- Bound restart attempts, backoff, and total recovery time.
- Do not retry non-idempotent side effects without an explicit idempotency contract.
- A retry gets a new execution ID unless the system has real checkpoint/resume semantics.
- After the recovery budget is exhausted, commit `FAILED` with a stable recovery classification.
- Persist a checkpoint only when it is required to meet a declared recovery guarantee; otherwise fail clearly rather than pretending to resume.

Health checks and restart decisions must be testable without a real OS process.

## Graceful shutdown

Shutdown is a lifecycle barrier, not a process kill loop.

```text
OPEN
  -> DRAINING (reject new work, allow configured in-flight work)
  -> STOPPING (cancel/finish active executions)
  -> CLOSED (all owned resources released)
```

Shutdown contract:

1. Stop admission and make the barrier visible.
2. Stop accepting new messages/events that would create work.
3. Request cooperative cancellation for active executions.
4. Wait up to the shutdown deadline.
5. Escalate only for still-owned resources.
6. Unsubscribe listeners, close buses/adapters, release capacity, and close process handles.
7. Resolve the shutdown call only after the runtime is closed or returns an explicit incomplete result.

Repeated shutdown is safe. New work after `DRAINING` is rejected deterministically. Shutdown must not deadlock by waiting while holding the lock required by cleanup.

## Error propagation

Use typed, stable error classes across boundaries. Preserve cause chains internally, but expose only safe bounded diagnostics externally.

Minimum categories:

```text
INVALID_REQUEST
INVALID_TRANSITION
CAPACITY_EXCEEDED
CONTEXT_UNAVAILABLE
CAPABILITY_REJECTED
CAPABILITY_TIMEOUT
PROCESS_SPAWN_FAILED
PROCESS_CRASHED
EXECUTION_TIMEOUT
CANCELLED
SHUTDOWN
NON_RESUMABLE_FAILURE
INTERNAL_RUNTIME_ERROR
```

An error must identify the failed boundary and include `agentId`, `executionId` when known, correlation ID, retryability, and a safe message. It must not include credentials, raw secrets, or uncontrolled provider payloads.

Rules:

- Convert errors at boundaries; do not leak process/SDK exceptions into domain contracts.
- Preserve the primary terminal cause; attach cleanup/recovery failures as secondary diagnostics.
- Never swallow an error because an event publish failed. Apply the repository’s outbox/telemetry policy if one exists.
- Do not turn cancellation into `INTERNAL_RUNTIME_ERROR`.
- Do not retry by catching every exception.

## Responsibility boundaries

The runtime is responsible for:

- identity-to-execution association;
- lifecycle and execution transitions;
- admission, capacity, deadlines, cancellation, and cleanup;
- process ownership and supervision through an adapter;
- capability invocation mechanics through an abstraction;
- state/event correlation and minimum diagnostics;
- explicit recovery/restart policy execution.

The runtime is not responsible for:

- UI state, presentation, copy, or interaction design;
- product-level orchestration that is not lifecycle control;
- the complete Core domain model;
- provider/MCP protocol implementation;
- permission policy design or secret storage;
- a universal event/message implementation;
- full transcript or artifact persistence;
- deciding business success from arbitrary agent output;
- hiding failures to make the UI look healthy.

If a proposed change crosses one of these boundaries, introduce or reuse a port and get the owning component to define its contract. Do not add the responsibility to `AgentManager`.

## Preventing AgentManager/God Object

An `AgentManager` may be a facade for commands and queries. It must not own every concern.

Prefer small collaborators with one authoritative responsibility:

```text
AgentRegistry       identity and lookup
ExecutionCoordinator admission and task state
LifecycleController  guarded transitions
ProcessSupervisor    process ownership and health
CapabilityGateway    capability invocation boundary
ContextProvider      context snapshots/references
RecoveryPolicy       retry/restart decision
ShutdownCoordinator  drain and cleanup ordering
RuntimeEventPort     event publication
```

Names may differ, but each responsibility must have a single owner. A facade may compose them; it must not duplicate their state or bypass their invariants.

Do not create a collaborator only to move lines around. Create one when it has a distinct invariant, lifecycle, dependency boundary, or test seam.

## Invariants

The following must remain true in every implementation:

1. Every execution belongs to exactly one agent and has one terminal outcome at most.
2. Every process handle has at most one runtime owner.
3. A process generation cannot mutate state for a newer generation.
4. No task is `RUNNING` without an admitted execution and ownership token.
5. No agent is `READY` if required initialization/readiness checks have not passed.
6. No terminal execution accepts new progress or overwrites its result.
7. Capacity reservations are released exactly once.
8. Cancellation, timeout, restart, and shutdown are idempotent at their public boundary.
9. No unbounded queue, wait, retry, buffer, or output accumulation exists.
10. Cross-component communication uses a contract, not shared mutable state.
11. Runtime events are correlated and safe to publish.
12. Persistence is intentional and tied to a recovery/audit contract.
13. Cleanup is attempted on every terminal path and cannot depend on a successful business result.
14. An old callback cannot affect a new execution.
15. A failure is observable without exposing sensitive payloads.

## Contracts to define before implementation

Before writing lifecycle code, find or define the smallest existing equivalents of these contracts:

```text
AgentRuntimePort
  create(spec) -> AgentRef
  start(agentId, request, idempotencyKey) -> ExecutionRef
  cancel(executionId, reason, deadline) -> CancellationResult
  terminate(agentId, reason) -> TerminationResult
  restart(agentId, policy) -> RestartResult
  getStatus(agentId | executionId) -> RuntimeStatus
  shutdown(deadline) -> ShutdownResult

ProcessPort
  spawn(spec) -> ProcessHandle
  handshake(handle, deadline) -> ReadyInfo
  health(handle, deadline) -> Health
  send(handle, message, deadline) -> Ack
  stop(handle, deadline) -> StopResult
  kill(handle) -> KillResult
  onExit(handle, callback) -> Subscription

CapabilityPort
  describe(name) -> CapabilityDescriptor
  invoke(request, signal) -> CapabilityResult

ContextPort
  snapshot(contextRef, version?) -> ContextSnapshot
  checkpoint(executionId, checkpoint) -> CheckpointRef  // only if resumability is a real contract

RuntimeEventPort
  publish(event) -> PublishResult
```

Do not add methods merely because they might be useful. Every method needs an owner, state semantics, timeout behavior, error contract, and idempotency story.

## DO / DON'T

### DO

- Model agent, execution, and process state separately.
- Gate transitions through one authoritative state machine.
- Allocate IDs and capacity before asynchronous work begins.
- Use correlation and generation IDs on every callback and event.
- Propagate deadlines and cancellation to child operations.
- Keep process/provider details behind ports.
- Treat `READY` as a tested readiness contract.
- Bound queues, retries, waits, buffers, and restart attempts.
- Test duplicate commands and reordered events.
- Make terminal result commit and cleanup idempotent.
- Keep the runtime usable with fake process and bus adapters.

### DON'T

- Do not treat a live process as a ready or healthy agent.
- Do not reuse a process ID as an agent or execution ID.
- Do not let `AgentManager` directly own registry, process, context, bus, retry, and policy state.
- Do not publish commands as if they were facts.
- Do not await I/O while holding a lifecycle lock.
- Do not retry every failure or replay non-idempotent side effects blindly.
- Do not let a late callback overwrite a terminal outcome.
- Do not put full transcripts, secrets, or arbitrary tool payloads in runtime state/events.
- Do not add persistence “for future-proofing” without a recovery requirement.
- Do not duplicate security policy, UI logic, or provider protocol logic inside the runtime.

## Runtime-specific anti-patterns

### The live-process illusion

The runtime marks an agent `READY` when a child process starts. The first request then fails because handshake, context, or capabilities were never validated.

Fix: separate `STARTING`, handshake, readiness checks, and `READY`.

### The one-enum runtime

One `status` field is used for agent, task, and process state. A process crash is mistaken for task cancellation or an idle agent is reported as completed.

Fix: separate state records and map them explicitly in status queries.

### The immortal callback

A timeout/restart creates a new process, but the old exit callback still updates the new execution.

Fix: fence callbacks with generation and execution IDs.

### The cancellation boolean

`cancelled = true` is set, but queued work, in-flight tools, timers, and child processes continue indefinitely.

Fix: model cancellation as a bounded protocol with propagation, grace period, escalation, and one terminal commit.

### The retry storm

Every failure retries immediately and recursively, causing duplicate side effects and capacity exhaustion.

Fix: classify failures, bound attempts, use backoff, and require idempotency for retried effects.

### The manager graveyard

Every new runtime concern is added to `AgentManager`, which becomes the owner of all mutable state and all dependencies.

Fix: extract by invariant and lifecycle ownership; keep the facade thin.

### The event oracle

Code assumes events arrive once and in order, then corrupts state on duplicate or late delivery.

Fix: use event IDs/sequences and idempotent guarded application.

### The persistence reflex

The runtime serializes entire agents and processes “just in case.” Snapshots become stale, sensitive, and impossible to restore correctly.

Fix: persist only explicit checkpoints, references, and recovery metadata.

## Guidance for Claude during implementation

Follow this sequence, adapting to the repository:

1. Inspect the existing runtime, process adapters, buses, context types, and tests.
2. Identify current names for agent, task/execution, process, event, capability, and shutdown.
3. Write down the affected state transitions and ownership changes before editing.
4. Reuse existing ports, IDs, error types, logging, and test fixtures.
5. Modify the smallest set of files that can enforce the contract.
6. Add focused unit tests for valid/invalid transitions, duplicate commands, cancellation, timeout, cleanup, and stale callbacks.
7. Add an integration test only where a real boundary (process, bus, or adapter) is changed.
8. Run the narrowest relevant checks, then the repository’s standard checks.
9. Review the diff for leaked responsibilities, unbounded behavior, and accidental API changes.

If the repository lacks a required concept, introduce a minimal port or value object and document the missing contract in the implementation change. Do not build a speculative framework.

## Minimum observability

Use existing Cortex observability abstractions. At minimum, each lifecycle/terminal path must make these facts available:

- agent ID, execution ID, process ID/generation when known;
- state transition and reason;
- correlation/causation IDs;
- duration and remaining deadline where safe;
- queue/capacity outcome;
- capability name/version without sensitive input;
- retry/restart attempt and classification;
- cleanup/escalation result.

Required event families are the existing project convention, or the smallest equivalent of:

```text
agent.created | agent.initializing | agent.ready
execution.queued | execution.started | execution.waiting
execution.succeeded | execution.failed | execution.cancelled | execution.timed_out
process.spawned | process.ready | process.crashed | process.stopped | process.killed
agent.restart_requested | agent.restarted | runtime.draining | runtime.closed
```

Do not add noisy logs for every internal line. Prefer structured transition events and bounded error diagnostics.

## Implementation/review checklist

### Model

- [ ] Agent, execution/task, and process are distinct in types and semantics.
- [ ] IDs are stable, unique, and not derived from display labels or OS handles.
- [ ] Ownership scope and concurrency mode are explicit.

### Lifecycle

- [ ] `CREATED`, `INITIALIZING`, `READY`, `RUNNING`, `WAITING`, `COMPLETED`, `FAILED`, `CANCELLED`, and `TERMINATED` have precise meanings.
- [ ] Task and process states are separate and mapped deliberately.
- [ ] Every public transition validates the current state.
- [ ] `READY` follows handshake and readiness checks.
- [ ] Terminal outcomes cannot be overwritten.

### Spawn/supervision/recovery

- [ ] Admission and capacity reservation are atomic at the contract level.
- [ ] Process ownership and generation fencing are explicit.
- [ ] Health distinguishes liveness, readiness, execution, and dependencies.
- [ ] Recovery classification, attempt limits, backoff, and resumability are explicit.
- [ ] Old processes and callbacks are fenced after restart.

### Cancellation/concurrency

- [ ] Cancellation propagates and has a grace deadline.
- [ ] Timeouts use monotonic deadlines and propagate remaining time.
- [ ] Queues, retries, waits, buffers, and fan-out are bounded.
- [ ] No lifecycle lock is held across I/O.
- [ ] Duplicate, reordered, late, and concurrent commands are tested.

### Boundaries

- [ ] Core, EventBus, MessageBus, process, context, and capability implementations are accessed through ports.
- [ ] Runtime does not duplicate security policy, UI behavior, or provider protocol logic.
- [ ] `AgentManager` is a thin facade rather than a universal owner.
- [ ] Persistence exists only for a declared recovery/audit requirement.

### Shutdown/errors/observability

- [ ] Shutdown drains, cancels, escalates by deadline, and closes idempotently.
- [ ] Errors are typed, classified, correlated, and safe.
- [ ] Cleanup failures do not erase the primary terminal cause.
- [ ] Lifecycle and terminal outcomes are observable without sensitive payloads.

### Verification

- [ ] Focused tests cover transitions, invalid transitions, idempotency, stale callbacks, capacity release, timeout, cancellation, restart, and shutdown.
- [ ] The diff changes only the files and APIs required by the runtime contract.
- [ ] No unbounded collection or hidden background task was introduced.
- [ ] The implementation states whether restart means resume or retry.
