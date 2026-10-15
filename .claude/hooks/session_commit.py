"""Claude Code hooks: commit what this session changed before the session's turn ends.

  track  PostToolUse on Edit|Write|NotebookEdit: remembers each repository file this session edits.
  stop   Stop: if any of those files still has uncommitted changes, blocks the stop once and asks Claude
         to commit them, on a new branch when the work is significant.

Only files edited through those tools are tracked, so parallel sessions' changes are never claimed.
The per-session lists live inside the git directory (never in the working tree), one file per session,
and lists older than 14 days are pruned. Any failure exits quietly, because a broken hook must not block work.
"""

import json
import os
import subprocess
import sys
import time

PRUNE_AFTER_SECONDS = 14 * 24 * 3600
MAX_LISTED = 40


def git(args, cwd):
    return subprocess.run(
        ["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace"
    )


def repo_root(cwd):
    result = git(["rev-parse", "--show-toplevel"], cwd)
    return result.stdout.strip() if result.returncode == 0 else None


def state_dir(root):
    common = git(["rev-parse", "--git-common-dir"], root).stdout.strip()
    if not os.path.isabs(common):
        common = os.path.join(root, common)
    path = os.path.join(common, "claude-session-files")
    os.makedirs(path, exist_ok=True)
    return path


def session_list(root, session_id):
    safe = "".join(c for c in (session_id or "") if c.isalnum() or c in "-_") or "unknown"
    return os.path.join(state_dir(root), safe + ".txt")


def repo_relative(root, path):
    try:
        rel = os.path.relpath(os.path.abspath(path), root)
    except ValueError:  # another drive on Windows
        return None
    if rel == ".." or rel.startswith(".." + os.sep) or os.path.isabs(rel):
        return None
    return rel.replace(os.sep, "/")


def read_list(path):
    if not os.path.exists(path):
        return []
    with open(path, encoding="utf-8") as handle:
        return list(dict.fromkeys(line.strip() for line in handle if line.strip()))


def prune(directory):
    cutoff = time.time() - PRUNE_AFTER_SECONDS
    for name in os.listdir(directory):
        full = os.path.join(directory, name)
        if os.path.isfile(full) and os.path.getmtime(full) < cutoff:
            os.remove(full)


def track(event):
    tool_input = event.get("tool_input") or {}
    path = tool_input.get("file_path") or tool_input.get("notebook_path")
    root = repo_root(event.get("cwd") or os.getcwd())
    if not path or not root:
        return
    rel = repo_relative(root, path)
    if not rel:
        return
    target = session_list(root, event.get("session_id"))
    if rel not in read_list(target):
        with open(target, "a", encoding="utf-8") as handle:
            handle.write(rel + "\n")
    prune(os.path.dirname(target))


def stop(event):
    if event.get("stop_hook_active"):
        return  # already continuing because of this hook: never block twice
    root = repo_root(event.get("cwd") or os.getcwd())
    if not root:
        return
    files = read_list(session_list(root, event.get("session_id")))
    if not files:
        return
    dirty = []
    for start in range(0, len(files), 100):
        status = git(["status", "--porcelain", "--untracked-files=all", "--", *files[start:start + 100]], root)
        dirty += [line for line in status.stdout.splitlines() if line.strip()]
    if not dirty:
        return
    branch = git(["rev-parse", "--abbrev-ref", "HEAD"], root).stdout.strip() or "unknown"
    listed = "\n".join("  " + line for line in dirty[:MAX_LISTED])
    if len(dirty) > MAX_LISTED:
        listed += f"\n  ... and {len(dirty) - MAX_LISTED} more"
    reason = (
        "Before you finish: files you edited in this session have uncommitted changes:\n"
        f"{listed}\n"
        f"Current branch: {branch}.\n"
        "The user asked for this session's work to be committed at the end of every session:\n"
        "- Stage only what this session changed. If a file also holds another session's uncommitted edits,"
        " stage just your hunks (git diff <file> > p, cut the foreign hunks, git apply --cached p).\n"
        "- Include files you changed through commands (lockfiles, generated output) when they belong to this work.\n"
        "- If the work is significant (a feature, a behaviour-changing fix, a migration, anything worth reviewing"
        " on its own) and you are on the default branch, create a branch first: feat/<slug>, fix/<slug> or"
        " chore/<slug>. Small follow-ups stay on the current branch.\n"
        "- Write the message in Portuguese, like the repository history, ending with the Co-Authored-By line.\n"
        "- Do not push. Then tell the user in one line what you committed and on which branch.\n"
        "If the user said not to commit in this session, skip it and say so in one line."
    )
    print(json.dumps({"decision": "block", "reason": reason}))


def main():
    mode = sys.argv[1] if len(sys.argv) > 1 else ""
    try:
        event = json.load(sys.stdin)
        if mode == "track":
            track(event)
        elif mode == "stop":
            stop(event)
    except Exception:  # noqa: BLE001 - a hook must fail open
        pass
    sys.exit(0)


if __name__ == "__main__":
    main()
