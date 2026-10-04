use std::collections::HashMap;
use std::sync::Arc;

use cortex_domain::ids::RuntimeId;
use cortex_domain::ports::RuntimeRegistryPort;
use cortex_domain::runtime::AgentRuntime;

/// Runtimes fixed when the Core is composed. The Core registers none of its
/// own: each runtime adapter is added where the Core is wired. A second
/// adapter with the same id replaces the first.
#[derive(Default)]
pub struct StaticRuntimeRegistry {
    runtimes: HashMap<RuntimeId, Arc<dyn AgentRuntime>>,
}

impl StaticRuntimeRegistry {
    pub fn new(runtimes: impl IntoIterator<Item = Arc<dyn AgentRuntime>>) -> Self {
        Self {
            runtimes: runtimes
                .into_iter()
                .map(|runtime| (runtime.runtime_id().clone(), runtime))
                .collect(),
        }
    }
}

impl RuntimeRegistryPort for StaticRuntimeRegistry {
    fn runtime(&self, runtime_id: &RuntimeId) -> Option<Arc<dyn AgentRuntime>> {
        self.runtimes.get(runtime_id).cloned()
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::ids::CorrelationId;
    use cortex_domain::testing::{FakeRuntime, SequentialIds};

    use super::*;

    fn runtime(raw: &str) -> RuntimeId {
        RuntimeId::parse(raw, &CorrelationId::generate(&SequentialIds::new("corr"))).unwrap()
    }

    #[test]
    fn resolves_only_the_given_runtimes() {
        let registry = StaticRuntimeRegistry::new([
            Arc::new(FakeRuntime::new("claude-code")) as Arc<dyn AgentRuntime>,
            Arc::new(FakeRuntime::new("test-runtime")),
        ]);

        assert!(registry.is_registered(&runtime("claude-code")));
        let resolved = registry.runtime(&runtime("test-runtime")).unwrap();
        assert_eq!(resolved.runtime_id(), &runtime("test-runtime"));
        assert!(registry.runtime(&runtime("codex")).is_none());
    }

    #[test]
    fn the_default_registry_has_no_runtimes() {
        assert!(!StaticRuntimeRegistry::default().is_registered(&runtime("claude-code")));
    }
}
