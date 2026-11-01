# crates/cortex-application/src/context.rs

- Origin · enum · L15-L20 — pub enum Origin
- as_str · function · L23-L29 — pub fn as_str(self) -> &'static str
- Caller · enum · L34-L48 — pub enum Caller
- kind · function · L51-L57 — pub fn kind(&self) -> CallerKind
- describe · function · L61-L70 — pub(crate) fn describe(&self) -> String
- CallContext · struct · L77-L86 — pub struct CallContext
- DESKTOP · constant · L90-L94 — pub(crate) const DESKTOP: Self = Self
- new · function · L96-L102 — pub(crate) fn new(origin: Origin, caller: Caller) -> Self
- with_agent_role · function · L105-L108 — pub(crate) fn with_agent_role(mut self, role: AgentRole) -> Self
- hook · function · L112-L118 — pub(crate) fn hook(origin: HookOrigin) -> Self
- hook_origin · function · L121-L126 — pub(crate) fn hook_origin(&self) -> Option<&HookOrigin>
- origin · function · L128-L130 — pub fn origin(&self) -> Origin
- caller · function · L132-L134 — pub fn caller(&self) -> &Caller
- kind · function · L138-L143 — pub fn kind(&self) -> CallerKind
- is_orchestrator · function · L146-L148 — pub fn is_orchestrator(&self) -> bool
- reject_arguments · function · L156-L178 — pub fn reject_arguments(
