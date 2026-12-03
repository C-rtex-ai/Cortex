import { useCallback, useEffect, useRef, useState } from "react";

import type { CoreStatusDto } from "../api/types";
import { useFeedbackSession } from "../feedback/FeedbackSession";
import {
  AREAS,
  HOME,
  PAGE_LABELS,
  ROUTE_KEY,
  areaOf,
  pageOf,
  parseRoute,
  storedRoute,
  type PageId,
  type Screen,
} from "../navigation";
import type { FixId } from "../plainError";
import { shouldAutoOpen, type GuideActionKind } from "../onboarding/model";
import { useAgents } from "../state/AgentsProvider";
import { useBehaviours } from "../state/BehavioursProvider";
import { ErrorFixesContext } from "../state/ErrorFixes";
import { useEvents } from "../state/EventsProvider";
import { useHooks } from "../state/HooksProvider";
import { useMcp } from "../state/McpProvider";
import { useOnboarding } from "../state/OnboardingProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { useProjects } from "../state/ProjectsProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useSkills } from "../state/SkillsProvider";
import { useTasks } from "../state/TasksProvider";
import { useWorkspace } from "../state/WorkspaceProvider";
import { approvableTasks } from "../taskView";
import { RestoreSnapshotDialog } from "./RestoreSnapshotDialog";
import { YoloBanner } from "./YoloBanner";
import { AddAgentDialog } from "./AddAgentDialog";
import { NewTaskDialog } from "./NewTaskDialog";
import { ApprovalsView } from "./ApprovalsView";
import { EventsView } from "./EventsView";
import { AgentGrid } from "./AgentGrid";
import { BehavioursView } from "./BehavioursView";
import { BrowserView } from "./BrowserView";
import { PonytailView } from "./PonytailView";
import { Button } from "./Button";
import { FeedbackStack } from "./FeedbackStack";
import { GettingStarted } from "./GettingStarted";
import { Header } from "./Header";
import { HooksView } from "./HooksView";
import { McpView } from "./McpView";
import { Notices } from "./Notices";
import { ProcessTable } from "./ProcessTable";
import { ProjectsView } from "./ProjectsView";
import { APPS, AppsView } from "./AppsView";
import { RuntimesView } from "./RuntimesView";
import { SearchBar } from "./SearchBar";
import { SettingsView, type SettingsPage } from "./SettingsView";
import { Sidebar } from "./Sidebar";
import { SkillsView } from "./SkillsView";
import { SwitchWorkspaceDialog } from "./SwitchWorkspaceDialog";
import { TaskTable } from "./TaskTable";
import { ChatsView } from "./ChatsView";
import { CliTour } from "./CliTour";
import { Tour } from "./Tour";
import { UsageView } from "./UsageView";
import { recall, remember } from "../windowMemory";
import styles from "./Shell.module.css";

/** The pages drawn by `SettingsView`, each with its own sections. */
const SETTINGS_PAGES: Partial<Record<PageId, SettingsPage>> = {
  "control/permissions": "permissions",
  "settings/general": "general",
  "settings/models": "models",
  "settings/account": "account",
};

/** Whether the sidebar is collapsed, kept across starts. */
const SIDEBAR_KEY = "cortex.sidebar";

function count(total: number | null, singular: string, plural: string): string {
  return total === null ? "—" : `${total} ${total === 1 ? singular : plural}`;
}

/** The zones: the sidebar with every page, and the page picked in it. */
export function Shell({ core, accountName }: { core: CoreStatusDto; accountName?: string | null }) {
  const { state } = useAgents();
  const { processes, refresh } = useProcesses();
  const mcp = useMcp();
  const tasks = useTasks();
  const skills = useSkills();
  const hooks = useHooks();
  const events = useEvents();
  const behaviours = useBehaviours();
  const projects = useProjects();
  const runtimeSetup = useRuntimeSetup();
  const onboarding = useOnboarding();
  const { approvals, yolo } = useSettings();
  // What waits for the person in Control › Approvals: tool permissions and task verifications (ADR 0044, section 5).
  const pendingApprovals =
    (approvals?.filter((approval) => approval.state === "pending").length ?? 0) +
    approvableTasks(tasks.objectives).length;
  // The page on screen. A reload of the window comes back to it; a value it cannot read opens the Agents.
  const [initialPage] = useState<PageId>(() => parseRoute(recall(ROUTE_KEY)) ?? HOME);
  const [page, setPage] = useState<PageId>(initialPage);
  // The sidebar shows only its icons: a preference, kept across starts.
  const [sidebarCollapsed, setSidebarCollapsed] = useState(() => recall(SIDEBAR_KEY, true) === "collapsed");
  useEffect(() => remember(SIDEBAR_KEY, sidebarCollapsed ? "collapsed" : null, true), [sidebarCollapsed]);
  // The page was opened from the navigation: its title takes the focus.
  const focusTitle = useRef(false);
  const main = useRef<HTMLElement>(null);
  // The first-run setup of the agent CLIs, until it is skipped or continued from.
  const [firstRun, setFirstRun] = useState(false);
  // The getting-started guide, open over the screens until it is closed or the sidebar goes somewhere else.
  const [guideOpen, setGuideOpen] = useState(false);
  // The tour over the whole window, and the screen it left off at: a person who went to do a step comes back to it.
  const [tourOpen, setTourOpen] = useState(false);
  const [tourAt, setTourAt] = useState(0);
  // The tour was taken past its first screen and not finished or skipped: a person who left it to do a step comes back to it.
  const tourInProgress = tourAt > 0 && onboarding.onboarding?.parts.guide === "open";
  // The guided tour of the app (`Tour`), opened from the guide or Settings, with the step it opens on.
  const [guidedOpen, setGuidedOpen] = useState(false);
  /** Leaving the CLI tour (closed, finished or skipped) leads into the guided tour while its questions are open. */
  // The guide was opened by hand: the guided tour follows it even once its questions were answered.
  const [guidedNext, setGuidedNext] = useState(false);
  /** What follows the guide: the guided tour, while it is still to do or when the guide was opened by hand. */
  const followGuide = () => {
    if (guidedNext || onboarding.onboarding?.parts.interview === "open") setGuidedOpen(true);
    setGuidedNext(false);
  };
  const closeGuide = () => {
    setGuideOpen(false);
    followGuide();
  };
  /** The one way in from Settings: the CLI tour over the guide, then the guided tour once the guide is closed. */
  const openTours = () => {
    setGuidedNext(true);
    setTourOpen(true);
  };
  const startup = useRef(true);
  const [query, setQuery] = useState("");
  // `true`, or the runtime the guided tour chose for the New agent dialog.
  const [adding, setAdding] = useState<boolean | string>(false);
  const closeDialog = useCallback(() => setAdding(false), []);
  // The New task dialog of the Tasks screen.
  const [creatingTask, setCreatingTask] = useState(false);
  const closeTaskDialog = useCallback(() => setCreatingTask(false), []);
  // A switch that did not reach its target reopens the dialog with why, once the views reloaded.
  const workspace = useWorkspace();
  const [switchingWorkspace, setSwitchingWorkspace] = useState(() => workspace.failure !== null);
  const closeSwitchDialog = useCallback(() => setSwitchingWorkspace(false), []);
  const [restoringSnapshot, setRestoringSnapshot] = useState(false);
  const closeSnapshotDialog = useCallback(() => setRestoringSnapshot(false), []);

  // Each page filters its own list, so a filter does not follow the user to the other one. An old screen id still
  // works: it names the page that holds that screen now.
  const navigate = (next: PageId | Screen) => {
    const target = pageOf(next);
    setGuideOpen(false);
    if (target === page) return;
    setPage(target);
    setQuery("");
  };
  /** A page opened from the navigation or the account menu: the focus moves to its title. */
  const openPage = (next: PageId) => {
    // The page already on screen does not change: its title takes the focus now, or the flag would wait for a later change.
    if (next === page && !guideOpen) {
      main.current?.querySelector("h1")?.focus();
      return;
    }
    focusTitle.current = true;
    navigate(next);
  };

  useEffect(() => {
    remember(ROUTE_KEY, storedRoute(page));
  }, [page]);

  useEffect(() => {
    if (!focusTitle.current) return;
    focusTitle.current = false;
    main.current?.querySelector("h1")?.focus();
  }, [page, guideOpen]);

  // The first answers about the guide and the CLIs decide what the app opens on: the guide, or the setup of the CLIs,
  // or the Agents. A guide that could not be read does not hold the app back: it falls through to what came before it.
  useEffect(() => {
    if (!startup.current || !runtimeSetup.started || !onboarding.loaded) return;
    startup.current = false;
    const neverSetUp = runtimeSetup.setup?.first_run === true;
    // The guide sends the person to Runtimes itself, so that screen does not also open on its own.
    if (onboarding.onboarding && shouldAutoOpen(onboarding.onboarding, neverSetUp)) {
      setGuideOpen(true);
      // The tour comes first while it is still to do; the guide waits under it for when it is closed.
      setTourOpen(onboarding.onboarding.parts.guide === "open");
      return;
    }
    if (neverSetUp) {
      setFirstRun(true);
      // Wins over the page the window remembered, not over a page the person opened while the app was loading.
      setPage((current) => (current === initialPage ? "settings/runtimes" : current));
    }
  }, [runtimeSetup.started, runtimeSetup.setup, onboarding.loaded, onboarding.onboarding]);

  /** What the guide's steps do: the same screens and dialogs the sidebar and the buttons reach. */
  const guideAction = (kind: GuideActionKind) => {
    setGuideOpen(false);
    setQuery("");
    if (kind === "open-runtimes") {
      // While the CLIs were never set up, Runtimes offers the same first-run choice as at start.
      setFirstRun(runtimeSetup.setup?.first_run === true);
      setPage("settings/runtimes");
      return;
    }
    if (kind === "new-agent") {
      setPage(HOME);
      setAdding(true);
      return;
    }
    setPage("chats/main");
  };

  const endFirstRun = () => {
    setFirstRun(false);
    navigate("agents");
  };

  const { openFeedback } = useFeedbackSession();

  /** The one-click fixes an error notice offers: they take the person to the screen that solves it. */
  const runFix = (fix: FixId) =>
    navigate(fix === "open-runtimes" ? "runtimes" : fix === "open-mcp" ? "mcp" : "processes");

  const area = AREAS.find((spec) => spec.id === areaOf(page))!;
  // Where the page is, beside its title. A group of one page would only say its name twice.
  const crumb = area.pages.length > 1 ? area.label : undefined;
  const settingsPage = SETTINGS_PAGES[page];

  return (
    <ErrorFixesContext.Provider value={runFix}>
      <div className={`${styles.shell} ${yolo ? styles.withBanner : ""}`}>
        <YoloBanner />
        <Sidebar
          onSendFeedback={openFeedback}
          core={core}
          page={page}
          onNavigate={openPage}
          pendingAuthorizations={mcp.pending?.length ?? 0}
          pendingApprovals={pendingApprovals}
          onSwitchWorkspace={() => setSwitchingWorkspace(true)}
          onRestoreSnapshot={() => setRestoringSnapshot(true)}
          accountName={accountName}
          collapsed={sidebarCollapsed}
          onToggleCollapsed={() => setSidebarCollapsed((held) => !held)}
        />
        <main className={styles.main} ref={main}>
          {guideOpen ? (
            <>
              <Header title="Getting started" count="">
                {null}
              </Header>
              <GettingStarted
                onClose={closeGuide}
                onTour={() => setTourOpen(true)}
                onOpenSettings={() => navigate("settings/account")}
                onTaskAction={(kind) => {
                  navigate("tasks");
                  setCreatingTask(kind === "new-task");
                }}
              />
            </>
          ) : page === "workspace/agents" ? (
            <>
              <Header
                group={crumb}
                title="Agents"
                count={count(state.loaded ? state.agents.length : null, "agent", "agents")}
              >
                {tourInProgress || (onboarding.onboarding?.started && !onboarding.onboarding.finished) ? (
                  <Button
                    onClick={() => {
                      setGuideOpen(true);
                      if (tourInProgress) setTourOpen(true);
                    }}
                  >
                    Resume guide
                  </Button>
                ) : null}
                <Button
                  variant="primary"
                  data-tour="new-agent"
                  onClick={() => setAdding(true)}
                  disabled={!state.loaded}
                  title={state.loaded ? undefined : "Waiting for the agents and projects from the Core"}
                >
                  New agent
                </Button>
              </Header>
              <SearchBar
                value={query}
                onChange={setQuery}
                label="Search agents"
                placeholder="Search agents by name, ID or runtime"
                overallProgress
              />
              <AgentGrid query={query} onAdd={() => setAdding(true)} />
            </>
          ) : page === "workspace/tasks" ? (
            <>
              <Header
                group={crumb}
                title="Tasks"
                count={count(
                  tasks.objectives === null
                    ? null
                    : tasks.objectives.reduce((total, objective) => total + objective.tasks.length, 0),
                  "task",
                  "tasks",
                )}
              >
                <Button onClick={() => void tasks.refresh()}>
                  Refresh
                </Button>
                <Button variant="primary" onClick={() => setCreatingTask(true)}>
                  New task
                </Button>
              </Header>
              <TaskTable />
            </>
          ) : page === "workspace/usage" ? (
            <>
              <Header group={crumb} title="CLI usage" count="">
                {null}
              </Header>
              <UsageView client={mcp.client} />
            </>
          ) : page === "chats/main" ? (
            <>
              <Header group={crumb} title="Chats" count={count(state.loaded ? state.agents.length : null, "agent", "agents")}>
                {null}
              </Header>
              <ChatsView onOpenTasks={() => navigate("tasks")} />
            </>
          ) : page === "control/approvals" ? (
            <>
              <Header
                group={crumb}
                title="Approvals"
                count={approvals === null ? "—" : `${pendingApprovals} waiting`}
              >
                {null}
              </Header>
              <ApprovalsView />
            </>
          ) : settingsPage ? (
            <>
              <Header group={crumb} title={PAGE_LABELS[page]} count="">
                {null}
              </Header>
              <SettingsView
                core={core}
                page={settingsPage}
                onOpenGuide={() => {
                  setGuideOpen(true);
                  openTours();
                }}
                onOpenPermissions={() => openPage("control/permissions")}
              />
            </>
          ) : page === "activity/processes" ? (
            <>
              <Header
                group={crumb}
                title="Processes"
                count={count(processes === null ? null : processes.length, "process", "processes")}
              >
                <Button onClick={() => void refresh()}>
                  Refresh
                </Button>
              </Header>
              <SearchBar
                value={query}
                onChange={setQuery}
                label="Search processes"
                placeholder="Search processes by PID, command or owner"
              />
              <ProcessTable query={query} />
            </>
          ) : page === "activity/events" ? (
            <>
              <Header
                group={crumb}
                title="Events"
                count={count(events.events.length, "event", "events")}
              >
                <Button onClick={events.clear} disabled={events.events.length === 0}>
                  Clear
                </Button>
              </Header>
              <EventsView />
            </>
          ) : page === "settings/runtimes" ? (
            <>
              <Header
                group={crumb}
                title="Runtimes"
                count={count(runtimeSetup.setup ? runtimeSetup.setup.runtimes.length : null, "CLI", "CLIs")}
              >
                <Button
                  onClick={() => void runtimeSetup.check()}
                  disabled={runtimeSetup.installing || runtimeSetup.checking || runtimeSetup.pending !== null}
                  title={runtimeSetup.installing ? "Waiting for the install to end" : undefined}
                >
                  Check again
                </Button>
              </Header>
              <RuntimesView firstRun={firstRun} onFirstRunDone={endFirstRun} />
            </>
          ) : page === "settings/apps" ? (
            <>
              <Header group={crumb} title="Apps" count={count(APPS.length, "app", "apps")}>
                {null}
              </Header>
              <AppsView />
            </>
          ) : page === "extensions/skills" ? (
            <>
              <Header
                group={crumb}
                title="Skills"
                count={count(skills.skills ? skills.skills.skills.length : null, "skill", "skills")}
              >
                <Button onClick={() => void skills.refresh()}>
                  Rescan
                </Button>
              </Header>
              <SkillsView dataDir={core.data_dir_display} />
            </>
          ) : page === "extensions/hooks" ? (
            <>
              <Header
                group={crumb}
                title="Hooks"
                count={count(hooks.hooks ? hooks.hooks.hooks.length : null, "hook", "hooks")}
              >
                <Button onClick={() => void hooks.refresh()}>
                  Refresh
                </Button>
              </Header>
              <HooksView dataDir={core.data_dir_display} />
            </>
          ) : page === "extensions/behaviours" ? (
            <>
              <Header
                group={crumb}
                title="Behaviours"
                count={count(
                  behaviours.behaviours ? behaviours.behaviours.behaviors.length : null,
                  "behaviour",
                  "behaviours",
                )}
              >
                {/* No Refresh: the file is read at start-up and the Core announces no change, so a re-read shows the same. */}
                {null}
              </Header>
              <BehavioursView dataDir={core.data_dir_display} />
            </>
          ) : page === "extensions/ponytail" ? (
            <>
              <Header group={crumb} title="Ponytail" count="">
                {null}
              </Header>
              <PonytailView client={mcp.client} />
            </>
          ) : page === "extensions/browser" ? (
            <>
              <Header group={crumb} title="Browser" count="">
                {null}
              </Header>
              <BrowserView client={mcp.client} />
            </>
          ) : page === "workspace/projects" ? (
            <>
              <Header
                group={crumb}
                title="Projects"
                count={count(state.loaded ? state.projects.length : null, "project", "projects")}
              >
                <Button onClick={() => void projects.refresh()} disabled={projects.projectId === null}>
                  Look again
                </Button>
                <Button
                  variant="primary"
                  onClick={() => void projects.connect()}
                  disabled={!state.loaded || projects.connecting}
                  title={state.loaded ? undefined : "Waiting for the projects from the Core"}
                >
                  Connect folder…
                </Button>
              </Header>
              <ProjectsView />
            </>
          ) : (
            <>
              <Header
                group={crumb}
                title="MCP"
                count={
                  mcp.pending && mcp.clients
                    ? `${mcp.pending.length} pending · ${mcp.clients.length} ${mcp.clients.length === 1 ? "client" : "clients"}`
                    : "—"
                }
              >
                <Button onClick={() => void mcp.refresh()}>
                  Refresh
                </Button>
              </Header>
              <McpView mcp={core.mcp} notice={core.mcp_notice ?? null} />
            </>
          )}
        </main>
        {tourOpen ? (
          <CliTour
            at={tourAt}
            onAt={setTourAt}
            onClose={() => setTourOpen(false)}
            onAction={(kind) => {
              setTourOpen(false);
              guideAction(kind);
              // Chats is the end of the first steps: the guided tour takes over from there.
              if (kind === "open-chats") followGuide();
            }}
          />
        ) : null}
        {guidedOpen && !tourOpen ? (
          <Tour
            onNavigate={navigate}
            onClose={() => setGuidedOpen(false)}
            onCreateAgent={(runtimeId) => {
              setGuidedOpen(false);
              setAdding(runtimeId);
            }}
          />
        ) : null}
        {creatingTask ? <NewTaskDialog onClose={closeTaskDialog} /> : null}
        {adding ? (
          <AddAgentDialog onClose={closeDialog} initialRuntimeId={typeof adding === "string" ? adding : undefined} />
        ) : null}
        {switchingWorkspace ? <SwitchWorkspaceDialog onClose={closeSwitchDialog} /> : null}
        {restoringSnapshot ? <RestoreSnapshotDialog onClose={closeSnapshotDialog} /> : null}
        <FeedbackStack />
        <Notices onReviewApprovals={() => navigate("approvals")} />
      </div>
    </ErrorFixesContext.Provider>
  );
}
