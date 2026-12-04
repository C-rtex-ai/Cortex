import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { ChangedFileDto, FileDiffDto, GitHubDto } from "../api/types";
import {
  FakeCore,
  connectedGitHub,
  errorDto,
  makeChanges,
  makeInsights,
  makeProject,
} from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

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

/** A Core with `cortex` in a readable Git folder; GitHub is connected only when a test says so. */
function seed(github: GitHubDto | null = null) {
  const core = new FakeCore({ projects: [PROJECT] });
  core.insights.set(PROJECT.project_id, makeInsights(PROJECT));
  if (github) core.github = github;
  return core;
}

/** Opens the Projects screen and waits until the panel read the repository. */
async function openPanel(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Projects");
  await screen.findByRole("heading", { name: "Repository" });
  await waitFor(() => expect(screen.queryByText("Reading the repository…")).toBeNull());
  return rendered;
}

/** The local changes are folded until opened (WIT-61). */
async function unfold(user: { click(element: Element): Promise<void> }) {
  await user.click(screen.getByRole("button", { name: /^Local changes/ }));
}

const changed = () => within(screen.getByRole("list", { name: "Changed files" }));

describe("Repository panel: changes and history", () => {
  it("lists each changed file with its kind and marks, a rename as old to new, and the branch chips", async () => {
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
    const { user } = await openPanel(core);

    expect(screen.getByTitle("Branch")).toHaveTextContent("feature");
    // 2 ahead, 1 behind its upstream.
    const upstream = screen.getByTitle("Upstream origin/feature");
    expect(upstream.textContent).toBe("21origin/feature");
    expect(within(upstream).getByLabelText("ahead")).toBeInTheDocument();
    const fold = screen.getByRole("button", { name: /^Local changes/ });
    expect(fold).toHaveAttribute("aria-expanded", "false");
    expect(fold).toHaveTextContent("4 files");
    expect(screen.queryByRole("list", { name: "Changed files" })).toBeNull();
    await unfold(user);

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

    expect(screen.getByRole("heading", { name: "No local changes" })).toBeInTheDocument();
    expect(screen.getByTitle("Branch")).toHaveTextContent("main");
    expect(screen.getByText("no upstream")).toBeInTheDocument();
    expect(screen.getByText("aaaaaaa")).toHaveAttribute("title", "a".repeat(40));
    expect(screen.getByText("Add the panel")).toBeInTheDocument();
    expect(screen.getByText(/^Ada Tester · /)).toBeInTheDocument();
    expect(screen.getByText("Start the project")).toBeInTheDocument();
  });

  it("warns when the list of files was cut", async () => {
    const core = seed();
    core.changes.set(PROJECT.project_id, makeChanges({ clean: false, truncated: true, files: [file("a.txt")] }));
    const { user } = await openPanel(core);
    expect(screen.getByRole("button", { name: /^Local changes/ })).toHaveTextContent("1+ file");
    await unfold(user);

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

    expect(await screen.findByRole("button", { name: /^Local changes/ })).toHaveTextContent("1 file");
    await unfold(user);
    expect(screen.getByText("later.txt")).toBeInTheDocument();
    expect(core.callsTo("repositoryChanges")).toHaveLength(2);
  });

  it("shows an error from Git with a Retry that reads again, and nothing is retried by itself", async () => {
    const core = seed();
    core.githubFailures.set("repositoryChanges", errorDto("repository.unreadable", "Git could not read this repository"));
    const { user } = await renderApp(core);
    await openPage(user, "Projects");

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
    await openPage(user, "Projects");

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
    await unfold(rendered.user);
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
