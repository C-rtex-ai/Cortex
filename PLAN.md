# PLAN: one-click, skill-driven agent communication

**Goal.** A user clicks one button in Cortex, and running agents (Claude Code, Codex, OpenCode) can dispatch work to each other, ask each other questions, and report completion. The user configures no MCP server.

**Basis.** Orca's shipped design, from `research/orca-reverse-engineering/`:
host-side mailbox, `dispatchId`-correlated `worker_done`, `mail-notice` delivery, a PATH shim (`orca-cli`), and a skill with a pinned digest. Evidence labels are in `EVIDENCE_LOG.md`. The Orca bundle is only partly read (see Open questions).

## 1. What Cortex already has (reuse, do not rebuild)

| Piece | Where (verified with graft) |
|---|---|
| Message model, TTL, inbox cap, ack/expire | `cortex-domain` `MessageLog`, `MAX_PENDING_PER_READER`, `message.inbox_full` |
| Post and ack use cases | `cortex-application/src/messages.rs`: `post_message`, `ack_message_as` |
| Persistence port and inbox notifier | `MessageRepository` port, `InboxNotifier` (backend not yet verified) |
| Agent permissions | `cortex-domain/src/permission.rs`: agents may read and use `PostMessage`/`AckMessage` only |
| Objectives, tasks, reassignment, pause/resume | S05 to S15 (see memory) |
| Local API for clients | `cortex-mcp` `McpServer`, tokened loopback endpoint |
| Event Bus | `cortex-infrastructure/src/event_bus.rs` |
| Sealed local token | SEC-002 (DPAPI), commit `3df1689` |

**Decision:** keep Cortex's message model. Do not copy Orca's schema. Cortex's inbox cap and TTL are stricter than what Orca's shipped code shows.

## 2. Gaps

1. **One-click activation.** No installer that writes the skill and CLI into each runtime.
2. **Agent-facing CLI.** No `cortex` shim on PATH. Agents currently need MCP configured.
3. **Typed completion.** No `worker_done` message with `dispatchId`/`taskId` correlation (verify first, step 0).
4. **Push delivery.** No `mail-notice` injected into an idle session (verify first, step 0).
5. **Protocol version and epoch** on completion messages.
6. **Skill digest verification** at activation.

## 3. Design

- **Transport:** the shim calls the existing `cortex-mcp` loopback endpoint with the sealed token. No new server, no second protocol.
- **Skill:** one `cortex-orchestration` skill, identical for every CLI, delivered by the installer. Its digest is recorded in a manifest and checked on each activation.
- **Activation button:** idempotent. It installs the skill for each detected runtime, writes the shim to a user-PATH directory (temp file then rename, as Orca does), and verifies digests.
- **Delivery:** when a recipient is idle, `InboxNotifier` sends a `mail-notice` through the runtime adapter. Message bodies are wrapped as untrusted data.
- **Completion:** `worker_done` requires `dispatchId` and `taskId` matching the dispatch. Stale runtime epochs are rejected.
- **Security:** the shim authenticates with the sealed token. Posting keeps the existing `belongs()` scope check.

## 4. Steps (each with a verification)

**Step 0. Verify the unknowns (no code change).**
- Read the `MessageRepository` implementation and confirm persistence.
- Find whether any runtime adapter (`cortex-runtime-claude-code`, `-codex`, `-opencode`) already injects inbox content.
- Verify: a short written note in this file with file:line for each answer. Gate for steps 2 and 4.

**Step 1. Typed completion message.** Add a `worker_done` kind with `dispatchId`/`taskId`, validated in `messages.rs`.
- Verify: unit tests for match, mismatch, and malformed payload, in the style of `messages/tests.rs`.

**Step 2. Epoch and version field.** Add `protocol_version` and `runtime_epoch` to completion messages. Reject stale epochs.
- Verify: test that a completion from a previous epoch is refused.

**Step 3. `cortex` CLI shim.** A thin binary that reads the endpoint and token and calls `post_message`, `ack_message`, and `list_inbox` over the existing MCP endpoint.
- Verify: a shim test against a fake endpoint, plus a manual call with the real app.

**Step 4. Push delivery of `mail-notice`.** Only if step 0 says it is missing. Deliver through the runtime adapter when the recipient is idle. Wrap bodies as untrusted.
- Verify: a test that an idle recipient gets the notice once and a busy one waits. Tests must not claim a real-CLI result unless it was run.

**Step 5. Skill and manifest.** Write `cortex-orchestration` SKILL.md and a manifest with digests. The installer verifies on each activation.
- Verify: tampering a skill file makes activation fail with a clear error.

**Step 6. One-click activation.** A UI button (in `apps/desktop/ui`) that runs the installer for each detected runtime. Idempotent.
- Verify: click twice, check the result is identical. Check the UI at phone-free desktop size with the `cortex-interface` skill.

**Step 7. End-to-end.** Two agents, one dispatch, one `worker_done`. Restart one agent mid-task and check the completion still settles.
- Verify: the E2E recipe in memory (`cortex-ui-e2e-cdp`) and the MCP E2E path. Report the actual results.

## 5. Open questions (must answer before step 4)
1. Mailbox schema and orchestration IPC channels in Orca. The full REA pass hit its 300 s deadline (task `kgbm908wa`). Partial evidence (`ev_932f354a…`) covers 534 of 4,355 sources, and 3,821 sources were not examined. Next step: retry REA with `source_paths` on the orchestration chunks, or raise `analysis_timeout_ms`.
2. Whether Orca's skill text matches across CLIs (Q02).
3. Whether Orca pushes or polls (H4).
4. The activation button path in Orca (H5).

## 6. Risks
- **Prompt injection between agents.** Mitigation: untrusted wrapping, scope checks.
- **Shim on PATH runs as the user.** Mitigation: sealed-token auth on every call.
- **Runtime-specific delivery.** Each CLI injects differently. Mitigation: step 0 inventory first.
- **Scope creep.** Keep to steps 0 to 7. Do not add a new orchestration engine; Cortex already has one.

## 7. Features to adopt from Orca
- Dispatch-ID correlation on completion.
- Shim plus skill, no MCP config for the user.
- Pinned skill digests.
- Epoch-checked completion.

## 8. Features Cortex should do differently
- Keep the per-agent permission matrix. Orca's shipped code does not show one.
- Keep the inbox cap and TTL. Do not drop them for throughput.
- Keep the Event Bus as the single source of truth for message events.
- Seal the token with DPAPI. Do not rely on a plain file.

## 9. Process
- Before implementation, find or create the Linear issue (per the repo CLAUDE.md, section 5). Do not start without it.
- Work on a branch, not `main`. Current branch is `fix/audit-findings`, which has unrelated uncommitted changes. Keep this work on its own branch.
- Commit only on explicit request.

## Complexity estimate
Medium. Steps 1, 2, 3 are small and reuse existing code. Steps 4 and 6 depend on runtime adapters and are the largest risk.
