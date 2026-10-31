# Orca architecture (reconstructed)

Evidence labels refer to `EVIDENCE_LOG.md`. Components marked INFERENCE are interpretations of shipped names and code paths.

## Components
| Component | Evidence | Label |
|---|---|---|
| Orca host (Electron main process) | E3, E4 (delivery loop, DB access) | FACT for the loop, INFERENCE for "main process" |
| Mailbox store (SQLite) | E3, E7 | FACT (store), schema unresolved |
| Dispatch and settlement (`orchestration-worker-settlement`, `check-keepalive`) | E9 | FACT (module names), behavior INFERENCE |
| `orca-cli` shim on PATH | E10 | FACT |
| `orchestration` skill (per agent) | E11 | FACT (manifest), text unread |
| WSL relay (`wsl-agent-hook-relay.js`) | E12 | FACT (file), role INFERENCE |

## Mermaid diagram (INFERENCE)
```mermaid
flowchart LR
  B[Activation button] --> I[Installer]
  I --> S[orchestration skill]
  I --> C[orca-cli shim on PATH]
  A1[Agent A CLI] -->|orca-cli| H[Orca host]
  A2[Agent B CLI] -->|orca-cli| H
  H --> DB[(SQLite mailbox)]
  H -->|mail-notice when idle| A1
  H --> D[Dispatch and settlement loop]
  D -->|worker_done validated by dispatchId and taskId| DB
```

## Data and message flows
1. **Dispatch:** host assigns a task and creates a `dispatchId`. Worker receives it through the skill-driven CLI.
2. **Message:** agent calls `orca-cli` -> host writes to mailbox table for `mailboxHandle`.
3. **Delivery:** host reads undelivered unread rows (limit 50, typed exclusions), marks in-flight, and sends `mail-notice` when the recipient is not working (E3, E4, E6).
4. **Completion:** worker sends `worker_done` with `dispatchId` and `taskId`. Host validates, sequences (protocol v3+), and settles the task (E1, E2, E5).
5. **Escalation:** host or worker writes an `escalation` message with `prior` and `task_id` (E8).

## Not established
- Whether a `heartbeat` is periodic (kind exists, E2).
- Recovery path for a crashed host (`orchestration-mutation-recovery`, name only).
