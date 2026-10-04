"""PreToolUse hook for the Workflow tool.

Rewrites the workflow script so that every agent() call goes through a
wrapper that forces model 'sonnet' and refuses any agent beyond MAX_AGENTS
(the refused call throws, so parallel()/pipeline() see it as null).
Nested workflow() calls are denied (their child scripts would bypass the cap);
saved workflows run by name cannot be rewritten, so they ask the user.
"""

import json
import re
import sys

MAX_AGENTS = 15
MODEL = "sonnet"
MARKER = "__cappedAgent"

WRAPPER = f"""
const {MARKER}Count = {{ n: 0 }};
const {MARKER} = (prompt, opts) => {{
  if (++{MARKER}Count.n > {MAX_AGENTS}) {{
    throw new Error('workflow-guard: limit of {MAX_AGENTS} agents per workflow reached');
  }}
  return agent(prompt, {{ ...(opts || {{}}), model: '{MODEL}' }});
}};
"""

AGENT_CALL = re.compile(r"(?<![\w$.])agent\s*\(")
WORKFLOW_CALL = re.compile(r"(?<![\w$.])workflow\s*\(")


def decide(decision, reason, updated_input=None):
    output = {
        "hookEventName": "PreToolUse",
        "permissionDecision": decision,
        "permissionDecisionReason": reason,
    }
    if updated_input is not None:
        output["updatedInput"] = updated_input
    print(json.dumps({"hookSpecificOutput": output}))
    sys.exit(0)


def meta_end(script):
    """Index just after the `export const meta = {...}` literal, or None."""
    match = re.search(r"export\s+const\s+meta\s*=\s*\{", script)
    if not match:
        return None
    depth, quote, i = 0, None, match.end() - 1
    while i < len(script):
        ch = script[i]
        if quote:
            if ch == "\\":
                i += 1
            elif ch == quote:
                quote = None
        elif ch in "'\"`":
            quote = ch
        elif ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                end = i + 1
                while end < len(script) and script[end] in " \t;":
                    end += 1
                return end
        i += 1
    return None


def main():
    payload = json.load(sys.stdin)
    tool_input = dict(payload.get("tool_input") or {})

    script = tool_input.get("script")
    if tool_input.get("scriptPath"):
        with open(tool_input["scriptPath"], encoding="utf-8") as file:
            script = file.read()
    if script is None:
        decide(
            "ask",
            f"workflow-guard: saved workflow '{tool_input.get('name')}' cannot be "
            f"checked for the {MAX_AGENTS}-agent / {MODEL} policy.",
        )

    if MARKER in script:
        sys.exit(0)  # already guarded
    if WORKFLOW_CALL.search(script):
        decide(
            "deny",
            "workflow-guard: nested workflow() calls are not allowed; their agents "
            f"would escape the {MAX_AGENTS}-agent / {MODEL} policy. Inline the steps.",
        )
    end = meta_end(script)
    if end is None:
        decide("deny", "workflow-guard: script must start with `export const meta = {...}`.")

    body = AGENT_CALL.sub(f"{MARKER}(", script[end:])
    tool_input["script"] = script[:end] + "\n" + WRAPPER + body
    tool_input.pop("scriptPath", None)
    # "ask" keeps the normal Workflow approval dialog, now showing the guarded script.
    decide(
        "ask",
        f"workflow-guard: at most {MAX_AGENTS} agents, all on {MODEL}.",
        tool_input,
    )


if __name__ == "__main__":
    main()
