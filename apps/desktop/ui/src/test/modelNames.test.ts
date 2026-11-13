import { describe, expect, it } from "vitest";

import { modelLabel, resolveModelName } from "../runtimes";

const CLAUDE = ["sonnet", "opus", "haiku", "fable"];

describe("model names", () => {
  it("labels Claude Code's aliases as the latest of their family, and leaves full names as they are", () => {
    expect(modelLabel("claude-code", "fable")).toBe("fable → Fable 5.2");
    expect(modelLabel("claude-code", "opus")).toBe("opus → Opus 5.5");
    expect(modelLabel("claude-code", "claude-opus-5-5")).toBe("claude-opus-5-5");
    expect(modelLabel("opencode", "opencode/big-pickle")).toBe("opencode/big-pickle");
  });

  it("reads a typed Claude Code model whatever its spacing, case or small typos", () => {
    for (const typed of ["fable 5.1", "fable 51", "fable 5 1", "Fable-5-1", "fale 5 1", "claude fable 5.1", "claude-fable-5-1"]) {
      expect(resolveModelName(typed, CLAUDE, "claude-code"), typed).toBe("claude-fable-5-1");
    }
    expect(resolveModelName("fable 5.2", CLAUDE, "claude-code")).toBe("claude-fable-5-2");
    expect(resolveModelName("opsu", CLAUDE, "claude-code")).toBe("opus");
    expect(resolveModelName("Sonnet", CLAUDE, "claude-code")).toBe("sonnet");
    expect(resolveModelName("  ", CLAUDE, "claude-code")).toBe("");
  });

  it("sends a name it does not know as typed, and corrects only the listed names of other runtimes", () => {
    expect(resolveModelName("my-custom-model", CLAUDE, "claude-code")).toBe("my-custom-model");
    expect(resolveModelName("gpt 5 6 terra", ["gpt-5.6-terra", "gpt-6-luna"], "codex")).toBe("gpt-5.6-terra");
    expect(resolveModelName("gpt 6 lun", ["gpt-5.6-terra", "gpt-6-luna"], "codex")).toBe("gpt-6-luna");
    expect(resolveModelName("gpt 7 sol", ["gpt-5.6-terra", "gpt-6-luna"], "codex")).toBe("gpt 7 sol");
    expect(resolveModelName("fable 5.1", CLAUDE, "codex")).toBe("fable 5.1");
  });
});
