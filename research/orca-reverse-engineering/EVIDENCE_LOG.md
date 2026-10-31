# Evidence log: Orca agent communication

Target: Orca desktop app, installed at `C:\Users\artur\AppData\Local\Programs\orca`.
Method: static reading of the packed bundle `resources\app.asar` and the on-disk manifests. No binary was executed, no live IPC was exercised, no network calls were made.

Labels: **FACT** = directly observed in the artifact. **INFERENCE** = strongly supported interpretation. **HYPOTHESIS** = plausible, unverified.

| ID | Label | Observation | Source | Confidence |
|---|---|---|---|---|
| E1 | FACT | Inter-agent message type `worker_done`. Payload is JSON and must contain a non-empty `dispatchId` string. | `app.asar`, function `B8n` (bundle line 3299) | high |
| E2 | FACT | A `worker_done` is accepted only when `dispatchId` and `taskId` match the expected pair. Otherwise it is rejected with `invalid_payload` or a mismatch. `heartbeat` is a separate kind. | `app.asar`, function `xcr` (line 3315) | high |
| E3 | FACT | Undelivered unread messages are read from a DB by `mailboxHandle`, with type exclusions, excluded IDs, and a limit of 50. | `app.asar`, `getUndeliveredUnreadMessages` (line 3299) | high |
| E4 | FACT | Delivery is per mailbox, guarded by an in-flight set, has a held-delivery state (`heldDeliveryId`), and checks `host.isWorkingNow` before delivering. | `app.asar` (line 3299) | high |
| E5 | FACT | Protocol versioning: `protocol_version >= 3` gates `worker_done` sequencing, and `runtimeEpoch` is compared. | `app.asar` (line 3315) | high |
| E6 | FACT | Notice shape `{message:"mail-notice", mailbox, dispatchId, messages:[{messageId, runId, from}]}`. | `app.asar` (line 3299) | high |
| E7 | FACT | Mailbox state uses SQLite: a module `profile-state-sqlite-authority-*.js` and readers such as `opencode-sqlite-session-path.js` and `foreign-sqlite-reader-entry.js` are shipped. | `app.asar` file index | medium (module names only; schema not read) |
| E8 | FACT | Message kinds include `escalation`, with fields `prior` and `task_id`. | `app.asar`, `insertMessage` call (line 3323) | high |
| E9 | FACT | The `orchestration` module is a folder of about ten files: `orchestration-worker-specs`, `-dispatch-refusal-contract`, `-ask-timeout`, `-caller-status`, `-check-output`, `-worker-settlement`, `-mutation-recovery`, `-recovery-command`, `-compatibility-envelope`, `-compatibility-evidence`, `check-keepalive`. | `app.asar` file index | high |
| E10 | FACT | The `orca-cli` command is written as a shim. Install uses a temp dir `.orca-cli-<pid>-<uuid>` and then a rename into place. | `app.asar` (line 1394) | high |
| E11 | FACT | `resources\skills\current-manifest.json` (schema v3) declares skills `orchestration` (3,876 bytes) and `orca-cli` (2,312 bytes), each with SHA-256 digests. The skill text is not extracted to disk. | `current-manifest.json` | high |
| E12 | FACT | `resources\relay\wsl\` ships `wsl-agent-hook-relay.js` (~864 KB), `claude-profile-wsl.cjs`, and `opencode-sqlite-reader.cjs`. | directory listing | high |
| E13 | FACT | Orca also ships `skill-data\core` (about 39 KB) and `skill-data\electron`, etc. These are browser and Electron automation skills, not the orchestration skill. | directory listing | high |
| E14 | FACT | No matches for the activation-button handler in the bundle with the strings tried (`enable orchestration`, `activate orchestration`). | `app.asar` grep | high (negative result, narrow search) |
| E15 | FACT (partial) | REA `analyze_javascript_application` on `app.asar` hit its 300 s server deadline (`provider_timeout`, task `kgbm908wa`). Retained partial evidence `ev_932f354a…` (view summary, digest `a4aa27c5…`) reports: 4,377 relevant files, 534 JavaScript files parsed, **3,821 not examined**, 0 parse failures. Electron: 3 browser windows, 16 explicit web-preference blocks, 0 preload entrypoints, 0 utility processes, 0 native addons. IPC: 23 operations (18 literal channels, 5 dynamic), 17 main handlers, 4 renderer transmissions, 2 renderer listeners, 2 unpaired literal transmissions. Request extraction: 0 relations. Application and semantic graphs are **partial** (4,092 and 95,940 unknowns). | REA partial view of `ev_932f354a…` | high for counts, low for completeness |
| E16 | LIMITATION | The partial result does not name the orchestration channels or the mailbox. Dynamic IPC channel expressions remain unresolved by design. A retry on `source_paths` for the orchestration chunks was not attempted in this pass. | REA view limitations | — |

## Unresolved questions
1. The exact SQLite schema of the mailbox (table and column names). Needs a read of the authority module.
2. The text of the `orchestration` and `orca-cli` SKILL.md files, to test whether the skill is identical across CLIs (Q02). They sit inside `app.asar` and were not extracted.
3. Whether the `mail-notice` is pushed into an idle session or whether the agent polls (H4).
4. The activation-button handler (H5). The search above was narrow and found nothing.
5. Which CLIs have adapters beyond the WSL relay.
