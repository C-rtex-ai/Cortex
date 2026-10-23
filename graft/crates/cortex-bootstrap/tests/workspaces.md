# crates/cortex-bootstrap/tests/workspaces.rs

- RUNTIME · constant · L21-L21 — const RUNTIME: &str = "test-runtime";
- Setup · struct · L23-L27 — struct Setup
- new · function · L30-L38 — fn new() -> Self
- workspace · function · L42-L51 — fn workspace(&self, name: &str) -> PathBuf
- runtimes · function · L53-L58 — fn runtimes(
- boot · function · L60-L68 — fn boot(&self, data_dir: &Path) -> RunningCore
- switch · function · L70-L77 — fn switch(&self, current: &RunningCore, target: &Path) -> WorkspaceSwitch
- running_agent · function · L80-L95 — fn running_agent(&self, core: &RunningCore) -> Agent
- switched · function · L98-L103 — fn switched(outcome: WorkspaceSwitch) -> RunningCore
- logged · function · L105-L112 — fn logged(data_dir: &Path, event: &str) -> Vec<Value>
- each_workspace_keeps_its_own_agents_and_the_switch_stops_and_frees_the_one_it_leaves · function · L115-L148 — fn each_workspace_keeps_its_own_agents_and_the_switch_stops_and_frees_the_one_it_leaves()
- a_refused_target_leaves_the_current_core_and_its_agents_running · function · L151-L177 — fn a_refused_target_leaves_the_current_core_and_its_agents_running()
- a_target_that_cannot_start_brings_the_previous_workspace_back · function · L180-L209 — fn a_target_that_cannot_start_brings_the_previous_workspace_back()
- when_neither_workspace_starts_no_core_runs_and_no_directory_stays_locked · function · L212-L239 — fn when_neither_workspace_starts_no_core_runs_and_no_directory_stays_locked()
- correlation_id · function · L241-L249 — fn correlation_id() -> cortex_domain::ids::CorrelationId
- FixedId · struct · L242-L242 — struct FixedId;
- new_id · function · L244-L246 — fn new_id(&self) -> String
