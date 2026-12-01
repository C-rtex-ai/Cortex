import { screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import type { AgentDto, InstructionDto, ProjectInsightsDto, RepositoryDto, StackFindingDto } from "../api/types";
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

const file = (path: string) => screen.getByRole("listitem", { name: path });
const buttonsOf = (row: HTMLElement) => within(row).getAllByRole("button").map((button) => button.textContent);

describe("Projects screen", () => {
  it("opens from Workspace, beside Agents and Tasks, and not from the main sidebar", async () => {
    const { user } = await renderApp(seed());
    const primary = within(screen.getByRole("navigation", { name: "Primary" }));
    expect(primary.queryByRole("button", { name: "Projects" })).toBeNull();

    await openPage(user, "Projects");

    expect(await screen.findByRole("heading", { name: "Projects" })).toBeInTheDocument();
    const pages = within(screen.getByRole("navigation", { name: "Workspace pages" }));
    expect(pages.getByRole("button", { name: "Projects" })).toHaveAttribute("aria-current", "page");
    expect(primary.getByRole("button", { name: "Workspace" })).toHaveAttribute("aria-current", "page");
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

  it("shows the code graph, asks for an update and follows it to ready (WIT-58)", async () => {
    const core = seed();
    const { user } = await openLooked(core);
    const section = within(screen.getByRole("region", { name: "Code graph" }));

    expect(
      await section.findByText("Not built yet. Cortex builds it when an objective ends or an agent's session closes."),
    ).toBeInTheDocument();
    await user.click(section.getByRole("button", { name: "Update now" }));

    expect(core.callsTo("refreshCodeGraph")).toEqual([["project-1"]]);
    expect(await section.findByText(/^Update queued/)).toBeInTheDocument();
    expect(section.getByRole("button", { name: "Update now" })).toBeDisabled();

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
        error_code: null,
        error: null,
      },
    ];
    core.emit("graph.status_changed", { project_id: "project-1", state: "ready" });

    expect(await section.findByText(/^Ready · updated .* · 15,865 nodes, 40,210 edges$/)).toBeInTheDocument();
    expect(section.getByRole("button", { name: "Update now" })).toBeEnabled();
  });

  it("says when Graphify is missing and keeps a failed update's previous graph", async () => {
    const core = seed();
    const base = {
      project_id: "project-1",
      reason: null,
      started_at: null,
      duration_ms: null,
      nodes: null,
      edges: null,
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
        error: "Graphify update failed (exit 1): boom",
      },
    ];
    core.emit("graph.status_changed", { project_id: "project-1", state: "failed" });
    expect(await section.findByText(/^The last update failed; the graph updated .* still answers\.$/)).toBeInTheDocument();
    expect(section.getByText("Graphify update failed (exit 1): boom")).toBeInTheDocument();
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
    expect(screen.getByText("main")).toBeInTheDocument();

    core.insights.get("project-1")!.repository.branch = "feature";
    await user.click(screen.getByRole("button", { name: "Look again" }));

    expect(await screen.findByText("feature")).toBeInTheDocument();
    expect(screen.queryByText("main")).toBeNull();
  });

  it("chooses among the projects and looks at the one chosen", async () => {
    const core = new FakeCore({ projects: [PROJECT, OTHER] });
    core.insights.set(OTHER.project_id, makeInsights(OTHER, { repository: makeRepository({ branch: "develop" }) }));
    const { user } = await openLooked(core);
    const picker = screen.getByRole("combobox", { name: "Project" });
    expect(picker).toHaveValue("project-1");
    expect(within(picker).getAllByRole("option").map((option) => option.textContent)).toEqual(["cortex", "site"]);
    expect(screen.getByText("C:\\work\\cortex")).toBeInTheDocument();

    await user.selectOptions(picker, "project-2");

    expect(await screen.findByText("develop")).toBeInTheDocument();
    expect(screen.getByText("C:\\work\\site")).toBeInTheDocument();
    expect(core.callsTo("inspectProject")).toEqual([["project-1"], ["project-2"]]);
  });

  it("does not show the previous project while the chosen one is looked at", async () => {
    const core = new FakeCore({ projects: [PROJECT, OTHER] });
    const { user } = await openLooked(core);
    expect(screen.getByText("main")).toBeInTheDocument();
    const answer = deferred<ProjectInsightsDto>();
    core.inspectProject = () => answer.promise;

    await user.selectOptions(screen.getByRole("combobox", { name: "Project" }), "project-2");

    expect(await screen.findByText("Looking at the folder…")).toBeInTheDocument();
    expect(screen.queryByRole("heading", { name: "Repository" })).toBeNull();
    expect(screen.queryByText("main")).toBeNull();
    answer.resolve(makeInsights(OTHER, { repository: makeRepository({ branch: "develop" }) }));
    expect(await screen.findByText("develop")).toBeInTheDocument();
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

    await user.selectOptions(screen.getByRole("combobox", { name: "Project" }), "project-2");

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
      expect(screen.queryByRole("combobox", { name: "Project" })).toBeNull();
      expect(screen.queryByRole("button", { name: "Remove project" })).toBeNull();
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
      expect(screen.getByRole("combobox", { name: "Project" })).toHaveValue("project-1");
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
      const picker = screen.getByRole("combobox", { name: "Project" });
      await waitFor(() => expect(picker).toHaveValue("project-new-1"));
      await waitFor(() => expect(core.callsTo("inspectProject").at(-1)).toEqual(["project-new-1"]));
      expect(within(picker).getAllByRole("option").map((option) => option.textContent)).toEqual(["cortex", "site-api"]);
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
      expect(screen.getByRole("combobox", { name: "Project" })).toHaveValue("project-1");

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
      expect(screen.getByRole("combobox", { name: "Project" })).toHaveValue("project-new-1");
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
        stack: [{ name: "Rust", kind: "language", confidence: "high", evidence: ["Cargo.toml"], more_evidence: 0 }],
        instructions: [makeInstruction()],
      });
      await openProjects(core);

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent(message);
      if (reason) expect(screen.getByText(reason)).toBeInTheDocument();
      for (const name of ["Repository", "Stack", "Instruction files"]) {
        expect(screen.queryByRole("heading", { name })).toBeNull();
      }
      expect(screen.queryByText("Rust")).toBeNull();
      expect(screen.queryByRole("listitem", { name: "AGENTS.md" })).toBeNull();
      // The project can still be removed.
      expect(screen.getByRole("button", { name: "Remove project" })).toBeEnabled();
    });
  });

  describe("repository", () => {
    const dirty = { staged: 1, modified: 2, untracked: 3, conflicted: 4, partial: false, clean: false };

    it.each<[string, Partial<RepositoryDto>, string[]]>([
      ["a clean repository", {}, ["main", "a1b2c3d", "clean"]],
      ["the counts of a dirty one", { changes: dirty }, ["1 staged, 2 modified, 3 untracked, 4 conflicted"]],
      ["a detached HEAD", { branch: null, detached: true, head: "9f8e7d6" }, ["detached HEAD", "9f8e7d6"]],
      ["a branch without a commit", { head: null }, ["main", "no commits yet"]],
      ["a folder inside a repository", { subfolder: true, top_level: "C:\\work\\mono" }, ["inside a repository at C:\\work\\mono"]],
      ["a linked worktree", { linked_worktree: true }, ["linked worktree"]],
      [
        "counts that are lower bounds",
        { changes: { ...dirty, staged: 0, conflicted: 0, partial: true } },
        ["2 modified, 3 untracked", "(counts are lower bounds)"],
      ],
      ["a folder that is not a repository", { state: "none", branch: null, head: null, changes: null }, ["Not a Git repository"]],
      ["that Git was not found", { state: "git_missing", branch: null, head: null, changes: null }, ["Git was not found"]],
      [
        "why Git could not read the folder",
        { state: "unreadable", reason: "detected dubious ownership", branch: null, head: null, changes: null },
        ["detected dubious ownership"],
      ],
    ])("shows %s", async (_name, repository, texts) => {
      const core = seed({ repository: makeRepository(repository) });
      await openLooked(core);

      for (const text of texts) expect(screen.getByText(text)).toBeInTheDocument();
      if (repository.state === undefined) {
        // A repository on a branch with changes counted says so; it never says it is not one.
        expect(screen.queryByText("Not a Git repository")).toBeNull();
      } else {
        expect(screen.queryByText("Branch")).toBeNull();
      }
    });

    it("does not say the counts are cut when they are not", async () => {
      await openLooked(seed({ repository: makeRepository({ changes: dirty }) }));
      expect(screen.queryByText(/lower bounds/)).toBeNull();
    });

    it("says whether a task can get a worktree of its own, and why not", async () => {
      await openLooked(seed());
      expect(screen.getByText("Tasks that need their own worktree: available")).toBeInTheDocument();
    });

    it("gives the reason a task cannot get a worktree of its own", async () => {
      await openLooked(
        seed({
          repository: makeRepository({ state: "none", branch: null, head: null, changes: null }),
          isolation_blocker: "the folder is not in a Git repository",
        }),
      );
      expect(
        screen.getByText("Tasks that need their own worktree: unavailable — the folder is not in a Git repository"),
      ).toBeInTheDocument();
    });
  });

  describe("stack", () => {
    const STACK: StackFindingDto[] = [
      { name: "TypeScript", kind: "language", confidence: "high", evidence: ["tsconfig.json", "package.json"], more_evidence: 3 },
      { name: "Rust", kind: "language", confidence: "medium", evidence: ["Cargo.toml"], more_evidence: 0 },
      { name: "React", kind: "framework", confidence: "medium", evidence: ["package.json"], more_evidence: 0 },
      { name: "Vite", kind: "tool", confidence: "low", evidence: ["vite.config.ts"], more_evidence: 0 },
    ];

    it("groups what the manifests name by kind, each with its confidence and its evidence", async () => {
      await openLooked(seed({ stack: STACK }));

      const row = (group: string, name: string) =>
        within(screen.getByRole("group", { name: group })).getByText(name).closest("li") as HTMLElement;
      const typescript = row("Languages", "TypeScript");
      expect(within(typescript).getByText("high confidence")).toBeInTheDocument();
      // Two files are listed, and three more are counted.
      expect(within(typescript).getByText("tsconfig.json")).toBeInTheDocument();
      expect(within(typescript).getByText("package.json")).toBeInTheDocument();
      expect(within(typescript).getByText("+3 more")).toBeInTheDocument();
      const rust = row("Languages", "Rust");
      expect(within(rust).getByText("medium confidence")).toBeInTheDocument();
      expect(within(rust).getByText("Cargo.toml")).toBeInTheDocument();
      expect(within(rust).queryByText(/more/)).toBeNull();
      expect(within(row("Frameworks", "React")).getByText("medium confidence")).toBeInTheDocument();
      expect(within(row("Tools", "Vite")).getByText("low confidence")).toBeInTheDocument();
      // The evidence is a detail that stays closed until it is asked for.
      for (const evidence of screen.getAllByText("Evidence")) {
        expect(evidence.closest("details")).not.toHaveAttribute("open");
      }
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

  describe("instruction files", () => {
    function files(): InstructionDto[] {
      return [
        makeInstruction({ path: "AGENTS.md", state: "pending", bytes: 1200 }),
        makeInstruction({
          path: "docs/CLAUDE.md",
          format: "claude_md",
          format_label: "CLAUDE.md",
          folder: "docs",
          bytes: 300,
          state: "included",
        }),
        makeInstruction({
          path: "CLAUDE.md",
          format: "claude_md",
          format_label: "CLAUDE.md",
          bytes: 2048,
          state: "changed",
          fingerprint: "new-version",
        }),
        makeInstruction({
          path: ".claude/rules.md",
          format: "claude_folder_md",
          format_label: ".claude/*.md",
          folder: ".claude",
          state: "excluded",
        }),
        makeInstruction({
          path: "legacy/AGENTS.md",
          folder: "legacy",
          bytes: 90_000,
          state: "unavailable",
          problem: "too_large",
          problem_text: "It is larger than 64 KiB.",
          preview: null,
        }),
      ];
    }

    it("says what these files are, that Cortex hands an agent only the ones included, and that an agent CLI may read them itself", async () => {
      await openLooked(seed({ instructions: files() }));

      expect(screen.getByText(/untrusted text from the repository, shown here so you can review them/)).toBeInTheDocument();
      expect(
        screen.getByText(
          /Cortex hands an agent only the files you include, as guidance that cannot change permissions, approvals or Cortex rules\./,
        ),
      ).toBeInTheDocument();
      expect(
        screen.getByText(
          /Excluding a file does not stop an agent CLI from reading CLAUDE\.md or AGENTS\.md from the project folder on its own; Cortex cannot turn that off\./,
        ),
      ).toBeInTheDocument();
      // It no longer says that nothing reaches an agent unless the person includes it.
      expect(screen.queryByText(/Nothing is given until you include it/)).toBeNull();
      expect(screen.getByText("5 files")).toBeInTheDocument();
    });

    it("says at a file that is not reviewed or is excluded that an agent CLI may still read it from the folder", async () => {
      await openLooked(seed({ instructions: files() }));

      const cli = "An agent CLI may still read it from the folder on its own.";
      expect(
        within(file("AGENTS.md")).getByText(`Cortex does not hand it to agents until you include it. ${cli}`),
      ).toBeInTheDocument();
      expect(within(file(".claude/rules.md")).getByText(`Cortex does not hand it to agents. ${cli}`)).toBeInTheDocument();
      // A file that is included, changed or unavailable says its own state instead.
      for (const path of ["docs/CLAUDE.md", "CLAUDE.md", "legacy/AGENTS.md"]) {
        expect(within(file(path)).queryByText(/An agent CLI may still read it/), path).toBeNull();
      }
    });

    it("lists the files in the order of the Core, each with its format, scope, size and state", async () => {
      await openLooked(seed({ instructions: files() }));

      const rows = within(screen.getByRole("list", { name: "Instruction files" })).getAllByRole("listitem");
      expect(rows.map((row) => row.getAttribute("aria-label"))).toEqual([
        "AGENTS.md",
        "docs/CLAUDE.md",
        "CLAUDE.md",
        ".claude/rules.md",
        "legacy/AGENTS.md",
      ]);
      expect(within(file("AGENTS.md")).getByText("AGENTS.md · Whole project · 1.2 KiB")).toBeInTheDocument();
      expect(within(file("docs/CLAUDE.md")).getByText("CLAUDE.md · Folder docs · 300 B")).toBeInTheDocument();
      expect(within(file("CLAUDE.md")).getByText("CLAUDE.md · Whole project · 2.0 KiB")).toBeInTheDocument();
      expect(within(file(".claude/rules.md")).getByText(".claude/*.md · Folder .claude · 1.2 KiB")).toBeInTheDocument();
    });

    it("says how each file stands and offers the decisions that make sense for it", async () => {
      await openLooked(seed({ instructions: files() }));

      expect(within(file("AGENTS.md")).getByText("Not reviewed")).toBeInTheDocument();
      expect(buttonsOf(file("AGENTS.md"))).toEqual(["Include", "Exclude"]);

      expect(within(file("docs/CLAUDE.md")).getByText("Included")).toBeInTheDocument();
      expect(buttonsOf(file("docs/CLAUDE.md"))).toEqual(["Exclude"]);

      expect(
        within(file("CLAUDE.md")).getByText("Changed since you included it — not given to agents"),
      ).toBeInTheDocument();
      expect(buttonsOf(file("CLAUDE.md"))).toEqual(["Include changed version", "Exclude"]);

      expect(within(file(".claude/rules.md")).getByText("Excluded")).toBeInTheDocument();
      expect(buttonsOf(file(".claude/rules.md"))).toEqual(["Include"]);
    });

    it("cannot decide on a file that is unavailable, and says why", async () => {
      const core = seed({ instructions: files() });
      const { user } = await openLooked(core);
      const row = file("legacy/AGENTS.md");

      expect(within(row).getByText("Unavailable")).toBeInTheDocument();
      expect(within(row).getByText("It is larger than 64 KiB.")).toBeInTheDocument();
      expect(within(row).queryByText("Preview")).toBeNull();
      for (const button of within(row).getAllByRole("button")) expect(button).toBeDisabled();
      expect(buttonsOf(row)).toEqual(["Include", "Exclude"]);

      await user.click(within(row).getByRole("button", { name: "Include legacy/AGENTS.md" }));
      expect(core.callsTo("setProjectInstruction")).toEqual([]);
    });

    it("includes a file with the fingerprint it was shown with, then looks again", async () => {
      const list = files();
      const core = seed({ instructions: list });
      const { user } = await openLooked(core);
      const looks = core.callsTo("inspectProject").length;

      await user.click(screen.getByRole("button", { name: "Include AGENTS.md" }));

      await waitFor(() =>
        expect(core.callsTo("setProjectInstruction")).toEqual([["project-1", "AGENTS.md", true, list[0].fingerprint]]),
      );
      expect(await within(file("AGENTS.md")).findByText("Included")).toBeInTheDocument();
      expect(buttonsOf(file("AGENTS.md"))).toEqual(["Exclude"]);
      expect(core.callsTo("inspectProject").length).toBeGreaterThan(looks);
    });

    it("excludes a file that was included", async () => {
      const list = files();
      const core = seed({ instructions: list });
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Exclude docs/CLAUDE.md" }));

      await waitFor(() =>
        expect(core.callsTo("setProjectInstruction")).toEqual([["project-1", "docs/CLAUDE.md", false, list[1].fingerprint]]),
      );
      expect(await within(file("docs/CLAUDE.md")).findByText("Excluded")).toBeInTheDocument();
      expect(buttonsOf(file("docs/CLAUDE.md"))).toEqual(["Include"]);
    });

    it("includes the changed version of a file with the fingerprint of that version", async () => {
      const core = seed({ instructions: files() });
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Include changed version CLAUDE.md" }));

      await waitFor(() =>
        expect(core.callsTo("setProjectInstruction")).toEqual([["project-1", "CLAUDE.md", true, "new-version"]]),
      );
      const row = file("CLAUDE.md");
      expect(await within(row).findByText("Included")).toBeInTheDocument();
      expect(within(row).queryByText(/Changed since/)).toBeNull();
      expect(buttonsOf(row)).toEqual(["Exclude"]);
    });

    it("tells the person to look again when the file changed after it was listed, and shows the new version", async () => {
      const list = files();
      const core = seed({ instructions: list });
      const { user } = await openLooked(core);
      // Someone edits the file after the screen listed it.
      list[0].fingerprint = "edited";
      list[0].bytes = 1300;

      await user.click(screen.getByRole("button", { name: "Include AGENTS.md" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("That file changed after it was listed.");
      expect(alert).toHaveTextContent("Look at the project again, read the new content, and include it then.");
      expect(alert).not.toHaveTextContent("instruction.changed_since_listed");
      expect(await within(file("AGENTS.md")).findByText(/1\.3 KiB/)).toBeInTheDocument();
      expect(within(file("AGENTS.md")).getByText("Not reviewed")).toBeInTheDocument();

      // What the screen shows now carries the new fingerprint: including again is accepted.
      await user.click(screen.getByRole("button", { name: "Include AGENTS.md" }));
      await waitFor(() => expect(core.callsTo("setProjectInstruction").at(-1)).toEqual(["project-1", "AGENTS.md", true, "edited"]));
      expect(await within(file("AGENTS.md")).findByText("Included")).toBeInTheDocument();
      expect(screen.queryByRole("alert")).toBeNull();
    });

    it("says in plain words that a file cannot be given when the Core refuses it", async () => {
      const core = seed({ instructions: files() });
      core.setProjectInstruction = async () => {
        throw errorDto("instruction.unavailable", "`AGENTS.md` cannot be given", { remediation: "Fix `it` first" });
      };
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Include AGENTS.md" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent("That file cannot be given to agents.");
      expect(alert).toHaveTextContent("Fix the file in the project, then press Look again.");
      // The row is back for another try.
      expect(screen.getByRole("button", { name: "Include AGENTS.md" })).toBeEnabled();
    });

    it("says there is none when the folder holds no instruction file", async () => {
      await openLooked(seed());

      expect(screen.getByText("No instruction files found in this project.")).toBeInTheDocument();
      expect(screen.queryByRole("list", { name: "Instruction files" })).toBeNull();
      expect(screen.getByText("0 files")).toBeInTheDocument();
    });

    describe("preview", () => {
      it("is the text of the file, in a closed detail", async () => {
        await openLooked(seed({ instructions: [makeInstruction({ preview: "Line one\nLine two" })] }));

        const row = file("AGENTS.md");
        const detail = within(row).getByText("Preview").closest("details");
        expect(detail).not.toHaveAttribute("open");
        expect(detail?.querySelector("pre")?.textContent).toBe("Line one\nLine two");
      });

      it("is never read as markup: it shows as the characters it is made of", async () => {
        const hostile = '<img src=x onerror="window.__pwned = true"><script>window.__pwned = true</script><b>bold</b>';
        await openLooked(seed({ instructions: [makeInstruction({ preview: hostile })] }));

        const row = file("AGENTS.md");
        expect(row.querySelector("img, script, b")).toBeNull();
        expect(within(row).queryByRole("img")).toBeNull();
        expect(row.querySelector("pre")?.textContent).toBe(hostile);
        expect(within(row).getByText(/<img src=x onerror=/)).toBeInTheDocument();
        expect((window as { __pwned?: boolean }).__pwned).toBeUndefined();
      });

      it("is left out when the file could not be read", async () => {
        await openLooked(
          seed({ instructions: [makeInstruction({ state: "unavailable", problem: "unreadable", preview: null })] }),
        );

        expect(screen.queryByText("Preview")).toBeNull();
        expect(file("AGENTS.md").querySelector("pre")).toBeNull();
      });
    });

    describe("warnings", () => {
      it("says that a file looks like it holds a secret, and that the preview masks it", async () => {
        await openLooked(seed({ instructions: [makeInstruction({ secret_like: true })] }));

        expect(within(file("AGENTS.md")).getByText("Looks like it contains a secret; masked below")).toBeInTheDocument();
        expect(screen.queryByText(/hidden or control characters/i)).toBeNull();
      });

      it("says that hidden or control characters are shown in the preview as code points, not removed", async () => {
        await openLooked(seed({ instructions: [makeInstruction({ hidden_characters: true })] }));

        expect(
          within(file("AGENTS.md")).getByText("Contains hidden or control characters, shown in the preview as <U+XXXX>"),
        ).toBeInTheDocument();
        expect(screen.queryByText(/removed from the preview/)).toBeNull();
        expect(screen.queryByText(/contains a secret/)).toBeNull();
      });

      it("shows no warning for a file that has none", async () => {
        await openLooked(seed({ instructions: [makeInstruction()] }));

        expect(screen.queryByText(/contains a secret/)).toBeNull();
        expect(screen.queryByText(/hidden or control characters/i)).toBeNull();
      });
    });

    describe("a file that cannot be seen in full", () => {
      const SECRET = "A value in it looks like a secret and the preview masks it, so you could not see all of it. Fix the file to include it.";
      const HIDDEN = "It holds characters that are invisible or change how text reads, so you could not see all of it. Fix the file to include it.";

      it("keeps its preview with the secret masked, says why it cannot be included, and takes no decision", async () => {
        const masked = "# Deploy\napi_key = ********\nRun the tests.";
        const core = seed({
          instructions: [
            makeInstruction({
              path: "CLAUDE.md",
              format: "claude_md",
              format_label: "CLAUDE.md",
              state: "unavailable",
              problem: "looks_secret",
              problem_text: SECRET,
              secret_like: true,
              preview: masked,
            }),
          ],
        });
        const { user } = await openLooked(core);
        const row = file("CLAUDE.md");

        expect(within(row).getByText("Unavailable")).toBeInTheDocument();
        expect(within(row).getByText(SECRET)).toBeInTheDocument();
        expect(within(row).getByText("Looks like it contains a secret; masked below")).toBeInTheDocument();
        // The text is still there to read, with the secret masked.
        expect(within(row).getByText("Preview")).toBeInTheDocument();
        expect(row.querySelector("pre")?.textContent).toBe(masked);
        expect(buttonsOf(row)).toEqual(["Include", "Exclude"]);
        for (const button of within(row).getAllByRole("button")) expect(button).toBeDisabled();
        expect(within(row).queryByText(/An agent CLI may still read it/)).toBeNull();

        await user.click(within(row).getByRole("button", { name: "Include CLAUDE.md" }));
        expect(core.callsTo("setProjectInstruction")).toEqual([]);
      });

      it("shows hidden characters as the literal text the Core put in their place, and takes no decision", async () => {
        const text = "Use tabs<U+E0041> only<U+202E> please";
        const core = seed({
          instructions: [
            makeInstruction({
              state: "unavailable",
              problem: "hidden_characters",
              problem_text: HIDDEN,
              hidden_characters: true,
              preview: text,
            }),
          ],
        });
        const { user } = await openLooked(core);
        const row = file("AGENTS.md");

        expect(within(row).getByText(HIDDEN)).toBeInTheDocument();
        expect(
          within(row).getByText("Contains hidden or control characters, shown in the preview as <U+XXXX>"),
        ).toBeInTheDocument();
        expect(row.querySelector("pre")?.textContent).toBe(text);
        expect(within(row).getByText(/<U\+E0041>/)).toBeInTheDocument();
        expect(buttonsOf(row)).toEqual(["Include", "Exclude"]);
        for (const button of within(row).getAllByRole("button")) expect(button).toBeDisabled();

        await user.click(within(row).getByRole("button", { name: "Exclude AGENTS.md" }));
        expect(core.callsTo("setProjectInstruction")).toEqual([]);
      });
    });

    describe("what the agents receive", () => {
      it("names the runtimes that take the files and the ones that do not, and the limits", async () => {
        await openLooked(
          seed({
            runtimes: [
              { runtime_id: "claude-code", name: "Claude Code", takes_instructions: true },
              { runtime_id: "codex", name: "Codex", takes_instructions: true },
              { runtime_id: "opencode", name: "OpenCode", takes_instructions: false },
            ],
            limits: { scan_depth: 4, scan_folders: 200, instruction_files: 12, instruction_kib: 64, delivered_instructions: 4 },
          }),
        );

        expect(
          screen.getByText(
            "Included files reach agents running on Claude Code and Codex. Agents running on OpenCode do not receive them.",
          ),
        ).toBeInTheDocument();
        expect(
          screen.getByText("Limits: up to 12 files of 64 KiB each are listed, and at most 4 are handed to one agent."),
        ).toBeInTheDocument();
      });

      it("says so when no runtime takes them", async () => {
        await openLooked(seed({ runtimes: [{ runtime_id: "opencode", name: "OpenCode", takes_instructions: false }] }));

        expect(
          screen.getByText("No runtime receives included files. Agents running on OpenCode do not receive them."),
        ).toBeInTheDocument();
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
  });

  describe("removing the project", () => {
    it("is disabled while the project has agents, and says how many to remove first", async () => {
      const agents = [makeAgent({ project_id: "project-1" }), makeAgent({ project_id: "project-1" })];
      const core = seed({}, agents);
      const { user } = await openLooked(core);

      const button = screen.getByRole("button", { name: "Remove project" });
      expect(button).toBeDisabled();
      expect(screen.getByText("Remove its 2 agents first")).toBeInTheDocument();
      expect(button).toHaveAccessibleDescription("Remove its 2 agents first");

      await user.click(button);
      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(core.callsTo("removeProject")).toEqual([]);
    });

    it("says it in the singular for one agent", async () => {
      await openLooked(seed({}, [makeAgent({ project_id: "project-1" })]));

      expect(screen.getByText("Remove its 1 agent first")).toBeInTheDocument();
    });

    it("counts only the agents of the project it shows", async () => {
      const core = seed({}, [makeAgent({ project_id: "project-9" })]);
      await openLooked(core);

      expect(screen.getByRole("button", { name: "Remove project" })).toBeEnabled();
      expect(screen.queryByText(/Remove its/)).toBeNull();
    });

    it("asks first, saying that the folder is not touched, and does nothing when the answer is no", async () => {
      const core = seed();
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Remove project" }));

      const dialog = await screen.findByRole("alertdialog", { name: "Remove project?" });
      expect(dialog).toHaveTextContent("cortex is removed from Cortex");
      expect(dialog).toHaveTextContent("Its folder and the files in it are not touched.");
      await user.click(within(dialog).getByRole("button", { name: "Cancel" }));

      expect(screen.queryByRole("alertdialog")).toBeNull();
      expect(core.callsTo("removeProject")).toEqual([]);
      expect(screen.getByRole("combobox", { name: "Project" })).toHaveValue("project-1");
    });

    it("removes the project and shows the empty state when it was the only one", async () => {
      const core = seed();
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Remove project" }));
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      await waitFor(() => expect(core.callsTo("removeProject")).toEqual([["project-1"]]));
      expect(await screen.findByText(/No projects yet/)).toBeInTheDocument();
      await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
      expect(screen.queryByRole("combobox", { name: "Project" })).toBeNull();
      expect(screen.getByText("0 projects")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Look again" })).toBeDisabled();
    });

    it("chooses another project after it removes the one shown", async () => {
      const core = new FakeCore({ projects: [PROJECT, OTHER] });
      core.insights.set(OTHER.project_id, makeInsights(OTHER, { repository: makeRepository({ branch: "develop" }) }));
      const { user } = await openLooked(core);

      await user.click(screen.getByRole("button", { name: "Remove project" }));
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      expect(await screen.findByText("develop")).toBeInTheDocument();
      const picker = screen.getByRole("combobox", { name: "Project" });
      expect(picker).toHaveValue("project-2");
      expect(within(picker).getAllByRole("option").map((option) => option.textContent)).toEqual(["site"]);
      expect(screen.getByText("1 project")).toBeInTheDocument();
      expect(core.callsTo("inspectProject").at(-1)).toEqual(["project-2"]);
    });

    it("says in plain words that the project has agents when an agent came meanwhile, and shows why it is blocked", async () => {
      const core = seed();
      const { user } = await openLooked(core);
      // An agent is added to the project after the screen looked at it.
      core.agents.push(makeAgent({ project_id: "project-1" }));

      await user.click(screen.getByRole("button", { name: "Remove project" }));
      await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Remove" }));

      const alert = await screen.findByRole("alert");
      expect(alert).toHaveTextContent('Project "cortex" still has 1 agent');
      expect(alert).toHaveTextContent("Remove the project's agents first, then remove the project.");
      expect(alert).not.toHaveTextContent("project.in_use");
      await waitFor(() => expect(screen.queryByRole("alertdialog")).toBeNull());
      // The project stays, and the screen looked again: the agent shows.
      expect(screen.getByRole("combobox", { name: "Project" })).toHaveValue("project-1");
      expect(await screen.findByText("Remove its 1 agent first")).toBeInTheDocument();
      expect(screen.getByRole("button", { name: "Remove project" })).toBeDisabled();
    });
  });
});
