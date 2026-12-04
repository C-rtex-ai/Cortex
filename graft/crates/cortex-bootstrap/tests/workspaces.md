# crates/cortex-bootstrap/tests/workspaces.rs

- RUNTIME · constant · L21-L21 — const RUNTIME: &str = "test-runtime";
- Setup · struct · L23-L27 — struct Setup
- new · function · L30-L38 — fn new() -> Self
- workspace · function · L42-L51 — fn workspace(&self, name: &str) -> PathBuf
- runtimes · function · L53-L58 — fn runtimes(
- boot · function · L60-L68 — fn boot(&self, data_dir: &Path) -> RunningCore
- switch · function · L70-L77 — fn switch(&self, current: &RunningCore, target: &Path) -> WorkspaceSwitch
- running_agent · function · L80-L96 — fn running_agent(&self, core: &RunningCore) -> Agent
- switched · function · L99-L104 — fn switched(outcome: WorkspaceSwitch) -> RunningCore
- logged · function · L106-L113 — fn logged(data_dir: &Path, event: &str) -> Vec<Value>
- each_workspace_keeps_its_own_agents_and_the_switch_stops_and_frees_the_one_it_leaves · function · L116-L150 — fn each_workspace_keeps_its_own_agents_and_the_switch_stops_and_frees_the_one_it_leaves()
- a_refused_target_leaves_the_current_core_and_its_agents_running · function · L153-L179 — fn a_refused_target_leaves_the_current_core_and_its_agents_running()
- a_target_that_cannot_start_brings_the_previous_workspace_back · function · L182-L211 — fn a_target_that_cannot_start_brings_the_previous_workspace_back()
- when_neither_workspace_starts_no_core_runs_and_no_directory_stays_locked · function · L214-L245 — fn when_neither_workspace_starts_no_core_runs_and_no_directory_stays_locked()
- correlation_id · function · L247-L255 — fn correlation_id() -> cortex_domain::ids::CorrelationId
- FixedId · struct · L248-L248 — struct FixedId;
- new_id · function · L250-L252 — fn new_id(&self) -> String
