import { describe, expect, it } from "vitest";

import {
  KNOWN_ERROR_CODES,
  isPlainText,
  plainApprovalReason,
  plainError,
  plainHookOutcome,
  plainReason,
} from "../plainError";

describe("isPlainText", () => {
  it.each([
    "The task already completed",
    "Not the active session",
    "D:\\Projects\\site is not empty and is not a Cortex workspace",
    "Install Node.js LTS from https://nodejs.org, then try again.",
    "6 of 6 process slots are in use",
  ])("accepts a sentence a person can read: %s", (text) => {
    expect(isPlainText(text)).toBe(true);
  });

  it.each([
    ["a backtick", "`npm test` exited with 1 (expected 0)"],
    ["a config key", "Set runtimes.claude-code.executable to the full path"],
    ["a file name", "Fix its skill.json."],
    ["a snake_case word", "the task needs context_handoff"],
    ["an enum value", "The Core is DRAINING and does not accept commands"],
    ["an id", "Agent 0192a000-0000-7000-8000-000000000001 may have a live session"],
    ["a long hex id", "task 3f9c1a7be20d4c11 failed"],
    ["a hex value", "failed with 0x8A150049"],
    ["JSON", '{"error":"nope"}'],
    ["a stack trace", "thread 'main' panicked at src/lib.rs:12"],
    ["an exit code", "The process exited with code 1"],
    ["a text that is too long", "word ".repeat(60)],
  ])("rejects %s", (_name, text) => {
    expect(isPlainText(text)).toBe(false);
  });

  it("rejects nothing at all", () => {
    expect(isPlainText("")).toBe(false);
    expect(isPlainText("   ")).toBe(false);
    expect(isPlainText(null)).toBe(false);
    expect(isPlainText(undefined)).toBe(false);
  });
});

describe("plainError", () => {
  it("keeps the Core's own sentence when it already reads as plain English", () => {
    const plain = plainError({
      code: "agent.invalid",
      message: "The name is not allowed",
      remediation: "Use letters and digits.",
      category: "user",
    });
    expect(plain.title).toBe("The name is not allowed");
    expect(plain.next).toBe("Use letters and digits.");
  });

  it("replaces a technical sentence by the text kept for its code", () => {
    const plain = plainError({
      code: "runtime.not_installed",
      message: "Claude Code (claude.exe) was not found in PATH or in its usual install folders",
      remediation: "Set `runtimes.claude-code.executable` in Cortex's config.json",
      category: "integration",
    });
    expect(plain.title).toBe("The agent CLI is not installed.");
    expect(plain.next).toBe("Install it in Runtimes, then start the agent again.");
    expect(plain.fix).toEqual({ id: "open-runtimes", label: "Set up agent CLIs" });
  });

  it.each([
    ["user", "That did not work."],
    ["integration", "A tool Cortex relies on did not respond."],
    ["internal", "Something went wrong inside Cortex."],
    [undefined, "Something went wrong inside Cortex."],
  ] as const)("falls back to a general sentence for an unknown code of category %s", (category, title) => {
    const plain = plainError({ code: "x.unknown", message: "boom: storage.write_failed at 0x1F", category });
    expect(plain.title).toBe(title);
    expect(plain.fix).toBeUndefined();
  });

  it("never lets a technical Core text through for an unknown code", () => {
    const technical = [
      "`npm test` exited with 1",
      "agents.json: access denied",
      '{"code":"x"}',
      "thread 'main' panicked at src/lib.rs:12",
      "Agent 0192a000-0000-7000-8000-000000000001 is READY",
    ];
    for (const message of technical) {
      const plain = plainError({ code: "x.unknown", message, remediation: message });
      expect(isPlainText(plain.title)).toBe(true);
      expect(isPlainText(plain.next)).toBe(true);
      expect(plain.title).not.toContain(message);
    }
  });

  it("marks only a conflict of the agent as a neutral warning", () => {
    expect(plainError({ code: "agent.state_conflict", message: "x" }).warning).toBe(true);
    expect(plainError({ code: "task.state_conflict", message: "x" }).warning).toBeUndefined();
    expect(plainError({ code: "objective.state_conflict", message: "x" }).warning).toBeUndefined();
    expect(plainError({ code: "runtime.not_installed", message: "x" }).warning).toBeUndefined();
  });

  it("offers a fix only where one click helps", () => {
    expect(plainError({ code: "resource.limit_reached", message: "x" }).fix?.id).toBe("open-processes");
    expect(plainError({ code: "runtime.start_failed", message: "x" }).fix?.id).toBe("open-runtimes");
    expect(plainError({ code: "agent.not_found", message: "x" }).fix).toBeUndefined();
  });

  it("has text that is itself plain, for every code it knows", () => {
    expect(KNOWN_ERROR_CODES.length).toBeGreaterThan(40);
    for (const code of KNOWN_ERROR_CODES) {
      const plain = plainError({ code, message: "`x` DRAINING" });
      expect(isPlainText(plain.title), `${code}: ${plain.title}`).toBe(true);
      expect(isPlainText(plain.next), `${code}: ${plain.next}`).toBe(true);
      expect(plain.title.length, code).toBeGreaterThan(0);
      if (plain.fix) expect(isPlainText(plain.fix.label), `${code}: ${plain.fix.label}`).toBe(true);
    }
  });

  it("explains collaboration problems without a config key or a file name, and with a way forward", () => {
    const off = plainError({
      code: "collaboration.mcp_off",
      category: "user",
      message: "Collaboration needs the Cortex MCP server, which is off",
      remediation: "Turn the MCP server on in Cortex's config (mcp.enabled) and restart Cortex.",
    });
    expect(off.title).toBe("Collaboration needs the Cortex MCP server, which is off");
    expect(off.next).not.toMatch(/mcp\.enabled/);
    expect(isPlainText(off.next)).toBe(true);
    expect(off.fix).toEqual({ id: "open-mcp", label: "Open the MCP page" });
    expect(off.warning).toBe(true);

    const missing = plainError({
      code: "collaboration.cli_missing",
      category: "integration",
      message: "The cortex.exe command is not next to the app",
      remediation: "Reinstall Cortex, or build the `cortex` command (cargo build -p cortex-cli) next to the app.",
    });
    expect(missing.title).toBe("The cortex command is missing from this install.");
    expect(missing.next).toBe("Reinstall Cortex, then turn collaboration on again.");
  });

  it("says in words why the collaboration command and its skill were allowed without asking", () => {
    expect(plainApprovalReason("approval.cortex_cli")).toBe("Runs the cortex command of collaboration");
    expect(plainApprovalReason("approval.cortex_skill")).toBe("Reads the collaboration skill");
  });

  it("covers the failures a new developer meets first", () => {
    for (const code of [
      "runtime.not_installed",
      "runtime.start_failed",
      "resource.limit_reached",
      "project.invalid_root",
      "instance.already_running",
      "config.invalid",
      "waiting.no_eligible_agent",
      "waiting.no_available_agent",
      "waiting.agent_unavailable",
    ]) {
      expect(KNOWN_ERROR_CODES).toContain(code);
    }
  });
});

describe("plainReason", () => {
  it("says a plain Core sentence as it is", () => {
    expect(plainReason("task.cancelled", "Cancelled by the user", "fallback")).toBe("Cancelled by the user");
  });

  it("says a known code in words, with what to do, when the Core's sentence is technical", () => {
    const text = plainReason(
      "waiting.no_eligible_agent",
      "No agent of the project can run it: create a structured agent (`context_handoff`)",
      "fallback",
    );
    expect(text).toBe("No agent in this project can run this task yet. Add an agent to this project, then start it.");
  });

  it("uses the fallback for an unknown code with a technical sentence", () => {
    expect(plainReason("x.unknown", "boom `x`", "This task did not finish.")).toBe("This task did not finish.");
  });
});

describe("plainApprovalReason and plainHookOutcome", () => {
  it("says why a permission is risky in words, and never prints a rule code", () => {
    expect(plainApprovalReason("approval.shell_command")).toBe("Runs a shell command");
    expect(plainApprovalReason("approval.something_new")).toBe("A safety rule applies");
  });

  it("says what a failed hook run did in words", () => {
    expect(plainHookOutcome("hook.timeout")).toBe("Timed out");
    expect(plainHookOutcome("hook.recursion_blocked")).toBe("Blocked: it would trigger itself");
    expect(plainHookOutcome("hook.something_new")).toBe("Failed");
    expect(plainHookOutcome(null)).toBe("Failed");
  });
});
