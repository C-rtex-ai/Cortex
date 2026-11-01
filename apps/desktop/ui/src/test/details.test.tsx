import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { Details, Fact } from "../components/Details";
import { ErrorNotice } from "../components/ErrorNotice";
import { ErrorFixesContext } from "../state/ErrorFixes";
import { errorDto } from "./fakeCore";

describe("Details", () => {
  it("is closed until a person opens it: nothing inside is rendered", () => {
    render(
      <Details>
        <Fact label="Code">secret.code</Fact>
      </Details>,
    );
    const toggle = screen.getByRole("button", { name: "Show details" });
    expect(toggle).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("secret.code")).toBeNull();
  });

  it("opens and closes from its button, and says which it will do", async () => {
    const user = userEvent.setup();
    render(
      <Details>
        <Fact label="Code">secret.code</Fact>
      </Details>,
    );
    await user.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByRole("button", { name: "Hide details" })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("secret.code")).toBeInTheDocument();
    expect(screen.getByText("Code")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Hide details" }));
    expect(screen.queryByText("secret.code")).toBeNull();
    expect(screen.getByRole("button", { name: "Show details" })).toBeInTheDocument();
  });

  it("opens from the keyboard", async () => {
    const user = userEvent.setup();
    render(
      <Details>
        <Fact label="Code">secret.code</Fact>
      </Details>,
    );
    await user.tab();
    expect(screen.getByRole("button", { name: "Show details" })).toHaveFocus();
    await user.keyboard("{Enter}");
    expect(screen.getByText("secret.code")).toBeInTheDocument();
  });
});

describe("ErrorNotice", () => {
  const notInstalled = errorDto("runtime.not_installed", "Claude Code (claude.exe) was not found in PATH", {
    category: "integration",
    remediation: "Set `runtimes.claude-code.executable` in Cortex's config.json",
    causes: ["spawn claude.exe ENOENT"],
    correlation_id: "corr-42",
  });

  it("says what happened and what to do, and shows no code, key, cause or reference", () => {
    render(<ErrorNotice error={notInstalled} />);
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent("The agent CLI is not installed.");
    expect(notice).toHaveTextContent("Install it in Runtimes, then start the agent again.");
    for (const technical of ["runtime.not_installed", "claude.exe", "runtimes.claude-code", "config.json", "ENOENT", "corr-42"]) {
      expect(notice).not.toHaveTextContent(technical);
    }
  });

  it("keeps the Core's own words, the code, the reference and the causes behind Show details", async () => {
    const user = userEvent.setup();
    render(<ErrorNotice error={notInstalled} />);
    await user.click(screen.getByRole("button", { name: "Show details" }));
    const notice = screen.getByRole("alert");
    expect(notice).toHaveTextContent("runtime.not_installed");
    expect(notice).toHaveTextContent("Claude Code (claude.exe) was not found in PATH");
    expect(notice).toHaveTextContent("Set `runtimes.claude-code.executable` in Cortex's config.json");
    expect(notice).toHaveTextContent("corr-42");
    expect(notice).toHaveTextContent("spawn claude.exe ENOENT");
  });

  it("never opens its details by itself, not even for a new error in the same place", async () => {
    const user = userEvent.setup();
    const { rerender } = render(<ErrorNotice error={notInstalled} />);
    await user.click(screen.getByRole("button", { name: "Show details" }));
    rerender(<ErrorNotice key="other" error={errorDto("agent.not_found", "gone")} />);
    expect(screen.getByRole("button", { name: "Show details" })).toHaveAttribute("aria-expanded", "false");
  });

  it("offers the one-click fix of its code, and runs it", async () => {
    const user = userEvent.setup();
    const fixes: string[] = [];
    render(
      <ErrorFixesContext.Provider value={(fix) => fixes.push(fix)}>
        <ErrorNotice error={notInstalled} />
      </ErrorFixesContext.Provider>,
    );
    await user.click(screen.getByRole("button", { name: "Set up agent CLIs" }));
    expect(fixes).toEqual(["open-runtimes"]);
  });

  it("offers no fix where the shell cannot do one (the start-up splash has none)", () => {
    render(<ErrorNotice error={notInstalled} />);
    expect(screen.queryByRole("button", { name: "Set up agent CLIs" })).toBeNull();
  });

  it("offers no fix for a code that has none", () => {
    render(
      <ErrorFixesContext.Provider value={() => {}}>
        <ErrorNotice error={errorDto("agent.not_found", "No agent")} />
      </ErrorFixesContext.Provider>,
    );
    expect(screen.queryByRole("button", { name: /Set up|See what/ })).toBeNull();
  });

  it("is a neutral status, not an alert, for a state conflict of an agent", () => {
    render(<ErrorNotice error={errorDto("agent.state_conflict", "Agent is stopping")} />);
    expect(screen.getByRole("status")).toHaveTextContent("Agent is stopping");
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("dismisses", async () => {
    const user = userEvent.setup();
    let dismissed = 0;
    render(<ErrorNotice error={notInstalled} onDismiss={() => (dismissed += 1)} />);
    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(dismissed).toBe(1);
  });
});
