# Orca agent communication: executive summary

**Status:** partial. Static analysis of the installed Orca bundle. Full REA output and the activation-button path are still open. See `EVIDENCE_LOG.md`.

## Main discoveries (FACT, see EVIDENCE_LOG)
- Agents do not message each other directly. Messages go to a **host-side mailbox** keyed by `mailboxHandle`, persisted in SQLite (E3, E7).
- Delivery is **host-driven**: the host checks whether the recipient is busy, holds or sends a `mail-notice`, and tracks in-flight deliveries (E4, E6).
- Completion is a typed message, `worker_done`, that must carry a `dispatchId` and `taskId` matching the dispatch. Mismatches are rejected (E1, E2). This is the core correlation mechanism.
- The protocol is versioned (`protocol_version >= 3`) and epoch-checked (`runtimeEpoch`), which guards against stale workers (E5).
- The agent-facing surface is a **CLI shim** (`orca-cli`) installed on PATH, plus a **skill** whose digest is pinned in a manifest (E10, E11). The skill tells the agent how to call the shim.

## Overall architecture (INFERENCE, medium-high confidence)
```
Activation -> install skill + orca-cli shim -> agents call orca-cli
orca-cli   -> Orca host (mailbox DB, dispatch/settlement loop) -> mail-notice pushed to idle agents
```

## Most important competitive insights
1. **The "no MCP config" experience comes from installing a shim and a skill, not from a server the user must register.** This is the key product idea to copy.
2. **Correlation by dispatch ID** (`dispatchId` + `taskId` on `worker_done`) makes completion claims verifiable. A stale or forged completion is rejected.
3. **Versioned, epoch-checked protocol** lets the host survive worker restarts.
4. **Pinned skill digests** in a manifest, so the host can tell whether an installed skill has been changed.

## What Orca does not show (open)
- Whether skills are identical across CLIs (Q02).
- Whether delivery polls or pushes (H4).
- The activation button handler (H5).

Cortex comparison and recommendations: see `CORTEX_GAP_ANALYSIS.md` and the root `PLAN.md`.
