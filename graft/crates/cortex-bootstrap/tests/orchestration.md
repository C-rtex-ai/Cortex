# crates/cortex-bootstrap/tests/orchestration.rs

- common · module · L5-L5 — mod common;
- RUNTIME · constant · L23-L23 — const RUNTIME: &str = "turn-runtime";
- PATIENCE · constant · L25-L25 — const PATIENCE: Duration = Duration::from_secs(20);
- Setup · struct · L27-L29 — struct Setup
- new · function · L32-L36 — fn new() -> Self
- data_dir · function · L40-L53 — fn data_dir(&self) -> PathBuf
- project_dir · function · L55-L59 — fn project_dir(&self) -> PathBuf
- boot · function · L61-L70 — fn boot(&self, fake: &Arc<FakeRuntime>) -> RunningCore
- logged · function · L72-L79 — fn logged(&self, event: &str) -> Vec<Value>
- agent · function · L82-L92 — fn agent(core: &RunningCore, project: &Project, name: &str) -> Agent
- task · function · L94-L106 — fn task(key: &str, depends_on: &[&str], agent: &AgentId) -> CreateTaskRequest
- wait_for · function · L108-L121 — fn wait_for(core: &RunningCore, id: &TaskId, done: impl Fn(&TaskView) -> bool) -> TaskView
- wait_agent · function · L123-L132 — fn wait_agent(core: &RunningCore, id: &AgentId, state: AgentState)
- wait_status · function · L134-L136 — fn wait_status(core: &RunningCore, id: &TaskId, status: TaskState) -> TaskView
- an_objective_of_three_tasks_runs_on_two_agents_with_a_retry_and_a_cancellation · function · L142-L238 — fn an_objective_of_three_tasks_runs_on_two_agents_with_a_retry_and_a_cancellation()
- a_restart_requeues_a_running_task_without_duplicating_its_attempt · function · L244-L295 — fn a_restart_requeues_a_running_task_without_duplicating_its_attempt()
- objectives_written_before_executions_existed_load_with_the_same_state_after_a_boot · function · L302-L396 — fn objectives_written_before_executions_existed_load_with_the_same_state_after_a_boot()
- a_shutdown_during_an_attempt_leaves_the_task_ready_for_the_next_run · function · L401-L436 — fn a_shutdown_during_an_attempt_leaves_the_task_ready_for_the_next_run()
