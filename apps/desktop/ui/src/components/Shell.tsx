import { useCallback, useEffect, useRef, useState } from "react";

import type { CoreStatusDto } from "../api/types";
import { useFeedbackSession } from "../feedback/FeedbackSession";
import type { FixId } from "../plainError";
import { PANEL_TAB_KEY, recall, remember } from "../windowMemory";
import { shouldAutoOpen, type GuideActionKind } from "../onboarding/model";
import { useAgents } from "../state/AgentsProvider";
import { useBehaviours } from "../state/BehavioursProvider";
import { ErrorFixesContext } from "../state/ErrorFixes";
import { useHooks } from "../state/HooksProvider";
import { useMcp } from "../state/McpProvider";
import { useOnboarding } from "../state/OnboardingProvider";
import { useProcesses } from "../state/ProcessesProvider";
import { useRuntimeSetup } from "../state/RuntimeSetupProvider";
import { useSettings } from "../state/SettingsProvider";
import { useSkills } from "../state/SkillsProvider";
import { useTasks } from "../state/TasksProvider";
import { useWorkspace } from "../state/WorkspaceProvider";
import { AddAgentDialog } from "./AddAgentDialog";
import { ApprovalsView } from "./ApprovalsView";
import { AgentGrid } from "./AgentGrid";
import { BehavioursView } from "./BehavioursView";
import { Button } from "./Button";
import { FeedbackStack } from "./FeedbackStack";
import { GettingStarted } from "./GettingStarted";
import { Header } from "./Header";
import { HooksView } from "./HooksView";
import { McpView } from "./McpView";
import { Notices } from "./Notices";
import { ProcessTable } from "./ProcessTable";
import { RuntimesView } from "./RuntimesView";
import { SearchBar } from "./SearchBar";
import { SettingsNav } from "./SettingsNav";
import { SettingsView } from "./SettingsView";
import { Sidebar, isConfigScreen, type Screen } from "./Sidebar";
import { SidePanel, type PanelTab } from "./SidePanel";
import { SkillsView } from "./SkillsView";
import { SwitchWorkspaceDialog } from "./SwitchWorkspaceDialog";
import { TaskTable } from "./TaskTable";
import { Tour } from "./Tour";
import styles from "./Shell.module.css";

function count(total: number | null, singular: string, plural: string): string {
  return total === null ? "—" : `${total} ${total === 1 ? singular : plural}`;
}

/** The three zones: sidebar, the screen picked in it, and the right panel (Orchestrator or the Agent console). */
export function Shell({ core, accountName }: { core: CoreStatusDto; accountName?: string | null }) {
  const { state } = useAgents();
  const { processes, refresh } = useProcesses();
  const mcp = useMcp();
  const tasks = useTasks();
  const skills = useSkills();
  const hooks = useHooks();
  const behaviours = useBehaviours();
  const runtimeSetup = useRuntimeSetup();
  const onboarding = useOnboarding();
  const { approvals } = useSettings();
  const pendingApprovals = approvals?.filter((approval) => approval.state === "pending").length ?? 0;
  const [screen, setScreen] = useState<Screen>("agents");
  // The first-run setup of the agent CLIs, until it is skipped or continued from.
  const [firstRun, setFirstRun] = useState(false);
  // The getting-started guide, open over the screens until it is closed or the sidebar goes somewhere else.
  const [guideOpen, setGuideOpen] = useState(false);
  // The tour over the whole window, and the screen it left off at: a person who went to do a step comes back to it.
  const [tourOpen, setTourOpen] = useState(false);
  const [tourAt, setTourAt] = useState(0);
  // The tour was taken past its first screen and not finished or skipped: a person who left it to do a step comes back to it.
  const tourInProgress = tourAt > 0 && onboarding.onboarding?.parts.guide === "open";
  const startup = useRef(true);
  const [query, setQuery] = useState("");
  // Open by default; the tab and the visibility outlive the screen change.
  const [panelOpen, setPanelOpen] = useState(true);
  // A reload of the page keeps the tab (QA-012).
  const [tab, setTab] = useState<PanelTab>(() =>
    recall(PANEL_TAB_KEY) === "console" ? "console" : "orchestrator",
  );
  useEffect(() => remember(PANEL_TAB_KEY, tab), [tab]);
  const [adding, setAdding] = useState(false);
  const closeDialog = useCallback(() => setAdding(false), []);
  // A switch that did not reach its target reopens the dialog with why, once the views reloaded.
  const workspace = useWorkspace();
  const [switchingWorkspace, setSwitchingWorkspace] = useState(() => workspace.failure !== null);
  const closeSwitchDialog = useCallback(() => setSwitchingWorkspace(false), []);

  // Each screen filters its own list, so a filter does not follow the user to the other one.
  const navigate = (next: Screen) => {
    setGuideOpen(false);
    if (next === screen) return;
    setScreen(next);
    setQuery("");
  };
  const togglePanel = () => setPanelOpen((open) => !open);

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
      setScreen((current) => (current === "agents" ? "runtimes" : current));
    }
  }, [runtimeSetup.started, runtimeSetup.setup, onboarding.loaded, onboarding.onboarding]);

  /** What the guide's steps do: the same screens and dialogs the sidebar and the buttons reach. */
  const guideAction = (kind: GuideActionKind) => {
    setGuideOpen(false);
    setQuery("");
    if (kind === "open-runtimes") {
      // While the CLIs were never set up, Runtimes offers the same first-run choice as at start.
      setFirstRun(runtimeSetup.setup?.first_run === true);
      setScreen("runtimes");
      return;
    }
    setScreen("agents");
    if (kind === "new-agent") {
      setAdding(true);
      return;
    }
    setPanelOpen(true);
    setTab(kind === "open-console" ? "console" : "orchestrator");
  };

  const endFirstRun = () => {
    setFirstRun(false);
    navigate("agents");
  };

  const { openFeedback } = useFeedbackSession();

  /** The one-click fixes an error notice offers: they take the person to the screen that solves it. */
  const runFix = (fix: FixId) => navigate(fix === "open-runtimes" ? "runtimes" : "processes");

  return (
    <ErrorFixesContext.Provider value={runFix}>
      <div className={styles.shell}>
        <Sidebar
          onSendFeedback={openFeedback}
          core={core}
          screen={screen}
          onNavigate={navigate}
          pendingAuthorizations={mcp.pending?.length ?? 0}
          pendingApprovals={pendingApprovals}
          onSwitchWorkspace={() => setSwitchingWorkspace(true)}
          accountName={accountName}
        />
        {isConfigScreen(screen) && !guideOpen ? (
          <SettingsNav screen={screen} onNavigate={navigate} pendingAuthorizations={mcp.pending?.length ?? 0} />
        ) : null}
        <main className={styles.main}>
          {guideOpen ? (
            <>
              <Header title="Getting started" count="" panelName={tab} panelOpen={panelOpen} onTogglePanel={togglePanel}>
                {null}
              </Header>
              <GettingStarted onClose={() => setGuideOpen(false)} onTour={() => setTourOpen(true)} />
            </>
          ) : screen === "agents" ? (
            <>
              <Header
                title="Agents"
                count={count(state.loaded ? state.agents.length : null, "agent", "agents")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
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
          ) : screen === "tasks" ? (
            <>
              <Header
                title="Tasks"
                count={count(
                  tasks.objectives === null
                    ? null
                    : tasks.objectives.reduce((total, objective) => total + objective.tasks.length, 0),
                  "task",
                  "tasks",
                )}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                <Button onClick={() => void tasks.refresh()}>
                  Refresh
                </Button>
              </Header>
              <TaskTable />
            </>
          ) : screen === "approvals" ? (
            <>
              <Header
                title="Approvals"
                count={approvals === null ? "—" : `${pendingApprovals} waiting`}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                {null}
              </Header>
              <ApprovalsView />
            </>
          ) : screen === "settings" ? (
            <>
              <Header title="Settings" count="" panelName={tab} panelOpen={panelOpen} onTogglePanel={togglePanel}>
                {null}
              </Header>
              <SettingsView core={core} onOpenGuide={() => {
                  setGuideOpen(true);
                  setTourOpen(true);
                }} />
            </>
          ) : screen === "processes" ? (
            <>
              <Header
                title="Processes"
                count={count(processes === null ? null : processes.length, "process", "processes")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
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
          ) : screen === "runtimes" ? (
            <>
              <Header
                title="Runtimes"
                count={count(runtimeSetup.setup ? runtimeSetup.setup.runtimes.length : null, "CLI", "CLIs")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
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
          ) : screen === "skills" ? (
            <>
              <Header
                title="Skills"
                count={count(skills.skills ? skills.skills.skills.length : null, "skill", "skills")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                <Button onClick={() => void skills.refresh()}>
                  Rescan
                </Button>
              </Header>
              <SkillsView dataDir={core.data_dir_display} />
            </>
          ) : screen === "hooks" ? (
            <>
              <Header
                title="Hooks"
                count={count(hooks.hooks ? hooks.hooks.hooks.length : null, "hook", "hooks")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                <Button onClick={() => void hooks.refresh()}>
                  Refresh
                </Button>
              </Header>
              <HooksView dataDir={core.data_dir_display} />
            </>
          ) : screen === "behaviours" ? (
            <>
              <Header
                title="Behaviours"
                count={count(
                  behaviours.behaviours ? behaviours.behaviours.behaviors.length : null,
                  "behaviour",
                  "behaviours",
                )}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                <Button onClick={() => void behaviours.refresh()}>
                  Refresh
                </Button>
              </Header>
              <BehavioursView dataDir={core.data_dir_display} />
            </>
          ) : (
            <>
              <Header
                title="MCP"
                count={
                  mcp.pending && mcp.clients
                    ? `${mcp.pending.length} pending · ${mcp.clients.length} ${mcp.clients.length === 1 ? "client" : "clients"}`
                    : "—"
                }
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
                <Button onClick={() => void mcp.refresh()}>
                  Refresh
                </Button>
              </Header>
              <McpView mcp={core.mcp} />
            </>
          )}
        </main>
        {panelOpen ? <SidePanel tab={tab} onTabChange={setTab} /> : null}
        {tourOpen ? (
          <Tour
            at={tourAt}
            onAt={setTourAt}
            onClose={() => setTourOpen(false)}
            onAction={(kind) => {
              setTourOpen(false);
              guideAction(kind);
            }}
          />
        ) : null}
        {adding ? <AddAgentDialog onClose={closeDialog} /> : null}
        {switchingWorkspace ? <SwitchWorkspaceDialog onClose={closeSwitchDialog} /> : null}
        <FeedbackStack />
        <Notices onReviewApprovals={() => navigate("approvals")} />
      </div>
    </ErrorFixesContext.Provider>
  );
}
