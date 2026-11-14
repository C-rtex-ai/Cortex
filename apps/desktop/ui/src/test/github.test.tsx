import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { ConnectPromptDto, GitHubDto } from "../api/types";
import { FakeCore, connectedGitHub, errorDto, notConnectedGitHub } from "./fakeCore";
import { renderApp } from "./renderApp";

/** Opens Settings and returns the My Account section, once the account and the GitHub connection were read. */
async function openAccount(core: FakeCore) {
  const rendered = await renderApp(core);
  await rendered.user.click(screen.getByRole("button", { name: "Settings" }));
  const region = await screen.findByRole("region", { name: "My Account" });
  const account = within(region);
  await waitFor(() => expect(account.queryByText("Loading…")).toBeNull());
  await account.findByRole("heading", { name: "GitHub repositories" });
  await waitFor(() => expect(core.callsTo("githubStatus").length).toBeGreaterThan(0));
  return { ...rendered, account };
}

function dialog() {
  return within(screen.getByRole("alertdialog"));
}

/** Every key of a value, nested ones included. */
function keysOf(value: unknown): string[] {
  if (Array.isArray(value)) return value.flatMap(keysOf);
  if (value && typeof value === "object") {
    return Object.entries(value).flatMap(([key, inner]) => [key, ...keysOf(inner)]);
  }
  return [];
}

// A compile-time check as well: a key that names a token or a secret makes this assignment fail `tsc`.
type NoSecretKeys<T> = {
  [K in keyof T]: K extends `${string}${"token" | "Token" | "secret" | "Secret"}${string}`
    ? never
    : T[K] extends object | null
      ? NoSecretKeys<T[K]>
      : T[K];
};
const typeChecked: NoSecretKeys<GitHubDto> = connectedGitHub();

/** Nothing of GitHub is asked until the consent is accepted. */
const NOTHING_ASKED = ["githubBeginConnect", "githubFinishConnect", "githubRepositories", "githubBranches", "githubOpenPage"];

describe("My Account: GitHub repositories", () => {
  it("is not connected at first, says signing in grants nothing, and reads only the status", async () => {
    const core = new FakeCore();
    const { account } = await openAccount(core);

    expect(account.getByText("Signing in with GitHub does not give Cortex access to repositories.")).toBeInTheDocument();
    expect(account.getByText("Not connected.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Connect GitHub repositories" })).toBeEnabled();
    for (const method of NOTHING_ASKED) expect(core.callsTo(method), method).toEqual([]);
    expect(core.callsTo("githubStatus")).toHaveLength(1);
  });

  it("shows the consent before any call to GitHub, with what is asked and what is not", async () => {
    const core = new FakeCore();
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));

    const consent = dialog();
    expect(consent.getByRole("heading", { name: "Connect GitHub?" })).toBeInTheDocument();
    expect(
      consent.getByText("Cortex asks GitHub for read-only access to the names and branches of the repositories you choose."),
    ).toBeInTheDocument();
    expect(consent.getByText("Permission asked: metadata — read")).toBeInTheDocument();
    expect(consent.getByText("Nothing is written to GitHub.")).toBeInTheDocument();
    expect(consent.getByText("No code is read from GitHub, and nothing is cloned.")).toBeInTheDocument();
    expect(consent.getByText("You can disconnect any time.")).toBeInTheDocument();
    for (const method of NOTHING_ASKED) expect(core.callsTo(method), method).toEqual([]);

    await user.click(consent.getByRole("button", { name: "Cancel" }));

    expect(screen.queryByRole("alertdialog")).toBeNull();
    for (const method of NOTHING_ASKED) expect(core.callsTo(method), method).toEqual([]);
    expect(account.getByText("Not connected.")).toBeInTheDocument();
  });

  it("shows the code and the address while waiting, and Cancel calls the Core and says nothing changed", async () => {
    const core = new FakeCore();
    core.holdGithub = true;
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));

    expect(await account.findByText("WDJB-MJHT")).toBeInTheDocument();
    expect(account.getByText("https://github.com/login/device")).toBeInTheDocument();
    expect(account.getByText("Cortex opened GitHub in your browser. Enter this code there.")).toBeInTheDocument();
    expect(account.queryByRole("button", { name: "Connect GitHub repositories" })).toBeNull();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.callsTo("githubBeginConnect")).toHaveLength(1);

    await user.click(account.getByRole("button", { name: "Cancel" }));

    expect(await account.findByText("Cancelled. Nothing changed.")).toBeInTheDocument();
    expect(core.callsTo("githubCancel")).toHaveLength(1);
    expect(account.queryByText("WDJB-MJHT")).toBeNull();
    expect(account.getByText("Not connected.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Connect GitHub repositories" })).toBeEnabled();
  });

  it("connects once the person finishes at GitHub: the login, what is kept, the permission, and the install page", async () => {
    const core = new FakeCore();
    core.holdGithub = true;
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));
    await account.findByText("WDJB-MJHT");
    core.finishGithub();

    expect(await account.findByText("ada-gh")).toBeInTheDocument();
    expect(account.queryByText("WDJB-MJHT")).toBeNull();
    expect(account.getByText("Yes, kept sealed for the next run")).toBeInTheDocument();
    expect(account.getByText("metadata — read")).toBeInTheDocument();

    await user.click(account.getByRole("button", { name: "Choose repositories on GitHub" }));
    expect(core.callsTo("githubOpenPage")).toEqual([["install"]]);
  });

  it("asks before disconnecting, leaves everything alone on No, and ends not connected with a way to revoke", async () => {
    const core = new FakeCore();
    core.github = connectedGitHub();
    const { user, account } = await openAccount(core);

    await user.click(await account.findByRole("button", { name: "Disconnect" }));
    const confirm = dialog();
    expect(
      confirm.getByText("Your local checkouts, projects and links are not touched. Cortex forgets the authorization on this computer."),
    ).toBeInTheDocument();
    expect(confirm.getByText(/stays at GitHub until you revoke it there too/)).toBeInTheDocument();
    expect(core.callsTo("githubDisconnect")).toEqual([]);

    await user.click(confirm.getByRole("button", { name: "Cancel" }));
    expect(core.callsTo("githubDisconnect")).toEqual([]);
    expect(account.getByText("ada-gh")).toBeInTheDocument();

    await user.click(account.getByRole("button", { name: "Disconnect" }));
    await user.click(dialog().getByRole("button", { name: "Disconnect" }));

    expect(await account.findByText("Not connected.")).toBeInTheDocument();
    expect(core.callsTo("githubDisconnect")).toHaveLength(1);
    expect(account.queryByText("ada-gh")).toBeNull();
    expect(account.getByRole("button", { name: "Connect GitHub repositories" })).toBeEnabled();

    await user.click(account.getByRole("button", { name: "Open GitHub to revoke" }));
    expect(core.callsTo("githubOpenPage")).toEqual([["revoke"]]);
  });

  it("explains that a build without a GitHub App cannot connect", async () => {
    const core = new FakeCore();
    core.githubFailures.set("githubBeginConnect", errorDto("github.not_configured", "This build has no GitHub App"));
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));

    expect(
      await account.findByText("This build of Cortex has no GitHub App yet, so it cannot connect to GitHub repositories."),
    ).toBeInTheDocument();
    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.callsTo("githubFinishConnect")).toEqual([]);
  });

  it("shows a failure to reach GitHub as an error and never asks again by itself", async () => {
    const core = new FakeCore();
    core.githubFailures.set(
      "githubBeginConnect",
      errorDto("github.unreachable", "GitHub cannot be reached", {
        category: "integration",
        remediation: "Check the internet connection and retry. Your connection is kept.",
      }),
    );
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));

    expect(await account.findByRole("alert")).toHaveTextContent("GitHub cannot be reached");
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(core.callsTo("githubBeginConnect")).toHaveLength(1);
    expect(account.getByRole("button", { name: "Connect GitHub repositories" })).toBeEnabled();

    await user.click(account.getByRole("button", { name: "Dismiss" }));
    expect(account.queryByRole("alert")).toBeNull();
  });

  it("offers Cancel for a connection it lost track of, which the Core says is still waiting", async () => {
    const core = new FakeCore();
    core.githubFailures.set("githubBeginConnect", errorDto("github.in_progress", "A GitHub connection is already waiting for you"));
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));
    await user.click(await account.findByRole("button", { name: "Cancel the waiting connection" }));

    expect(core.callsTo("githubCancel")).toHaveLength(1);
  });

  it("says the saved authorization is no longer accepted and reconnects through the consent", async () => {
    const core = new FakeCore();
    core.github = notConnectedGitHub({ state: "expired", login: "ada-gh" });
    const { user, account } = await openAccount(core);

    expect(await account.findByText("GitHub no longer accepts the saved authorization.")).toBeInTheDocument();
    await user.click(account.getByRole("button", { name: "Reconnect" }));

    expect(dialog().getByRole("heading", { name: "Connect GitHub?" })).toBeInTheDocument();
    expect(core.callsTo("githubBeginConnect")).toEqual([]);
  });

  it("reads the status again only when Retry is pressed after a failed read", async () => {
    const core = new FakeCore();
    core.githubFailures.set("githubStatus", errorDto("ipc.failed", "The Core did not answer"));
    const { user, account } = await openAccount(core);

    expect(await account.findByRole("alert")).toBeInTheDocument();
    expect(account.queryByRole("button", { name: "Connect GitHub repositories" })).toBeNull();
    expect(core.callsTo("githubStatus")).toHaveLength(1);

    core.githubFailures.clear();
    await user.click(account.getByRole("button", { name: "Retry" }));

    expect(await account.findByText("Not connected.")).toBeInTheDocument();
    expect(core.callsTo("githubStatus")).toHaveLength(2);
  });

  it("renders only the user code: never a token, a device code or a secret the Core might carry", async () => {
    const core = new FakeCore();
    core.holdGithub = true;
    core.github = { ...notConnectedGitHub(), access_token: "ghu_SECRETTOKEN0123" } as GitHubDto;
    core.githubBeginConnect = async () =>
      ({
        user_code: "WDJB-MJHT",
        verification_uri: "https://github.com/login/device",
        expires_at: 1,
        device_code: "dc-secret-0123456789",
      }) as ConnectPromptDto;
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Connect GitHub repositories" }));
    await user.click(dialog().getByRole("button", { name: "Continue" }));
    await account.findByText("WDJB-MJHT");

    expect(document.body.textContent).not.toContain("dc-secret-0123456789");
    expect(document.body.textContent).not.toContain("ghu_SECRETTOKEN0123");

    core.finishGithub();
    await account.findByText("ada-gh");
    expect(document.body.textContent).not.toContain("WDJB-MJHT");
    expect(document.body.textContent).not.toContain("ghu_SECRETTOKEN0123");
    expect(keysOf(typeChecked).filter((key) => /token|secret|device/i.test(key))).toEqual([]);
  });
});
