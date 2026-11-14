import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { ChangedFileDto, FileDiffDto, GitHubDto, RemoteRepositoryDto } from "../api/types";
import {
  FakeCore,
  connectedGitHub,
  errorDto,
  makeChanges,
  makeInsights,
  makeProject,
  makeProjectGitHub,
} from "./fakeCore";
import { openConfig, renderApp } from "./renderApp";

const PROJECT = makeProject({ project_id: "project-1", name: "cortex", root_path: "C:\\work\\cortex" });

function file(path: string, overrides: Partial<ChangedFileDto> = {}): ChangedFileDto {
  return {
    path,
    display_path: path,
    original_path: null,
    kind: "modified",
    staged: false,
    unstaged: true,
    ...overrides,
  };
}

const WIDGETS: RemoteRepositoryDto = {
  id: 11,
  full_name: "acme/widgets",
  private: true,
  default_branch: "trunk",
  html_url: "https://github.com/acme/widgets",
};
const SITE: RemoteRepositoryDto = {
  id: 12,
  full_name: "acme/site",
  private: false,
  default_branch: "main",
  html_url: "https://github.com/acme/site",
};
const TOOL: RemoteRepositoryDto = {
  id: 13,
  full_name: "other/tool",
  private: false,
  default_branch: "main",
  html_url: "https://github.com/other/tool",
};

/** A Core with `cortex` in a readable Git folder; GitHub is connected only when a test says so. */
function seed(github: GitHubDto | null = null) {
  const core = new FakeCore({ projects: [PROJECT] });
  core.insights.set(PROJECT.project_id, makeInsights(PROJECT));
  if (github) core.github = github;
  return core;
}

/** Opens the Projects screen and waits until the panel read the repository and GitHub's side of the project. */
async function openPanel(core: FakeCore) {
  const rendered = await renderApp(core);
  await openConfig(rendered.user, "Projects");
  await screen.findByRole("heading", { name: "Local changes" });
  await screen.findByRole("heading", { name: "GitHub" });
  await waitFor(() => expect(screen.queryByText("Reading the repository…")).toBeNull());
  await waitFor(() => expect(screen.queryByText("Reading the link…")).toBeNull());
  return rendered;
}

const changed = () => within(screen.getByRole("list", { name: "Changed files" }));

describe("Repository panel: changes and history", () => {
  it("lists each changed file with its kind and marks, a rename as old to new, and the branch line", async () => {
    const core = seed();
    core.changes.set(
      PROJECT.project_id,
      makeChanges({
        branch: "feature",
        upstream: "origin/feature",
        ahead: 2,
        behind: 1,
        clean: false,
        files: [
          file("src/app.ts", { staged: true, unstaged: true }),
          file("src/new.ts", { kind: "renamed", original_path: "src/old.ts", staged: true, unstaged: false }),
          file("docs/gone.md", { kind: "deleted" }),
          file("odd\u0007name.txt", { display_path: "odd?name.txt", kind: "untracked" }),
        ],
      }),
    );
    await openPanel(core);

    expect(screen.getByText("Branch feature, upstream origin/feature (2 ahead, 1 behind)")).toBeInTheDocument();
    const rows = changed().getAllByRole("listitem");
    expect(rows).toHaveLength(4);
    expect(rows[0]).toHaveTextContent("Modified");
    expect(rows[0]).toHaveTextContent("src/app.ts");
    expect(rows[0]).toHaveTextContent("staged");
    expect(rows[0]).toHaveTextContent("unstaged");
    expect(rows[1]).toHaveTextContent("Renamed");
    expect(rows[1]).toHaveTextContent("src/old.ts → src/new.ts");
    expect(within(rows[1]).queryByText("unstaged")).toBeNull();
    expect(rows[2]).toHaveTextContent("Deleted");
    expect(rows[2]).toHaveTextContent("docs/gone.md");
    expect(rows[3]).toHaveTextContent("odd?name.txt");
    expect(screen.queryByText("No local changes")).toBeNull();
  });

  it("says there are no local changes for a clean tree and lists the recent commits", async () => {
    const core = seed();
    core.history.set(PROJECT.project_id, [
      { id: "a".repeat(40), short_id: "aaaaaaa", author: "Ada Tester", date: "2026-10-03T09:30:00Z", subject: "Add the panel" },
      { id: "b".repeat(40), short_id: "bbbbbbb", author: "Grace H", date: "2026-10-01T08:00:00Z", subject: "Start the project" },
    ]);
    await openPanel(core);

    expect(screen.getByText("No local changes")).toBeInTheDocument();
    expect(screen.getByText("Branch main, no upstream")).toBeInTheDocument();
    expect(screen.getByText("aaaaaaa")).toBeInTheDocument();
    expect(screen.getByText("Add the panel")).toBeInTheDocument();
    expect(screen.getByText("Ada Tester · 2026-10-03")).toBeInTheDocument();
    expect(screen.getByText("Start the project")).toBeInTheDocument();
  });

  it("warns when the list of files was cut", async () => {
    const core = seed();
    core.changes.set(PROJECT.project_id, makeChanges({ clean: false, truncated: true, files: [file("a.txt")] }));
    await openPanel(core);

    expect(screen.getByText("List cut: more files changed than shown")).toBeInTheDocument();
  });

  it("reads the repository again only on Refresh", async () => {
    const core = seed();
    const { user } = await openPanel(core);
    expect(core.callsTo("repositoryChanges")).toEqual([["project-1"]]);
    expect(core.callsTo("repositoryHistory")).toEqual([["project-1"]]);

    core.changes.set(PROJECT.project_id, makeChanges({ clean: false, files: [file("later.txt")] }));
    await new Promise((resolve) => setTimeout(resolve, 30));
    expect(core.callsTo("repositoryChanges")).toHaveLength(1);

    await user.click(screen.getByRole("button", { name: "Refresh" }));

    expect(await screen.findByText("later.txt")).toBeInTheDocument();
    expect(core.callsTo("repositoryChanges")).toHaveLength(2);
  });

  it("shows an error from Git with a Retry that reads again, and nothing is retried by itself", async () => {
    const core = seed();
    core.githubFailures.set("repositoryChanges", errorDto("repository.unreadable", "Git could not read this repository"));
    const { user } = await renderApp(core);
    await openConfig(user, "Projects");

    expect(await screen.findByRole("alert")).toHaveTextContent("Git could not read this repository");
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(core.callsTo("repositoryChanges")).toHaveLength(1);

    core.githubFailures.clear();
    await user.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByText("No local changes")).toBeInTheDocument();
    expect(core.callsTo("repositoryChanges")).toHaveLength(2);
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it.each([
    ["repository.not_a_repository", "This folder is not a Git repository, so there are no changes to show."],
    ["repository.git_missing", "Git was not found on this computer, so Cortex cannot read the repository. Install Git, then press Refresh."],
  ])("explains %s plainly, with no error box, no Retry and no GitHub part", async (code, explanation) => {
    const core = seed(connectedGitHub());
    core.githubFailures.set("repositoryChanges", errorDto(code, "Git said no"));
    const { user } = await renderApp(core);
    await openConfig(user, "Projects");

    expect(await screen.findByText(explanation)).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    expect(screen.queryByRole("heading", { name: "GitHub" })).toBeNull();
    expect(core.callsTo("projectGithub")).toEqual([]);
  });
});

describe("Repository panel: the diff of a file", () => {
  async function openDiff(core: FakeCore, path = "src/app.ts") {
    core.changes.set(PROJECT.project_id, makeChanges({ clean: false, files: [file(path, { display_path: `${path} (shown)` })] }));
    const rendered = await openPanel(core);
    await rendered.user.click(changed().getByRole("button", { name: /shown/ }));
    return rendered;
  }

  it("loads the diff by the real path and colors added, removed and hunk lines", async () => {
    const core = seed();
    core.diffs.set("project-1:src/app.ts", {
      path: "src/app.ts",
      lines: ["@@ -1,2 +1,2 @@", " same", "-removed", "+added"],
      truncated: false,
      binary: false,
      secrets_masked: false,
    });
    await openDiff(core);

    const text = await screen.findByLabelText("Diff lines");
    expect(core.callsTo("repositoryDiff")).toEqual([["project-1", "src/app.ts"]]);
    expect(within(text).getByText("@@ -1,2 +1,2 @@")).toHaveAttribute("data-line", "hunk");
    expect(within(text).getByText("same")).toHaveAttribute("data-line", "ctx");
    expect(within(text).getByText("-removed")).toHaveAttribute("data-line", "del");
    expect(within(text).getByText("+added")).toHaveAttribute("data-line", "add");
    expect(text.tagName).toBe("PRE");
    expect(screen.getByText("Shown here only. Not sent to any agent.")).toBeInTheDocument();
    expect(screen.queryByText("Diff cut: only the first part is shown")).toBeNull();
    expect(screen.queryByText("Values that look like secrets were hidden")).toBeNull();
    expect(screen.queryByText("Binary file: no text to show")).toBeNull();
  });

  it.each<[string, Partial<FileDiffDto>, string]>([
    ["truncated", { truncated: true }, "Diff cut: only the first part is shown"],
    ["secrets_masked", { secrets_masked: true, lines: ["+key = [REDACTED]"] }, "Values that look like secrets were hidden"],
  ])("warns when the diff is %s", async (_name, flags, warning) => {
    const core = seed();
    core.diffs.set("project-1:src/app.ts", {
      path: "src/app.ts",
      lines: ["@@ -1 +1 @@", "+x"],
      truncated: false,
      binary: false,
      secrets_masked: false,
      ...flags,
    });
    await openDiff(core);

    expect(await screen.findByText(warning)).toBeInTheDocument();
    expect(screen.getByText("Shown here only. Not sent to any agent.")).toBeInTheDocument();
  });

  it("says a binary file has no text to show instead of an empty box", async () => {
    const core = seed();
    core.diffs.set("project-1:src/app.ts", { path: "src/app.ts", lines: [], truncated: false, binary: true, secrets_masked: false });
    await openDiff(core);

    expect(await screen.findByText("Binary file: no text to show")).toBeInTheDocument();
    expect(screen.queryByLabelText("Diff lines")).toBeNull();
    expect(screen.getByText("Shown here only. Not sent to any agent.")).toBeInTheDocument();
  });

  it("shows a failed diff as an error with Retry, and a second click on the file hides the diff", async () => {
    const core = seed();
    core.githubFailures.set("repositoryDiff", errorDto("repository.path_not_changed", "That file is not changed any more"));
    const { user } = await openDiff(core);

    expect(await screen.findByRole("alert")).toHaveTextContent("That file is not changed any more");
    expect(core.callsTo("repositoryDiff")).toHaveLength(1);

    core.githubFailures.clear();
    await user.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByLabelText("Diff lines")).toBeInTheDocument();
    expect(core.callsTo("repositoryDiff")).toHaveLength(2);

    await user.click(changed().getByRole("button", { name: /shown/ }));
    expect(screen.queryByLabelText("Diff lines")).toBeNull();
  });
});

describe("Repository panel: GitHub", () => {
  it("asks to connect in Settings when GitHub is not connected, and asks GitHub nothing", async () => {
    const core = seed();
    await openPanel(core);

    expect(screen.getByText("Connect GitHub in Settings > My Account to link a repository.")).toBeInTheDocument();
    expect(screen.getByText("Cortex never clones or changes your folder.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Link a repository" })).toBeNull();
    for (const method of ["githubRepositories", "githubBranches", "setProjectGithubLink"]) {
      expect(core.callsTo(method), method).toEqual([]);
    }
  });

  it("picks a repository by search, then a branch (the default one first), links, and unlinks", async () => {
    const core = seed(connectedGitHub());
    core.githubRepos = { repositories: [WIDGETS, SITE, TOOL], installations: 1, truncated: false };
    core.githubBranchLists.set("acme/widgets", {
      branches: [
        { name: "develop", head: "d".repeat(40) },
        { name: "trunk", head: "e".repeat(40) },
      ],
      truncated: false,
    });
    const { user } = await openPanel(core);

    await user.click(screen.getByRole("button", { name: "Link a repository" }));
    const list = await screen.findByRole("list", { name: "Repositories" });
    expect(within(list).getAllByRole("listitem")).toHaveLength(3);
    expect(within(list).getByRole("button", { name: /acme\/widgets/ })).toHaveTextContent("private");
    expect(within(list).getByRole("button", { name: /acme\/site/ })).not.toHaveTextContent("private");

    await user.type(screen.getByRole("searchbox", { name: "Search repositories" }), "WIDG");
    expect(within(list).getAllByRole("listitem")).toHaveLength(1);
    await user.clear(screen.getByRole("searchbox", { name: "Search repositories" }));
    await user.type(screen.getByRole("searchbox", { name: "Search repositories" }), "nothing like this");
    expect(screen.getByText("No repository matches your search.")).toBeInTheDocument();
    await user.clear(screen.getByRole("searchbox", { name: "Search repositories" }));
    await user.type(screen.getByRole("searchbox", { name: "Search repositories" }), "acme/w");
    await user.click(within(screen.getByRole("list", { name: "Repositories" })).getByRole("button", { name: /acme\/widgets/ }));

    expect(core.callsTo("githubBranches")).toEqual([["acme/widgets"]]);
    const branch = await screen.findByRole("combobox", { name: "Branch" });
    expect(branch).toHaveValue("trunk");
    await user.selectOptions(branch, "develop");
    await user.click(screen.getByRole("button", { name: "Link" }));

    expect(core.callsTo("setProjectGithubLink")).toEqual([["project-1", 11, "acme/widgets", "develop"]]);
    expect(await screen.findByText("Local branch: main (from Git)")).toBeInTheDocument();
    expect(screen.getByText("Linked GitHub branch: acme/widgets develop (from GitHub)")).toBeInTheDocument();
    expect(screen.getByText("Local HEAD is at the tip of develop on GitHub")).toBeInTheDocument();
    expect(screen.queryByRole("combobox", { name: "Branch" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Unlink" }));

    expect(core.callsTo("clearProjectGithubLink")).toEqual([["project-1"]]);
    await waitFor(() => expect(screen.queryByText("Linked GitHub branch: acme/widgets develop (from GitHub)")).toBeNull());
    expect(screen.getByRole("button", { name: "Link a repository" })).toBeInTheDocument();
  });

  it("shows the Core's message when the folder was not cloned from the repository, and links nothing", async () => {
    const core = seed(connectedGitHub());
    core.githubRepos = { repositories: [SITE], installations: 1, truncated: false };
    core.githubFailures.set(
      "setProjectGithubLink",
      errorDto("github.remote_mismatch", "No remote of this project's folder points to that repository", {
        remediation: "Choose the repository this folder was cloned from, or clone it yourself first.",
      }),
    );
    const { user } = await openPanel(core);

    await user.click(screen.getByRole("button", { name: "Link a repository" }));
    await user.click(await screen.findByRole("button", { name: /acme\/site/ }));
    await screen.findByRole("combobox", { name: "Branch" });
    await user.click(screen.getByRole("button", { name: "Link" }));

    expect(await screen.findByRole("alert")).toHaveTextContent("No remote of this project's folder points to that repository");
    expect(screen.getByText("Choose the repository this folder was cloned from, or clone it yourself first.")).toBeInTheDocument();
    expect(screen.queryByText(/Linked GitHub branch/)).toBeNull();
    expect(screen.getByRole("combobox", { name: "Branch" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Link" })).toBeEnabled();
  });

  it("explains an App installed nowhere, with a button to the install page, and a cut list", async () => {
    const core = seed(connectedGitHub());
    core.githubRepos = { repositories: [], installations: 0, truncated: false };
    const { user } = await openPanel(core);

    await user.click(screen.getByRole("button", { name: "Link a repository" }));

    expect(await screen.findByText("The Cortex GitHub App is not installed on any repository yet")).toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Choose repositories on GitHub" }));
    expect(core.callsTo("githubOpenPage")).toEqual([["install"]]);

    await user.click(screen.getByRole("button", { name: "Cancel" }));
    core.githubRepos = { repositories: [SITE], installations: 1, truncated: true };
    await user.click(screen.getByRole("button", { name: "Link a repository" }));
    expect(await screen.findByText("List cut: more repositories exist than shown")).toBeInTheDocument();
  });

  it("shows a failed repository list with Retry, which reads it again only when pressed", async () => {
    const core = seed(connectedGitHub());
    core.githubRepos = { repositories: [SITE], installations: 1, truncated: false };
    core.githubFailures.set("githubRepositories", errorDto("github.rate_limited", "GitHub is limiting requests for now", { category: "integration" }));
    const { user } = await openPanel(core);

    await user.click(screen.getByRole("button", { name: "Link a repository" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("GitHub is limiting requests for now");
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(core.callsTo("githubRepositories")).toHaveLength(1);

    core.githubFailures.clear();
    const picker = screen.getByRole("alert").parentElement as HTMLElement;
    await user.click(within(picker).getByRole("button", { name: "Retry" }));

    expect(await screen.findByRole("button", { name: /acme\/site/ })).toBeInTheDocument();
    expect(core.callsTo("githubRepositories")).toHaveLength(2);
  });

  it.each([
    ["differs", "Local HEAD differs from the tip of main on GitHub (nothing was fetched)"],
    ["same", "Local HEAD is at the tip of main on GitHub"],
    ["no_local_commit", "This repository has no commit yet, so it cannot be compared with main on GitHub."],
  ] as const)("says what GitHub reports when the check is %s, next to what Git reports", async (state, sentence) => {
    const core = seed(connectedGitHub());
    core.projectGithubs.set(
      PROJECT.project_id,
      makeProjectGitHub({
        link: { repository_id: 12, full_name: "acme/site", branch: "main" },
        local_branch: "wip",
        remote: { state, head: "f".repeat(40), error: null },
      }),
    );
    await openPanel(core);

    expect(screen.getByText("Local branch: wip (from Git)")).toBeInTheDocument();
    expect(screen.getByText("Linked GitHub branch: acme/site main (from GitHub)")).toBeInTheDocument();
    expect(screen.getByText(sentence)).toBeInTheDocument();
  });

  it("says the branch was removed on GitHub and lets the person choose another one", async () => {
    const core = seed(connectedGitHub());
    core.githubRepos = { repositories: [SITE], installations: 1, truncated: false };
    core.projectGithubs.set(
      PROJECT.project_id,
      makeProjectGitHub({
        link: { repository_id: 12, full_name: "acme/site", branch: "gone" },
        remote: {
          state: "failed",
          head: null,
          error: errorDto("github.branch_not_found", "The branch no longer exists on GitHub", { remediation: "Choose another branch." }),
        },
      }),
    );
    const { user } = await openPanel(core);

    expect(screen.getByText("The branch was removed on GitHub")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();

    await user.click(screen.getByRole("button", { name: "Choose another branch" }));
    const branch = await screen.findByRole("combobox", { name: "Branch" });
    expect(core.callsTo("githubBranches")).toEqual([["acme/site"]]);
    expect(core.callsTo("githubRepositories")).toEqual([]);
    expect(screen.queryByRole("button", { name: "Back" })).toBeNull();
    await user.selectOptions(branch, "develop");
    await user.click(screen.getByRole("button", { name: "Link" }));

    expect(core.callsTo("setProjectGithubLink")).toEqual([["project-1", 12, "acme/site", "develop"]]);
    expect(await screen.findByText("Linked GitHub branch: acme/site develop (from GitHub)")).toBeInTheDocument();
    expect(screen.queryByText("The branch was removed on GitHub")).toBeNull();
  });

  it("shows another failure of the remote check with a Retry that asks again only when pressed", async () => {
    const core = seed(connectedGitHub());
    core.projectGithubs.set(
      PROJECT.project_id,
      makeProjectGitHub({
        link: { repository_id: 12, full_name: "acme/site", branch: "main" },
        remote: {
          state: "failed",
          head: null,
          error: errorDto("github.unreachable", "GitHub cannot be reached", { category: "integration" }),
        },
      }),
    );
    const { user } = await openPanel(core);

    expect(screen.getByRole("alert")).toHaveTextContent("GitHub cannot be reached");
    expect(screen.getByText("Local branch: main (from Git)")).toBeInTheDocument();
    await new Promise((resolve) => setTimeout(resolve, 50));
    expect(core.callsTo("projectGithub")).toHaveLength(1);

    core.projectGithubs.set(
      PROJECT.project_id,
      makeProjectGitHub({
        link: { repository_id: 12, full_name: "acme/site", branch: "main" },
        remote: { state: "same", head: "f".repeat(40), error: null },
      }),
    );
    await user.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByText("Local HEAD is at the tip of main on GitHub")).toBeInTheDocument();
    expect(core.callsTo("projectGithub")).toHaveLength(2);
  });

  it("keeps showing the link, with the way to reconnect, when GitHub is not connected any more", async () => {
    const core = seed();
    core.projectGithubs.set(
      PROJECT.project_id,
      makeProjectGitHub({
        link: { repository_id: 12, full_name: "acme/site", branch: "main" },
        remote: { state: "not_connected", head: null, error: null },
      }),
    );
    await openPanel(core);

    expect(screen.getByText("Linked GitHub branch: acme/site main (from GitHub)")).toBeInTheDocument();
    expect(screen.getByText("Connect GitHub in Settings > My Account to link a repository.")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "Unlink" })).toBeNull();
  });
});
