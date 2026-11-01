# Orca vs Cortex: gap analysis

Cortex facts below come from the code graph (graft), not from reading whole files.

| Orca capability | Observed mechanism (Orca) | Cortex equivalent | Gap |
|---|---|---|---|
| Host-side mailbox | SQLite mailbox keyed by handle (E3, E7) | `MessageLog` (cortex-domain), `MessageRepository` port, `InboxNotifier` (cortex-application `messages.rs`) | Cortex has it. Persistence backend not verified. |
| Post and ack | Mail write, read by handle | `post_message_as`, `ack_message_as`; permissions allow agents `PostMessage`/`AckMessage` only | None for the core. Covered by tests. |
| Inbox limits and expiry | Batch limit 50 (E3) | `MAX_PENDING_PER_READER`, `message.inbox_full`, TTL `message.expired` | Cortex is stricter. Keep. |
| Dispatch and completion | `dispatchId` + `taskId` on `worker_done` (E1, E2) | Objectives, tasks, reassignment (S05 to S14), execution supervisor (S12) | **Gap:** no typed `worker_done` with ID correlation verified. |
| Protocol versioning and epochs | `protocol_version`, `runtimeEpoch` (E5) | Not verified | **Gap** (verify first). |
| Push into idle sessions (`mail-notice`) | Host delivers into the recipient when not working (E4, E6) | Not verified | **Gap** (verify first). |
| One-click activation | Activation button installs skill and shim (E10, E11) | Not found. Cortex uses an MCP server (`cortex-mcp`) that users configure. | **Main gap.** |
| CLI shim on PATH | `orca-cli` (E10) | Not found. | **Gap.** |
| Skill with pinned digest | `current-manifest.json` (E11) | Cortex has `.claude/skills` and `skills-lock.json` in the repo, but not a runtime-installed skill. | Partial. |
| Heartbeat | `heartbeat` kind (E2) | Supervisor and liveness exist (S12). Not verified as heartbeat. | Verify. |
| Escalation | `escalation` message (E8) | Not verified. | Gap (small). |
| Ask with timeout | `orchestration-ask-timeout` (E9, name only) | Not verified. | Verify. |

## What Cortex already has that Orca's shipped code does not show
- A domain-level permission matrix for agents (`an_agent_may_only_read_and_use_the_message_bus`).
- Event Bus (`event_bus.rs`), so message events are observable.
- Scope checks on posting (`belongs(agent, channel, objective)`).

## Recommendation
Reuse the message bus and the MCP endpoint. Add a one-click installer and a thin `cortex` CLI shim that calls the existing local endpoint, plus a skill whose digest is verified. Do not replace the message model. See `PLAN.md` in the repo root.
