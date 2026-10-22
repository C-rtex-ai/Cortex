# crates/cortex-infrastructure/src/runtimes.rs

- StaticRuntimeRegistry · struct · L12-L14 — pub struct StaticRuntimeRegistry
- new · function · L17-L24 — pub fn new(runtimes: impl IntoIterator<Item = Arc<dyn AgentRuntime>>) -> Self
- runtime · function · L28-L30 — fn runtime(&self, runtime_id: &RuntimeId) -> Option<Arc<dyn AgentRuntime>>
- runtimes · function · L32-L36 — fn runtimes(&self) -> Vec<Arc<dyn AgentRuntime>>
- tests · module · L40-L73 — mod tests
- runtime · function · L46-L48 — fn runtime(raw: &str) -> RuntimeId
- resolves_only_the_given_runtimes · function · L51-L67 — fn resolves_only_the_given_runtimes()
- the_default_registry_has_no_runtimes · function · L70-L72 — fn the_default_registry_has_no_runtimes()
