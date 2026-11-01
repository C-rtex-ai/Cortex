# Orca communication protocol (as observed)

Labels per `EVIDENCE_LOG.md`.

## Message structure
- Fields seen on mailbox rows: `id`, `from` / `from_handle`, `to` / recipient handle, `subject`, `body`, `type`, `run_id`, `thread`/`prior` (for escalation), `task_id`. (FACT for field names in E3, E8; the full column list is unresolved.)
- Typed kinds seen: `worker_done`, `heartbeat`, `escalation`, plain mail (`kind: "mail"`). (FACT, E1, E2, E8)

## Agent identification
- Agents are addressed by a **mailbox handle** (`mailboxHandle`) and a **run ID** (`run_id`). (FACT, E3, E6)
- The `from` field carries the sender's handle. (FACT, E6)
- Identity is host-assigned. The bundle shows no agent-supplied identity check beyond the handle (INFERENCE).

## Task delegation and completion
- A dispatch has a `dispatchId`. A task has a `taskId`.
- `worker_done` must carry both. The host accepts it only when they match the expected dispatch (FACT, E1, E2).

## Synchronization
- Per-mailbox in-flight set prevents double delivery (FACT, E4).
- `protocol_version >= 3` sequences `worker_done`. `runtimeEpoch` rejects completions from a previous runtime generation (FACT, E5).
- Held delivery (`heldDeliveryId`) defers a delivery while the recipient is working (FACT, E4).

## State persistence
- Mailbox state is in SQLite (FACT, E7). Retrieval is ordered by undelivered and unread status with a limit of 50 (FACT, E3).

## Open
- Full schema, ack semantics, retry and TTL behaviour.
