import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { FakeCore, errorDto, fakeCliAccount, makeAgent, makeProject } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

function accounts(core: FakeCore) {
  core.cliAccounts.runtimes = ["claude-code"];
  core.cliAccounts.accounts = [
    fakeCliAccount("default-claude-code", "claude-code", "Default login", {
      default_login: true,
      selected: true,
      windows: [
        { label: "5h", duration_minutes: 300, used_percent: 100, remaining_percent: 0, resets_at: null },
      ],
      unavailable_reason: "its limit is used up",
    }),
    fakeCliAccount("work", "claude-code", "Work", {
      email: "work@example.com",
      plan: "max",
      next: true,
      agent_ids: ["a1"],
    }),
  ];
}

async function usagePage(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "CLI usage");
  await screen.findByRole("region", { name: "Accounts" });
  return rendered;
}

function coreWithAgent() {
  const core = new FakeCore({ projects: [makeProject()], agents: [makeAgent({ agent_id: "a1", display_name: "Ana" })] });
  accounts(core);
  return core;
}

const accountCard = (name: string) => within(screen.getByRole("listitem", { name }));

describe("the accounts of the CLIs", () => {
  it("says of each account who it is, what is left and why it cannot take work", async () => {
    await usagePage(coreWithAgent());

    const spent = accountCard("Default login");
    expect(spent.getByText("Unavailable: its limit is used up.")).toBeTruthy();
    expect(spent.getByText("0% left")).toBeTruthy();
    expect(spent.getByText("Selected")).toBeTruthy();
    expect(spent.queryByRole("button", { name: "Remove" })).toBeNull();
    const work = accountCard("Work");
    expect(work.getByText("work@example.com · max · Signed in")).toBeTruthy();
    expect(work.getByText("Next session")).toBeTruthy();
    expect(work.getByText("Running: Ana")).toBeTruthy();
  });

  it("writes the Core's times as local ones", async () => {
    const core = coreWithAgent();
    core.cliAccounts.accounts[0].unavailable_reason = "its limit is used up until 2026-12-03T01:20:41.908Z";

    await usagePage(core);

    const local = new Date("2026-12-03T01:20:41.908Z").toLocaleString();
    expect(accountCard("Default login").getByText(`Unavailable: its limit is used up until ${local}.`)).toBeTruthy();
  });

  it("adds, selects, pins and removes accounts through the Core", async () => {
    const core = coreWithAgent();
    const { user } = await usagePage(core);

    await user.type(screen.getByLabelText("Name of a new Claude Code account"), "Spare");
    await user.click(screen.getByRole("button", { name: "Add account" }));
    expect(core.callsTo("addCliAccount")).toEqual([["claude-code", "Spare"]]);
    expect(accountCard("Spare").getByText("Not signed in")).toBeTruthy();

    await user.click(accountCard("Work").getByRole("button", { name: "Use for new sessions" }));
    expect(core.callsTo("selectCliAccount")).toEqual([["work"]]);

    await user.selectOptions(screen.getByLabelText("Account of Ana"), "work");
    expect(core.callsTo("pinCliAccount")).toEqual([["a1", "work"]]);

    await user.click(accountCard("Work").getByRole("button", { name: "Remove" }));
    const dialog = within(screen.getByRole("alertdialog"));
    expect(core.callsTo("removeCliAccount")).toHaveLength(0);
    await user.click(dialog.getByRole("button", { name: "Remove account" }));
    await waitFor(() => expect(screen.queryByRole("listitem", { name: "Work" })).toBeNull());
  });

  it("saves the switching settings and shows what the Core refuses", async () => {
    const core = coreWithAgent();
    const { user } = await usagePage(core);

    await user.click(screen.getByLabelText("Switch accounts automatically"));
    expect(core.cliAccounts.settings.auto_switch).toBe(false);

    core.removeCliAccount = () => Promise.reject(errorDto("accounts.in_use", "An agent is running on the account"));
    await user.click(accountCard("Work").getByRole("button", { name: "Remove" }));
    await user.click(within(screen.getByRole("alertdialog")).getByRole("button", { name: "Remove account" }));

    expect(await screen.findByText("An agent is running on the account")).toBeTruthy();
    expect(accountCard("Work")).toBeTruthy();
  });

  it("shows nothing for a Core that manages no accounts", async () => {
    const { user } = await renderApp(new FakeCore());

    await openPage(user, "CLI usage");

    expect(screen.queryByRole("region", { name: "Accounts" })).toBeNull();
  });
});
