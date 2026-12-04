import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto, ProjectInsightsDto, RepositoryDto, StackFindingDto } from "../api/types";
import { folderName } from "../state/ProjectsProvider";
import {
  FakeCore,
  deferred,
  errorDto,
  makeAgent,
  makeInsights,
  makeInstruction,
  makeProject,
  makeRepository,
} from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

// Projects (WIT-61): the projects as tabs, the repository, the code graph and the stack. The instruction files are
// on the Behaviours page now (policies.test.tsx); the changes and commits have tests of their own (repositoryPanel).

const PROJECT = makeProject({ project_id: "project-1", name: "cortex", root_path: "C:\\work\\cortex" });
const OTHER = makeProject({ project_id: "project-2", name: "site", root_path: "C:\\work\\site" });

/** A Core that lists `cortex` and finds `insights` in its folder. */
function seed(insights: Partial<ProjectInsightsDto> = {}, agents: AgentDto[] = []) {
  const core = new FakeCore({ projects: [PROJECT], agents });
  core.insights.set(PROJECT.project_id, makeInsights(PROJECT, insights));
  return core;
}

async function openProjects(core: FakeCore) {
  const rendered = await renderApp(core);
  await openPage(rendered.user, "Projects");
  await screen.findByRole("heading", { name: "Projects" });
  return rendered;
}

/** Opens the screen and waits for the first look at the folder. */
async function openLooked(core: FakeCore) {
  const rendered = await openProjects(core);
  await screen.findByRole("heading", { name: "Repository" });
  return rendered;
}

const tabs = () => within(screen.getByRole("tablist", { name: "Projects" }));
/** The names of the projects' tabs, and the one chosen. */
const tabNames = () => tabs().getAllByRole("tab").map((tab) => tab.textContent);
const chosen = () => tabs().getByRole("tab", { selected: true }).textContent;
const RUST: StackFindingDto = { name: "Rust", kind: "language", confidence: "high", evidence: ["Cargo.toml"], more_evidence: 0 };
const REACT: StackFindingDto = { name: "React", kind: "framework", confidence: "medium", evidence: ["package.json"], more_evidence: 0 };

describe("Projects screen", () => {
  it("opens from the Workspace group, beside Agents and Tasks", async () => {
    const { user } = await renderApp(seed());
    await openPage(user, "Projects");

    expect(await screen.findByRole("heading", { name: "Projects" })).toBeInTheDocument();
    const workspace = within(within(screen.getByRole("navigation", { name: "Primary" })).getByRole("group", { name: "Workspace" }));
    expect(workspace.getByRole("button", { name: /^Projects/ })).toHaveAttribute("aria-current", "page");
    expect(workspace.getByRole("button", { name: /^Agents/ })).toBeInTheDocument();
    expect(workspace.getByRole("button", { name: /^Tasks/ })).toBeInTheDocument();
    expect(screen.getByText("1 project")).toBeInTheDocument();
  });

  it("reads nothing until the screen is opened, then looks at the chosen project once", async () => {
    const core = seed();
    const { user } = await renderApp(core);
    expect(core.callsTo("inspectProject")).toEqual([]);

    await openPage(user, "Projects");
    await screen.findByRole("heading", { name: "Repository" });
    expect(core.callsTo("inspectProject")).toEqual([["project-1"]]);

    await user.click(screen.getByRole("button", { name: "Look again" }));
    await waitFor(() => expect(core.callsTo("inspectProject")).toEqual([["project-1"], ["project-1"]]));
  });

  it("shows the code graph, asks for an update and follows it to ready with the tokens it saves (WIT-58)", async () => {
    const core = seed();
    const { user } = await openLooked(core);
    const section = within(screen.getByRole("region", { name: "Code graph" }));

    expect(
      await section.findByText("Not built yet. Cortex builds it when an objective ends or an agent's session closes."),
    ).toBeInTheDocument();
    await user.click(section.getByRole("button", { name: "Update" }));

    expect(core.callsTo("refreshCodeGraph")).toEqual([["project-1"]]);
    expect(await section.findByText(/^Update queued/)).toBeInTheDocument();
    expect(section.getByRole("button", { name: "Update" })).toBeDisabled();

    core.codeGraphs = [
      {
        project_id: "project-1",
        state: "ready",
        reason: "requested",
        updated_at: "2026-12-01T12:00:00Z",
        started_at: "2026-12-01T11:59:58Z",
        duration_ms: 1900,
        nodes: 15865,
        edges: 40210,
        corpus_tokens: 1142400,
        query_tokens: 1615,
        error_code: null,
        error: null,
      },
    ];
    core.emit("graph.status_changed", { project_id: "project-1", state: "ready" });

    expect(await section.findByText(/^Up to date/)).toBeInTheDocument();
    expect(section.getByText("15,865")).toBeInTheDocument();
    expect(section.getByText("40,210")).toBeInTheDocument();
    expect(section.getByText("tokens saved per question")).toBeInTheDocument();
    expect(section.getByText("707× fewer than reading the whole project")).toBeInTheDocument();
    expect(section.getByRole("button", { name: "Update" })).toBeEnabled();
  });

  it("says when the graph tool is missing and keeps a failed update's previous graph", async () => {
    const core = seed();
    const base = {
      project_id: "project-1",
      reason: null,
      started_at: null,
      duration_ms: null,
      nodes: null,
      edges: null,
      corpus_tokens: null,
      query_tokens: null,
      error_code: null,
      error: null,
    };
    core.codeGraphs = [{ ...base, state: "tool_missing", updated_at: null }];
    await openLooked(core);
    const section = within(screen.getByRole("region", { name: "Code graph" }));
    expect(await section.findByText(/uv tool install graphifyy/)).toBeInTheDocument();

    core.codeGraphs = [
      {
        ...base,
        state: "failed",
        updated_at: "2026-12-01T12:00:00Z",
        error_code: "graph.update_failed",
        error: "The code graph update failed (exit 1): boom",
      },
    ];
    core.emit("graph.status_changed", { project_id: "project-1", state: "failed" });
    expect(await section.findByText(/^The last update failed; the graph from .* still answers\.$/)).toBeInTheDocument();
    expect(section.getByText("The code graph update failed (exit 1): boom")).toBeInTheDocument();
  });

  it("says that it looks while the Core reads the folder", async () => {
    const core = seed();
    const answer = deferred<ProjectInsightsDto>();
    core.inspectProject = () => answer.promise;
    await openProjects(core);

    expect(screen.getByText("Looking at the folder…")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Repository" })).toBeNull();

    answer.resolve(makeInsights(PROJECT));
    expect(await screen.findByRole("heading", { name: "Repository" })).toBeInTheDocument();
    expect(screen.queryByText("Looking at the folder…")).toBeNull();
  });

  it("shows the error of the Core when the look fails, with no sections", async () => {
    const core = seed();
    core.inspectProject = async () => {
      throw errorDto("project.not_found", "No project `project-1`");
    };
    await openProjects(core);

    expect(await screen.findByRole("alert")).toHaveTextContent("This project no longer exists.");
    expect(screen.queryByText("Looking at the folder…")).toBeNull();
    expect(screen.queryByRole("heading", { name: "Repository" })).toBeNull();
  });

  it("looks again on Look again and shows what the folder holds now", async () => {
    const core = seed();
    const { user } = await openLooked(core);
    expect(screen.getByText("No known manifest found, so nothing is inferred.")).toBeInTheDocument();

    core.insights.get("project-1")!.stack = [RUST];
    await user.click(screen.getByRole("button", { name: "Look again" }));

    expect(await screen.findByText("Rust")).toBeInTheDocument();
    expect(screen.queryByText(/nothing is inferred/)).toBeNull();
  });

  it("chooses among the projects and looks at the one chosen", async () => {
    const core = new FakeCore({ projects: [PROJECT, OTHER] });
    core.insights.set(OTHER.project_id, makeInsights(OTHER, { stack: [REACT] }));
    const { user } = await openLooked(core);
    expect(tabNames()).toEqual(["cortex", "site"]);
    expect(chosen()).toBe("cortex");
    expect(screen.getByText("C:\\work\\cortex")).toBeInTheDocument();

    await user.click(tabs().getByRole("tab", { name: "site" }));

    expect(await screen.findByText("React")).toBeInTheDocument();
    expect(chosen()).toBe("site");
    expect(screen.getByText("C:\\work\\site")).toBeInTheDocument();
    expect(core.callsTo("inspectProject")).toEqual([["project-1"], ["project-2"]]);
  });

  it("does not show the previous project while the chosen one is looked at", async () => {
    const core = new FakeCore({ projects: [PROJECT, OTHER] });
    core.insights.set(PROJECT.project_id, makeInsights(PROJECT, { stack: [RUST] }));
    const { user } = await openLooked(core);
    expect(screen.getByText("Rust")).toBeInTheDocument();
    const answer = deferred<ProjectInsightsDto>();
    core.inspectProject = () => answer.promise;

    await user.click(tabs().getByRole("tab", { name: "site" }));

    expect(await screen.findByText("Looking at the folder…")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Repository" })).toBeNull();
    expect(screen.queryByText("Rust")).toBeNull();
    answer.resolve(makeInsights(OTHER, { stack: [REACT] }));
    expect(await screen.findByText("React")).toBeInTheDocument();
  });

  it("does not keep the failure of one project while another is looked at", async () => {
    const core = new FakeCore({ projects: [PROJECT, OTHER] });
    const answer = deferred<ProjectInsightsDto>();
    core.inspectProject = async (projectId) => {
      if (projectId === "project-1") throw errorDto("project.not_found", "No project `project-1`");
      return answer.promise;
    };
    const { user } = await openProjects(core);
    expect(await screen.findByRole("alert")).toHaveTextContent("This project no longer exists.");

    await user.click(tabs().getByRole("tab", { name: "site" }));

    expect(await screen.findByText("Looking at the folder…")).toBeInTheDocument();
    expect(screen.queryByRole("alert")).toBeNull();
    answer.resolve(makeInsights(OTHER));
    expect(await screen.findByRole("heading", { name: "Repository" })).toBeInTheDocument();
  });

  describe("empty", () => {
    it("says that there is no project and offers to connect a folder, with nothing to remove or look at", async () => {
      const core = new FakeCore({ projects: [] });
      await openProjects(core);

      expect(await screen.findByText(/No projects yet/)).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Connect folder…" })).toBeEnabled();
      expect(screen.getByRole("button", { name: "Look again" })).toBeDisabled();
      expect(screen.queryByRole("tablist", { name: "Projects" })).toBeNull();
      expect(screen.queryByRole("button", { name: /^Remove project/ })).toBeNull();
      expect(screen.getByText("0 projects")).toBeInTheDocument();
      expect(core.callsTo("inspectProject")).toEqual([]);
    });
  });

  describe("connecting a folder", () => {
    it("does nothing when the dialog is cancelled", async () => {
      const core = seed();
      const { user } = await openLooked(core);
      core.pickedProjectFolder = null;

      await user.click(screen.getByRole("button", { name: "Connect folder…" }));

      await waitFor(() => expect(core.callsTo("pickProjectFolder")).toHaveLength(1));
      expect(core.callsTo("createProject")).toEqual([]);
      expect(screen.queryByRole("alert")).toBeNull();
      expect(chosen()).toBe("cortex");
      expect(screen.getByRole("button", { name: "Connect folder…" })).toBeEnabled();
    });

    it("names the project after the folder, chooses it and looks at it", async () => {
      const core = seed();
      const { user } = await openLooked(core);
      core.pickedProjectFolder = "D:\\clients\\site-api\\";

      await user.click(screen.getByRole("button", { name: "Connect folder…" }));

      await waitFor(() =>
        expect(core.callsTo("createProject")).toEqual([[{ name: "site-api", root_path: "D:\\clients\\site-api\\" }]]),
      );
      await waitFor(() => expect(chosen()).toBe("site-api"));
      await waitFor(() => expect(core.callsTo("inspectProject").at(-1)).toEqual(["project-new-1"]));
      expect(tabNames()).toEqual(["cortex", "site-api"]);
      // The project is in the list the rest of the app reads, too.
      expect(screen.getByText("2 projects")).toBeInTheDocument();
    });

    it("shows why a folder was refused, in plain words, and keeps the chosen project", async () => {
      const core = seed();
      const { user } = await openLooked(core);
      core.pickedProjectFolder = "D:\\locked";
      core.createProject = async () => {
        throw errorDto("project.unreadable_root", "EACCES: permission denied, scandir", {
          remediation: "Check `acl` for the folder",
        });
      };

      await user.click(screen.getByRole("button", { name: "Connect folder…" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("Cortex cannot read that folder.");
      expect(alert).toHaveTextContent("Choose a folder your account can open, or fix its permissions, then try again.");
      expect(alert).not.toHaveTextContent("project.unreadable_root");
      expect(alert).not.toHaveTextContent("EACCES");
      expect(chosen()).toBe("cortex");

      await user.click(within(alert).getByRole("button", { name: "Dismiss" }));
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("can connect the first project of an empty workspace", async () => {
      const core = new FakeCore({ projects: [] });
      const { user } = await openProjects(core);
      core.pickedProjectFolder = "/home/me/shop";

      await user.click(screen.getByRole("button", { name: "Connect folder…" }));

      expect(await screen.findByRole("heading", { name: "Repository" })).toBeInTheDocument();
      expect(core.callsTo("createProject")).toEqual([[{ name: "shop", root_path: "/home/me/shop" }]]);
      expect(chosen()).toBe("shop");
      expect(screen.queryByText(/No projects yet/)).toBeNull();
    });
  });

  describe("folder name", () => {
    it.each([
      ["C:\\work\\site-api", "site-api"],
      ["C:\\work\\site-api\\", "site-api"],
      ["/home/me/shop", "shop"],
      ["/home/me/shop/", "shop"],
      ["C:\\", "C:"],
      ["/", "/"],
    ])("is the last segment of %s", (path, name) => {
      expect(folderName(path)).toBe(name);
    });
  });

  describe("access to the folder", () => {
    it.each([
      ["missing", "The folder of this project is not there.", null],
      ["not_a_folder", "The path of this project is not a folder.", null],
      ["denied", "Cortex is not allowed to read the folder of this project.", "Access is denied. (os error 5)"],
    ] as const)("tells that the folder is %s and shows nothing else about it", async (access, message, reason) => {
      const core = seed({
        access,
        access_reason: reason,
        repository: makeRepository({ state: "none", branch: null, head: null, changes: null }),
        stack: [RUST],
        instructions: [makeInstruction()],
      });
      await openProjects(core);

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent(message);
      if (reason) expect(screen.getByText(reason)).toBeInTheDocument();
      for (const name of ["Repository", "Code graph", "Stack"]) {
        expect(screen.queryByRole("heading", { name })).toBeNull();
      }
      expect(screen.queryByText("Rust")).toBeNull();
      // The project can still be removed.
      expect(screen.getByRole("button", { name: "Remove project cortex" })).toBeEnabled();
    });
  });

  describe("repository", () => {
    it.each<[string, Partial<RepositoryDto>, string]>([
      ["a linked worktree", { linked_worktree: true }, "linked worktree"],
      ["a folder inside a larger repository", { subfolder: true, top_level: "C:\\work\\mono" }, "inside a larger repository"],
      ["a folder that is not a repository", { state: "none", branch: null, head: null, changes: null }, "Not a Git repository"],
      ["that Git was not found", { state: "git_missing", branch: null, head: null, changes: null }, "Git was not found"],
      [
        "why Git could not read the folder",
        { state: "unreadable", reason: "detected dubious ownership", branch: null, head: null, changes: null },
        "detected dubious ownership",
      ],
    ])("shows %s", async (_name, repository, text) => {
      const core = seed({ repository: makeRepository(repository) });
      await openLooked(core);

      const section = within(screen.getByRole("region", { name: "Repository" }));
      expect(section.getByText(text)).toBeInTheDocument();
      if (repository.subfolder) expect(section.getByText(text)).toHaveAttribute("title", "C:\\work\\mono");
      // Only a repository Git can read gets the panel of its changes.
      if (repository.state === undefined) expect(core.callsTo("repositoryChanges")).toEqual([["project-1"]]);
      else expect(core.callsTo("repositoryChanges")).toEqual([]);
    });

    it("says nothing about worktrees when a task can get one of its own", async () => {
      await openLooked(seed());
      expect(screen.queryByText("No worktrees for tasks")).toBeNull();
    });

    it("says when a task cannot get a worktree of its own, and why", async () => {
      await openLooked(
        seed({
          repository: makeRepository({ state: "none", branch: null, head: null, changes: null }),
          isolation_blocker: "the folder is not in a Git repository",
        }),
      );
      expect(screen.getByText("No worktrees for tasks").closest("span")).toHaveAttribute(
        "title",
        "the folder is not in a Git repository",
      );
    });
  });

  describe("stack", () => {
    const STACK: StackFindingDto[] = [
      { name: "TypeScript", kind: "language", confidence: "high", evidence: ["tsconfig.json", "package.json"], more_evidence: 3 },
      { name: "Rust", kind: "language", confidence: "medium", evidence: ["Cargo.toml"], more_evidence: 0 },
      REACT,
      { name: "Vite", kind: "tool", confidence: "low", evidence: ["vite.config.ts"], more_evidence: 0 },
    ];

    it("groups what the manifests name by kind, each with its confidence and its evidence", async () => {
      await openLooked(seed({ stack: STACK }));

      const chip = (group: string, name: string) =>
        within(screen.getByRole("group", { name: group })).getByText(name).closest("li") as HTMLElement;
      const typescript = chip("Languages", "TypeScript");
      expect(typescript).toHaveAttribute("data-confidence", "high");
      // Two files are named, and three more are counted.
      expect(typescript).toHaveAttribute("title", "Found in tsconfig.json, package.json, +3 more");
      const rust = chip("Languages", "Rust");
      expect(rust).toHaveAttribute("data-confidence", "medium");
      expect(rust).toHaveAttribute("title", "Found in Cargo.toml");
      expect(chip("Frameworks", "React")).toHaveAttribute("data-confidence", "medium");
      expect(chip("Tools", "Vite")).toHaveAttribute("data-confidence", "low");
      expect(screen.queryByText(/nothing is inferred/)).toBeNull();
    });

    it("leaves out a group with nothing in it", async () => {
      await openLooked(seed({ stack: [STACK[3]] }));

      expect(screen.getByRole("group", { name: "Tools" })).toBeInTheDocument();
      expect(screen.queryByRole("group", { name: "Languages" })).toBeNull();
      expect(screen.queryByRole("group", { name: "Frameworks" })).toBeNull();
    });

    it("says that nothing is inferred when no manifest names anything", async () => {
      await openLooked(seed());

      expect(screen.getByText("No known manifest found, so nothing is inferred.")).toBeInTheDocument();
      expect(screen.queryByRole("group", { name: "Languages" })).toBeNull();
    });
  });

  describe("not looked at", () => {
    it("lists where the bounded look did not go, in a closed detail", async () => {
      await openLooked(
        seed({
          skipped: [
            { path: "vendor/lib", reason: "nested_repository", text: "Another repository: not looked into." },
            { path: "", reason: "entry_limit", text: "Stopped after 5000 entries." },
          ],
        }),
      );

      const summary = screen.getByText("Not looked at (2)");
      expect(summary.closest("details")).not.toHaveAttribute("open");
      expect(screen.getByText("vendor/lib")).toBeInTheDocument();
      expect(screen.getByText(/Another repository: not looked into\./)).toBeInTheDocument();
      expect(screen.getByText("project root")).toBeInTheDocument();
      expect(screen.getByText(/Stopped after 5000 entries\./)).toBeInTheDocument();
    });

    it("is absent when the look went everywhere", async () => {
      await openLooked(seed());

      expect(screen.queryByText(/Not looked at/)).toBeNull();
    });
  });

  describe("removing the project", () => {
    const remove = () => screen.getByRole("button", { name: "Remove project cortex" });

    it("is disabled while the project has agents, and says how many to remove first", async () => {
      const agents = [makeAgent({ project_id: "project-1" }), makeAgent({ project_id: "project-1" })];
      const core = seed({}, agents);
      const { user } = await openLooked(core);

      expect(remove()).toBeDisabled();
      expect(remove()).toHaveAccessibleDescription("Remove its 2 agents first");

      await user.click(remove());
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(core.callsTo("removeProject")).toEqual([]);
    });

    it("says it in the singular for one agent", async () => {
      await openLooked(seed({}, [makeAgent({ project_id: "project-1" })]));

      expect(remove()).toHaveAccessibleDescription("Remove its 1 agent first");
    });

    it("counts only the agents of the project it shows", async () => {
      const core = seed({}, [makeAgent({ project_id: "project-9" })]);
      await openLooked(core);

      expect(remove()).toBeEnabled();
      expect(remove()).not.toHaveAccessibleDescription(/Remove its/);
    });

    it("asks first, saying that the folder is not touched, and does nothing when the answer is no", async () => {
      const core = seed();
      const { user } = await openLooked(core);

      await user.click(remove());

      const dialog = await screen.findByRole("alertdialog", { name: "Remove project?" });
      expect(dialog).toHaveTextContent("cortex is removed from Cortex");
      expect(dialog).toHaveTextContent("Its folder and the files in it are not touched.");
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(core.callsTo("removeProject")).toEqual([]);
      expect(chosen()).toBe("cortex");
    });

    it("removes the project and shows the empty state when it was the only one", async () => {
      const core = seed();
      const { user } = await openLooked(core);

      await user.click(remove());
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      await waitFor(() => expect(core.callsTo("removeProject")).toEqual([["project-1"]]));
      expect(await screen.findByText(/No projects yet/)).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
      expect(screen.queryByRole("tablist", { name: "Projects" })).toBeNull();
      expect(screen.getByText("0 projects")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Look again" })).toBeDisabled();
    });

    it("chooses another project after it removes the one shown", async () => {
      const core = new FakeCore({ projects: [PROJECT, OTHER] });
      core.insights.set(OTHER.project_id, makeInsights(OTHER, { stack: [REACT] }));
      const { user } = await openLooked(core);

      await user.click(remove());
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      expect(await screen.findByText("React")).toBeInTheDocument();
      expect(tabNames()).toEqual(["site"]);
      expect(chosen()).toBe("site");
      expect(screen.getByText("1 project")).toBeInTheDocument();
      expect(core.callsTo("inspectProject").at(-1)).toEqual(["project-2"]);
    });

    it("says in plain words that the project has agents when an agent came meanwhile, and shows why it is blocked", async () => {
      const core = seed();
      const { user } = await openLooked(core);
      // An agent is added to the project after the screen looked at it.
      core.agents.push(makeAgent({ project_id: "project-1" }));

      await user.click(remove());
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent('Project "cortex" still has 1 agent');
      expect(alert).toHaveTextContent("Remove the project's agents first, then remove the project.");
      expect(alert).not.toHaveTextContent("project.in_use");
      await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
      // The project stays, and the screen looked again: the agent shows.
      expect(chosen()).toBe("cortex");
      await waitFor(() => expect(remove()).toHaveAccessibleDescription("Remove its 1 agent first"));
      expect(remove()).toBeDisabled();
    });
  });
});
