import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from "react";

import type { CortexClient } from "../api/client";
import { toErrorDto } from "../api/errors";
import type { CodeGraphDto, ErrorDto, InstructionDto, ProjectInsightsDto } from "../api/types";
import { useAgents } from "./AgentsProvider";

interface ProjectsApi {
  /** The project the screen shows: the one chosen, else the first the Core lists; `null` while it lists none. */
  projectId: string | null;
  /** The Core's last look at `projectId`; `null` until it arrives, or while another project is looked at. */
  insights: ProjectInsightsDto | null;
  /** Why the last look failed; the answer above is then the previous one, if any. */
  error: ErrorDto | null;
  /** Why the last connect, include, exclude or remove was refused; cleared by the next of them. */
  problem: ErrorDto | null;
  /** The folder dialog is open, or the project it chose is being connected. */
  connecting: boolean;
  select(projectId: string): void;
  /** Looks at the chosen project now (the Core reads the folder and runs Git on each call); resolves when that is done. */
  refresh(): Promise<void>;
  /** Asks for a folder, connects it as a project and chooses it. Cancelling the dialog changes nothing. Never rejects: see `problem`. */
  connect(): Promise<void>;
  /** Including approves the content shown for `instruction`. Looks again afterwards (also when it fails). Never rejects: see `problem`. */
  setInstruction(instruction: InstructionDto, include: boolean): Promise<void>;
  /** Forgets the chosen project; its folder is not touched. Never rejects: see `problem`. */
  remove(): Promise<void>;
  dismissProblem(): void;
  /** One look at any project, for a view that is not the Projects screen; the chosen project is left as it is. */
  inspect(projectId: string): Promise<ProjectInsightsDto>;
  /** The chosen project's code graph (WIT-58), kept current by `graph.status_changed`; `null` until it is read. */
  codeGraph: CodeGraphDto | null;
  /** Why the code graphs could not be read, or an update not asked for. */
  graphError: ErrorDto | null;
  /** Asks for an update of the chosen project's code graph now. Never rejects: see `graphError`. */
  refreshGraph(): Promise<void>;
}

const ProjectsContext = createContext<ProjectsApi | null>(null);

export function useProjects(): ProjectsApi {
  const api = useContext(ProjectsContext);
  if (!api) throw new Error("useProjects must be used inside <ProjectsProvider>");
  return api;
}

/** What a folder is called by default: its last segment (the whole path for a root, which has none). */
export function folderName(path: string): string {
  return path.split(/[\\/]+/).filter(Boolean).pop() ?? path;
}

interface Snapshot {
  insights: ProjectInsightsDto | null;
  error: ErrorDto | null;
}

/**
 * Holds what the Core says about the chosen project. A look reads the folder and runs Git, and the Core announces no
 * event for it, so nothing is read until the Projects screen asks (opening it, a change of project, Look again, a
 * decision). The projects themselves are those of the Agents state, which `createProject` and `removeProject` keep
 * current. Looks never overlap; one requested meanwhile coalesces into a single further look, of the project chosen by then.
 */
export function ProjectsProvider({ client, children }: { client: CortexClient; children: ReactNode }) {
  const { state, createProject, removeProject } = useAgents();
  const [chosen, setChosen] = useState<string | null>(null);
  const projects = state.projects;
  const projectId =
    (chosen !== null && projects.some((project) => project.project_id === chosen) ? chosen : null) ??
    projects[0]?.project_id ??
    null;

  const [snapshot, setSnapshot] = useState<Snapshot>({ insights: null, error: null });
  const [problem, setProblem] = useState<ErrorDto | null>(null);
  const [connecting, setConnecting] = useState(false);
  const current = useRef<string | null>(projectId);
  current.current = projectId;
  const reading = useRef<{ again: boolean } | null>(null);
  const [graphs, setGraphs] = useState<CodeGraphDto[]>([]);
  const [graphError, setGraphError] = useState<ErrorDto | null>(null);

  const loadGraphs = useCallback(async () => {
    try {
      setGraphs(await client.listCodeGraphs());
      setGraphError(null);
    } catch (reason) {
      setGraphError(toErrorDto(reason));
    }
  }, [client]);

  // The graphs change in the background (an objective ends, a session closes): the Core announces each change.
  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void loadGraphs();
    client
      .onEvent((event) => {
        if (event.event_type === "graph.status_changed") void loadGraphs();
      })
      .then(
        (cancel) => {
          if (disposed) cancel();
          else unlisten = cancel;
        },
        () => {},
      );
    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [client, loadGraphs]);

  const refreshGraph = useCallback(async () => {
    const asked = current.current;
    if (asked === null) return;
    try {
      const view = await client.refreshCodeGraph(asked);
      setGraphs((held) => [...held.filter((graph) => graph.project_id !== asked), view]);
      setGraphError(null);
    } catch (reason) {
      setGraphError(toErrorDto(reason));
    }
  }, [client]);

  const refresh = useCallback(async () => {
    if (reading.current) {
      reading.current.again = true;
      return;
    }
    const read = { again: false };
    reading.current = read;
    try {
      do {
        read.again = false;
        const asked = current.current;
        if (asked === null) {
          setSnapshot({ insights: null, error: null });
          continue;
        }
        try {
          setSnapshot({ insights: await client.inspectProject(asked), error: null });
        } catch (reason) {
          setSnapshot((held) => ({ ...held, error: toErrorDto(reason) }));
        }
      } while (read.again);
    } finally {
      reading.current = null;
    }
  }, [client]);

  const select = useCallback((id: string) => {
    setChosen(id);
    // What failed for the project left says nothing about the one chosen.
    setSnapshot((held) => (held.error ? { ...held, error: null } : held));
  }, []);

  const connect = useCallback(async () => {
    setProblem(null);
    setConnecting(true);
    try {
      const root = await client.pickProjectFolder();
      if (root === null) return;
      const project = await createProject({ name: folderName(root), root_path: root });
      // The screen looks at it: the chosen project changed.
      setChosen(project.project_id);
    } catch (reason) {
      setProblem(toErrorDto(reason));
    } finally {
      setConnecting(false);
    }
  }, [client, createProject]);

  const setInstruction = useCallback(
    async (instruction: InstructionDto, include: boolean) => {
      const asked = current.current;
      if (asked === null) return;
      setProblem(null);
      try {
        await client.setProjectInstruction(asked, instruction.path, include, instruction.fingerprint);
      } catch (reason) {
        setProblem(toErrorDto(reason));
      } finally {
        void refresh();
      }
    },
    [client, refresh],
  );

  const remove = useCallback(async () => {
    const asked = current.current;
    if (asked === null) return;
    setProblem(null);
    try {
      await removeProject(asked);
    } catch (reason) {
      setProblem(toErrorDto(reason));
      // Its agents may have changed (`project.in_use`). After a removal the screen looks at the next project by itself.
      void refresh();
    }
  }, [removeProject, refresh]);

  const api = useMemo<ProjectsApi>(
    () => ({
      projectId,
      insights: snapshot.insights?.project.project_id === projectId ? snapshot.insights : null,
      error: snapshot.error,
      problem,
      connecting,
      select,
      refresh,
      connect,
      setInstruction,
      remove,
      dismissProblem: () => setProblem(null),
      inspect: (id: string) => client.inspectProject(id),
      codeGraph: graphs.find((graph) => graph.project_id === projectId) ?? null,
      graphError,
      refreshGraph,
    }),
    [
      client,
      projectId,
      snapshot,
      problem,
      connecting,
      select,
      refresh,
      connect,
      setInstruction,
      remove,
      graphs,
      graphError,
      refreshGraph,
    ],
  );

  return <ProjectsContext.Provider value={api}>{children}</ProjectsContext.Provider>;
}
