import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../App";
import type { AccountDto } from "../api/types";
import { AccountSection } from "../components/AccountSection";
import { AccountProvider } from "../state/AccountProvider";
import { GitHubProvider } from "../state/GitHubProvider";
import { FakeCore, errorDto, signedInAccount, signedOutAccount } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

/** Opens Settings and returns the My Account section, once the account was read. */
async function openAccount(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Account");
  const region = await screen.findByRole("region", { name: "My Account" });
  const account = within(region);
  await waitFor(() => expect(account.queryByText("Loading…")).toBeNull());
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

// A compile-time check as well: a key that names a token, a secret or a code makes this assignment fail `tsc`.
type NoSecretKeys<T> = {
  [K in keyof T]: K extends `${string}${"token" | "Token" | "secret" | "Secret" | "code" | "Code"}${string}`
    ? never
    : T[K] extends object | null
      ? NoSecretKeys<T[K]>
      : T[K];
};
const typeChecked: NoSecretKeys<AccountDto> = signedInAccount(["google", "github"]);

describe("My Account", () => {
  it("is signed out at first, with the two sign-in buttons and the account said to be optional", async () => {
    const core = new FakeCore();
    const { account } = await openAccount(core);

    expect(account.getByText("Not signed in.")).toBeInTheDocument();
    expect(account.getByText("Optional. Projects and agents work without an account.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeEnabled();
    expect(account.getByRole("button", { name: "Sign in with GitHub" })).toBeEnabled();
    expect(account.queryByRole("button", { name: "Sign out" })).toBeNull();
    expect(core.callsTo("accountStatus")).toHaveLength(1);
  });

  it("signs in and shows the profile, here and in the account row of the sidebar", async () => {
    const core = new FakeCore();
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Sign in with GitHub" }));

    expect(await account.findByText("Ada Tester")).toBeInTheDocument();
    expect(core.callsTo("signIn")).toEqual([["github"]]);
    expect(account.getAllByText("ada@example.test").length).toBeGreaterThan(0);
    expect(account.getByRole("heading", { name: "Sign-in methods" })).toBeInTheDocument();
    expect(account.getByText("GitHub")).toBeInTheDocument();
    const row = screen.getByRole("button", { name: "Account menu" });
    expect(within(row).getByText("Ada Tester")).toBeInTheDocument();
    expect(within(row).getByText("A")).toBeInTheDocument();
  });

  it("waits for the browser with a Cancel that stops the attempt and says it was cancelled", async () => {
    const core = new FakeCore();
    core.holdBrowser = true;
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Sign in with Google" }));
    expect(await account.findByText("Finish signing in in your browser.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign in with GitHub" })).toBeDisabled();

    await user.click(account.getByRole("button", { name: "Cancel" }));

    expect(await account.findByText("Cancelled. Nothing changed.")).toBeInTheDocument();
    expect(core.callsTo("cancelSignIn")).toHaveLength(1);
    expect(account.queryByText("Finish signing in in your browser.")).toBeNull();
    expect(account.getByText("Not signed in.")).toBeInTheDocument();
  });

  it("says in plain words when the provider is not available", async () => {
    const core = new FakeCore();
    core.accountFailures.set(
      "signIn",
      errorDto("auth.provider_unavailable", "external_github disabled", { category: "integration" }),
    );
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Sign in with GitHub" }));

    expect(await account.findByText("Signing in with this provider is not available yet.")).toBeInTheDocument();
    expect(account.getByText("Use the other provider, or try again later.")).toBeInTheDocument();
    expect(account.getByText("Not signed in.")).toBeInTheDocument();
  });

  it("shows a signed-in profile with what can still be linked", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { account } = await openAccount(core);

    expect(account.getByText("Ada Tester")).toBeInTheDocument();
    expect(account.getByText("Google")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Link GitHub" })).toBeEnabled();
    expect(account.queryByRole("button", { name: "Link Google" })).toBeNull();
    expect(account.getByRole("button", { name: "Sign out" })).toBeEnabled();
  });

  it("links another method only after the person confirms", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Link GitHub" }));
    expect(screen.getByRole("alertdialog", { name: "Link GitHub?" })).toBeInTheDocument();
    expect(core.callsTo("linkIdentity")).toEqual([]);

    await user.click(dialog().getByRole("button", { name: "Link" }));

    expect(await account.findByRole("button", { name: "Unlink GitHub" })).toBeEnabled();
    expect(core.callsTo("linkIdentity")).toEqual([["github"]]);
    expect(account.getByRole("button", { name: "Unlink Google" })).toBeEnabled();
  });

  it("says when the account to link already belongs to another Cortex account", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.accountFailures.set("linkIdentity", errorDto("auth.identity_in_use", "identity_already_exists"));
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Link GitHub" }));
    await user.click(dialog().getByRole("button", { name: "Link" }));

    expect(await account.findByText("That account is already used by another Cortex account.")).toBeInTheDocument();
    expect(account.queryByRole("button", { name: "Unlink GitHub" })).toBeNull();
  });

  it("does not unlink the only sign-in method, and says why", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["github"]);
    const { account } = await openAccount(core);

    const unlink = account.getByRole("button", { name: "Unlink GitHub" });
    expect(unlink).toBeDisabled();
    expect(unlink).toHaveAccessibleDescription("Your only sign-in method cannot be unlinked. Link another one first.");
  });

  it("unlinks one of two methods after confirming, and then keeps the last one", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google", "github"]);
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Unlink GitHub" }));
    expect(screen.getByRole("alertdialog", { name: "Unlink GitHub?" })).toBeInTheDocument();
    await user.click(dialog().getByRole("button", { name: "Unlink" }));

    await waitFor(() => expect(account.queryByRole("button", { name: "Unlink GitHub" })).toBeNull());
    expect(core.callsTo("unlinkIdentity")).toEqual([["identity-github"]]);
    expect(account.getByRole("button", { name: "Unlink Google" })).toBeDisabled();
    expect(account.getByRole("button", { name: "Link GitHub" })).toBeEnabled();
  });

  it("signs out after confirming, and the account row falls back", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Sign out" }));
    expect(core.callsTo("signOut")).toEqual([]);
    await user.click(dialog().getByRole("button", { name: "Sign out" }));

    expect(await account.findByText("Not signed in.")).toBeInTheDocument();
    expect(core.callsTo("signOut")).toHaveLength(1);
    expect(within(screen.getByRole("button", { name: "Account menu" })).queryByText("Ada Tester")).toBeNull();
  });

  it("signs out from the account menu after confirming", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { user, account } = await openAccount(core);

    await user.click(screen.getByRole("button", { name: "Account menu" }));
    const menu = within(screen.getByRole("group", { name: "Account" }));
    await user.click(menu.getByRole("button", { name: "Sign out" }));
    expect(core.callsTo("signOut")).toEqual([]);
    await user.click(dialog().getByRole("button", { name: "Sign out" }));

    expect(await account.findByText("Not signed in.")).toBeInTheDocument();
    expect(core.callsTo("signOut")).toHaveLength(1);
  });

  it("says when a saved sign-in expired", async () => {
    const core = new FakeCore();
    core.account = signedOutAccount({ expired: true });
    const { account } = await openAccount(core);

    expect(account.getByText("Your sign-in expired. Sign in again to use your account.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeEnabled();
  });

  it("reads the account again when an action finds the sign-in expired", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google", "github"]);
    const { user, account } = await openAccount(core);
    core.accountFailures.set("unlinkIdentity", errorDto("auth.session_expired", "refresh_token_not_found"));
    core.account = signedOutAccount({ expired: true });

    await user.click(account.getByRole("button", { name: "Unlink GitHub" }));
    await user.click(dialog().getByRole("button", { name: "Unlink" }));

    expect(await account.findByText("Your sign-in has expired.")).toBeInTheDocument();
    expect(account.getByText("Not signed in.")).toBeInTheDocument();
    expect(core.callsTo("accountStatus")).toHaveLength(2);
  });

  it("reads the account again when a link finds the sign-in expired", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { user, account } = await openAccount(core);
    core.accountFailures.set("linkIdentity", errorDto("auth.session_expired", "refresh_token_not_found"));
    core.holdBrowser = true;

    await user.click(account.getByRole("button", { name: "Link GitHub" }));
    await user.click(dialog().getByRole("button", { name: "Link" }));
    await account.findByText("Finish linking in your browser.");
    core.account = signedOutAccount({ expired: true });
    core.finishBrowser();

    expect(await account.findByText("Your sign-in has expired.")).toBeInTheDocument();
    expect(account.getByText("Not signed in.")).toBeInTheDocument();
    expect(core.callsTo("accountStatus")).toHaveLength(2);
  });

  it("still offers signing in and a retry when the account cannot be read, and never stays on Loading…", async () => {
    const core = new FakeCore();
    core.accountFailures.set("accountStatus", errorDto("auth.session_unreadable", "unsealable", { category: "integration" }));
    const { user, account } = await openAccount(core);

    expect(account.getByText("Sign in again.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeEnabled();
    expect(account.getByRole("button", { name: "Sign in with GitHub" })).toBeEnabled();
    await user.click(account.getByRole("button", { name: "Dismiss" }));
    expect(account.queryByText("Loading…")).toBeNull();
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeEnabled();

    core.accountFailures.delete("accountStatus");
    await user.click(account.getByRole("button", { name: "Retry" }));

    expect(await account.findByText("Not signed in.")).toBeInTheDocument();
    expect(account.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(core.callsTo("accountStatus")).toHaveLength(2);
  });

  it("keeps the Cancel of a link and offers no Sign out, in Settings or the menu, while the browser is open", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.holdBrowser = true;
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Link GitHub" }));
    await user.click(dialog().getByRole("button", { name: "Link" }));
    expect(await account.findByText("Finish linking in your browser.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign out" })).toBeDisabled();
    await user.click(screen.getByRole("button", { name: "Account menu" }));
    const menu = within(screen.getByRole("group", { name: "Account" }));
    await user.click(menu.getByRole("button", { name: "Sign out" }));

    expect(screen.queryByRole("alertdialog")).toBeNull();
    expect(core.callsTo("signOut")).toEqual([]);
    expect(account.getByRole("button", { name: "Cancel" })).toBeEnabled();
    core.finishBrowser();
    expect(await account.findByRole("button", { name: "Unlink GitHub" })).toBeEnabled();
    expect(account.queryByText("Finish linking in your browser.")).toBeNull();
  });

  it("keeps waiting for the browser after the account part is mounted again (a workspace switch)", async () => {
    const core = new FakeCore();
    core.holdBrowser = true;
    const user = userEvent.setup();
    const first = render(
      <AccountProvider client={core}>
        <GitHubProvider client={core}>
          <AccountSection />
        </GitHubProvider>
      </AccountProvider>,
    );
    await user.click(await screen.findByRole("button", { name: "Sign in with Google" }));
    expect(await screen.findByText("Finish signing in in your browser.")).toBeInTheDocument();
    first.unmount();

    render(
      <AccountProvider client={core}>
        <GitHubProvider client={core}>
          <AccountSection />
        </GitHubProvider>
      </AccountProvider>,
    );

    expect(await screen.findByText("Finish signing in in your browser.")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Sign in with GitHub" })).toBeDisabled();
    core.finishBrowser();
    expect(await screen.findByText("Ada Tester")).toBeInTheDocument();
    expect(screen.queryByText("Finish signing in in your browser.")).toBeNull();
  });

  it("shows the waiting state with its Cancel when the Core says another attempt is still open", async () => {
    const core = new FakeCore();
    core.accountFailures.set("signIn", errorDto("auth.in_progress", "attempt in progress"));
    const { user, account } = await openAccount(core);

    await user.click(account.getByRole("button", { name: "Sign in with GitHub" }));
    expect(await account.findByText("Finish signing in in your browser.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeDisabled();

    await user.click(account.getByRole("button", { name: "Cancel" }));

    await waitFor(() => expect(account.queryByText("Finish signing in in your browser.")).toBeNull());
    expect(core.callsTo("cancelSignIn")).toHaveLength(1);
    expect(account.getByRole("button", { name: "Sign in with Google" })).toBeEnabled();
  });

  it("keeps the GitHub repositories connection apart from the GitHub sign-in method", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["github"]);
    const { account } = await openAccount(core);

    expect(account.getByRole("heading", { name: "GitHub repositories" })).toBeInTheDocument();
    expect(account.getByText("Signing in with GitHub does not give Cortex access to repositories.")).toBeInTheDocument();
    expect(account.getByText("Not connected.")).toBeInTheDocument();
    expect(account.getByRole("button", { name: "Connect GitHub repositories" })).toBeEnabled();
    expect(account.getByRole("button", { name: "Unlink GitHub" })).toBeDisabled();
    expect(core.callsTo("githubBeginConnect")).toEqual([]);
  });

  it("no longer carries githubRepositories in the account", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    await openAccount(core);

    expect(keysOf(await core.accountStatus())).not.toContain("githubRepositories");
  });

  it("never carries a token: no key of the account names one", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google", "github"]);
    await openAccount(core);

    const answer = await core.accountStatus();
    expect(keysOf(answer).filter((key) => /token|secret|code|password/i.test(key))).toEqual([]);
    expect(keysOf(typeChecked).length).toBeGreaterThan(0);
  });
});

const PHOTO = "data:image/png;base64,iVBORw0KGgo=";

describe("account menu", () => {
  const row = () => screen.getByRole("button", { name: "Account menu" });
  const group = () => within(screen.getByRole("group", { name: "Account" }));
  const labels = () => group().getAllByRole("button").map((button) => button.textContent);
  const item = (name: string) => group().getByRole("button", { name });

  it("shows the account's photo in the row and in My Account, decorative, with the name as the label", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.avatar = PHOTO;
    const { account } = await openAccount(core);

    await waitFor(() => expect(row().querySelector("img")).toHaveAttribute("src", PHOTO));
    const photo = row().querySelector("img")!;
    expect(photo).toHaveAttribute("alt", "");
    expect(photo).toHaveAttribute("aria-hidden", "true");
    expect(within(row()).queryByText("A")).toBeNull();
    expect(within(row()).getByText("Ada Tester")).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "My Account" }).querySelector("img")).toHaveAttribute("src", PHOTO);
    expect(account.getByText("Ada Tester")).toBeInTheDocument();
  });

  it("shows the initial when the account has no photo", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    await renderApp(core);
    await waitFor(() => expect(core.callsTo("accountAvatar")).toHaveLength(1));

    expect(within(row()).getByText("Ada Tester")).toBeInTheDocument();
    expect(row().querySelector("img")).toBeNull();
    expect(within(row()).getByText("A")).toBeInTheDocument();
  });

  it("shows the initial after the photo fails to load", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.avatar = PHOTO;
    await renderApp(core);
    await waitFor(() => expect(row().querySelector("img")).not.toBeNull());

    fireEvent.error(row().querySelector("img")!);

    expect(row().querySelector("img")).toBeNull();
    expect(within(row()).getByText("A")).toBeInTheDocument();
  });

  it("asks for no photo while signed out, and drops it after signing out", async () => {
    const core = new FakeCore();
    core.avatar = PHOTO;
    const { user } = await renderApp(core);
    await user.click(row());
    expect(core.callsTo("accountAvatar")).toEqual([]);

    await user.click(item("Sign in"));
    await user.click(item("Continue with Google"));
    await waitFor(() => expect(row().querySelector("img")).toHaveAttribute("src", PHOTO));
    await user.click(row());
    await user.click(item("Sign out"));
    await user.click(dialog().getByRole("button", { name: "Sign out" }));

    await waitFor(() => expect(row().querySelector("img")).toBeNull());
  });

  it("drops the previous account's photo at once after switching, while the new one's still loads", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.avatar = PHOTO;
    const { user } = await openAccount(core);
    await waitFor(() => expect(row().querySelector("img")).toHaveAttribute("src", PHOTO));
    // The switched-to account's photo never arrives during this test.
    core.accountAvatar = () => new Promise<string | null>(() => {});

    await user.click(row());
    await user.click(item("Switch account"));
    await user.click(item("Continue with GitHub"));

    await waitFor(() => expect(core.callsTo("signIn")).toEqual([["github"]]));
    await waitFor(() => expect(row().querySelector("img")).toBeNull());
    expect(within(row()).getByText("A")).toBeInTheDocument();
    expect(screen.getByRole("region", { name: "My Account" }).querySelector("img")).toBeNull();
  });

  it("offers Manage account, Switch account and Sign out while signed in, none of them unavailable", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    const { user } = await renderApp(core);
    await within(row()).findByText("Signed in");

    await user.click(row());

    expect(labels()).toEqual(["Manage account", "Switch account", "Sign out"]);
    for (const button of group().getAllByRole("button")) expect(button).not.toHaveAttribute("aria-disabled");
    expect(group().queryByTitle("Not available yet")).toBeNull();
  });

  it("signs in from the signed-out menu through the provider choice, with a way back", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await user.click(row());
    expect(labels()).toEqual(["Sign in", "Manage account"]);

    await user.click(item("Sign in"));
    expect(labels()).toEqual(["Continue with Google", "Continue with GitHub", "Back"]);
    expect(item("Continue with Google")).toHaveFocus();
    await user.click(item("Back"));
    expect(labels()).toEqual(["Sign in", "Manage account"]);
    await user.click(item("Sign in"));
    await user.click(item("Continue with Google"));

    expect(core.callsTo("signIn")).toEqual([["google"]]);
    expect(await within(row()).findByText("Ada Tester")).toBeInTheDocument();
    expect(screen.queryByRole("group", { name: "Account" })).toBeNull();
  });

  it("switches account through the provider choice, waits with a Cancel in the menu, and cancels", async () => {
    const core = new FakeCore();
    core.account = signedInAccount(["google"]);
    core.holdBrowser = true;
    const { user } = await renderApp(core);
    await within(row()).findByText("Signed in");

    await user.click(row());
    await user.click(item("Switch account"));
    await user.click(item("Continue with GitHub"));

    expect(core.callsTo("signIn")).toEqual([["github"]]);
    expect(await within(row()).findByText("Finish in your browser")).toBeInTheDocument();
    await user.click(row());
    expect(labels()).toEqual(["Manage account", "Switch account", "Sign out", "Cancel sign-in"]);
    // The items that would start another account action wait for the attempt.
    expect(item("Switch account")).toHaveAttribute("aria-disabled", "true");
    expect(item("Sign out")).toHaveAttribute("aria-disabled", "true");
    expect(item("Manage account")).not.toHaveAttribute("aria-disabled");
    await user.click(item("Sign out"));
    expect(screen.queryByRole("alertdialog")).toBeNull();

    await user.click(item("Cancel sign-in"));

    expect(core.callsTo("cancelSignIn")).toHaveLength(1);
    expect(await within(row()).findByText("Signed in")).toBeInTheDocument();
    expect(within(row()).getByText("Ada Tester")).toBeInTheDocument();
  });

  it("keeps Sign in inert while an attempt waits for the browser, and Cancel sign-in available", async () => {
    const core = new FakeCore();
    core.holdBrowser = true;
    const { user } = await renderApp(core);
    await user.click(row());
    await user.click(item("Sign in"));
    await user.click(item("Continue with Google"));
    await within(row()).findByText("Finish in your browser");

    await user.click(row());
    expect(item("Sign in")).toHaveAttribute("aria-disabled", "true");
    expect(item("Cancel sign-in")).not.toHaveAttribute("aria-disabled");
    core.finishBrowser();
    expect(await within(row()).findByText("Signed in")).toBeInTheDocument();
  });

  it("shows a failed sign-in in the row and, with its notice, in the menu", async () => {
    const core = new FakeCore();
    core.accountFailures.set("signIn", errorDto("auth.timed_out", "The sign-in took too long."));
    const { user } = await renderApp(core);
    await user.click(row());
    await user.click(item("Sign in"));
    await user.click(item("Continue with GitHub"));

    expect(await within(row()).findByText("Account error")).toBeInTheDocument();
    await user.click(row());
    expect(group().getByRole("alert")).toBeInTheDocument();
    await user.click(group().getByRole("button", { name: "Dismiss" }));
    expect(group().queryByRole("alert")).toBeNull();
    expect(within(row()).queryByText("Account error")).toBeNull();
  });

  it("opens Settings › Account from Manage account, with the focus in the Settings window", async () => {
    const core = new FakeCore();
    const { user } = await renderApp(core);
    await user.click(row());

    await user.click(item("Manage account"));

    expect(await screen.findByRole("region", { name: "My Account" })).toBeInTheDocument();
    expect(screen.getByRole("heading", { level: 1, name: "Account" })).toBeInTheDocument();
    // Settings is a window over the page (WIT-61): the focus moves into it.
    await waitFor(() =>
      expect(screen.getByRole("dialog", { name: "Settings" })).toContainElement(document.activeElement as HTMLElement),
    );
    const pages = within(screen.getByRole("navigation", { name: "Settings sections" }));
    expect(pages.getByRole("button", { name: /^Account/ })).toHaveAttribute("aria-current", "page");
    expect(screen.queryByRole("group", { name: "Account" })).toBeNull();
  });
});

describe("getting-started guide", () => {
  it("shows the account as optional, with a way to its settings", async () => {
    const core = new FakeCore();
    core.onboarding = { ...core.onboarding, remembered: true, started: true, answers: { tools: { state: "skipped" } } };
    const user = userEvent.setup();
    render(<App client={core} />);
    await screen.findByRole("heading", { name: "Welcome back" });

    expect(
      await screen.findByText("Not signed in. Optional: projects and agents work without an account."),
    ).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Account settings" }));

    expect(await screen.findByRole("region", { name: "My Account" })).toBeInTheDocument();
  });
});
