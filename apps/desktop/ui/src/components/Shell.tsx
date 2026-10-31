import { useCallback, useEffect, useRef, useState } from "react";

import type { CoreStatusDto } from "../api/types";
import type { FixId } from "../plainError";
import { PANEL_TAB_KEY, recall, remember } from "../windowMemory";
import { useAgents } from "../state/AgentsProvider";
import { useBehaviours } from "../state/BehavioursProvider";
import { ErrorFixesContext } from "../state/ErrorFixes";
import { useHooks } from "../state/HooksProvider";
import { useMcp } from "../state/McpProvider";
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
import styles from "./Shell.module.css";

/** The screen each one-click fix of an error notice opens. */
const FIX_SCREEN: Record<FixId, Screen> = {
  "open-runtimes": "runtimes",
  "open-processes": "processes",
  "open-mcp": "mcp",
};

function count(total: number | null, singular: string, plural: string): string {
  return total === null ? "—" : `${total} ${total === 1 ? singular : plural}`;
}

/** The three zones: sidebar, the screen picked in it, and the right panel (Orchestrator or the Agent console). */
export function Shell({ core }: { core: CoreStatusDto }) {
  const { state } = useAgents();
  const { processes, refresh } = useProcesses();
  const mcp = useMcp();
  const tasks = useTasks();
  const skills = useSkills();
  const hooks = useHooks();
  const behaviours = useBehaviours();
  const runtimeSetup = useRuntimeSetup();
  const { approvals } = useSettings();
  const pendingApprovals = approvals?.filter((approval) => approval.state === "pending").length ?? 0;
  const [screen, setScreen] = useState<Screen>("agents");
  // The first-run setup of the agent CLIs, until it is skipped or continued from.
  const [firstRun, setFirstRun] = useState(false);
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
    if (next === screen) return;
    setScreen(next);
    setQuery("");
  };
  const togglePanel = () => setPanelOpen((open) => !open);

  // The first answer about the CLIs decides whether the app opens on their setup; without one it opens on the Agents.
  useEffect(() => {
    if (!startup.current || !runtimeSetup.started) return;
    startup.current = false;
    if (runtimeSetup.setup?.first_run) {
      setFirstRun(true);
      setScreen((current) => (current === "agents" ? "runtimes" : current));
    }
  }, [runtimeSetup.started, runtimeSetup.setup]);

  const endFirstRun = () => {
    setFirstRun(false);
    navigate("agents");
  };

  /** The one-click fixes an error notice offers: they take the person to the screen that solves it. */
  const runFix = (fix: FixId) => navigate(FIX_SCREEN[fix]);

  return (
    <ErrorFixesContext.Provider value={runFix}>
      <div className={styles.shell}>
        <Sidebar
          core={core}
          screen={screen}
          onNavigate={navigate}
          pendingAuthorizations={mcp.pending?.length ?? 0}
          pendingApprovals={pendingApprovals}
          onSwitchWorkspace={() => setSwitchingWorkspace(true)}
        />
        {isConfigScreen(screen) ? (
          <SettingsNav screen={screen} onNavigate={navigate} pendingAuthorizations={mcp.pending?.length ?? 0} />
        ) : null}
        <main className={styles.main}>
          {screen === "agents" ? (
            <>
              <Header
                title="Agents"
                count={count(state.loaded ? state.agents.length : null, "agent", "agents")}
                panelName={tab}
                panelOpen={panelOpen}
                onTogglePanel={togglePanel}
              >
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
              <SettingsView core={core} />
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
        {adding ? <AddAgentDialog onClose={closeDialog} /> : null}
        {switchingWorkspace ? <SwitchWorkspaceDialog onClose={closeSwitchDialog} /> : null}
        <Notices onReviewApprovals={() => navigate("approvals")} />
      </div>
    </ErrorFixesContext.Provider>
  );
}
