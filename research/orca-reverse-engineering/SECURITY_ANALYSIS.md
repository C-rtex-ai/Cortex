# Orca security analysis (static)

Scope: only what the shipped bundle shows. No live service was accessed and no access control was bypassed.

## Trust boundaries (INFERENCE)
- Agent CLI <-> `orca-cli` shim <-> Orca host. The shim is a local executable on PATH, so any process running as the user can invoke it.
- Mailbox content is data written by agents. Whether it is treated as untrusted when injected into another agent's prompt is UNRESOLVED.

## Attack surfaces
1. **Local command injection via the shim:** the shim is on PATH and runs as the user. Any local process can call it (INFERENCE).
2. **Forged completion:** `worker_done` is checked against `dispatchId` and `taskId` (FACT, E1, E2). Strong, but only if the IDs are unguessable. Entropy is UNRESOLVED.
3. **Prompt injection between agents:** messages are delivered into agent sessions as `mail-notice` (FACT, E6). A malicious or confused agent can craft a message that instructs the recipient. No sanitization was found in the parts read (INFERENCE).
4. **Skill tampering:** digests exist in the manifest (FACT, E11). Whether they are enforced at load time is UNRESOLVED.
5. **Race conditions:** in-flight guard and epoch checks exist (FACT, E4, E5). Their correctness under concurrency is not tested.

## Defensive recommendations (for Cortex)
- Authenticate the shim with a per-user secret (Cortex already has a DPAPI-sealed token from SEC-002).
- Wrap all inter-agent message bodies as untrusted data in prompts.
- Verify skill digests on each activation, not only at install.
- Keep a sender-scope check on every post (Cortex already has `belongs()`).
