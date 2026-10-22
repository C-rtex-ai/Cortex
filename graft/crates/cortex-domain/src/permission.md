# crates/cortex-domain/src/permission.rs

- Action · enum · L11-L31 — pub enum Action
- ALL · constant · L34-L54 — pub const ALL: [Self; 19] = [
- as_str · function · L56-L78 — pub fn as_str(self) -> &'static str
- class · function · L80-L108 — pub fn class(self) -> ActionClass
- ActionClass · enum · L113-L120 — pub enum ActionClass
- as_str · function · L123-L129 — pub fn as_str(self) -> &'static str
- CallerKind · enum · L134-L142 — pub enum CallerKind
- as_str · function · L145-L151 — pub fn as_str(self) -> &'static str
- Decision · enum · L155-L158 — pub enum Decision
- PermissionCheck · interface · L163-L165 — pub trait PermissionCheck: Send + Sync
- check · function · L164-L164 — fn check(&self, caller: CallerKind, action: Action) -> Decision;
- BasicPermissions · struct · L173-L173 — pub struct BasicPermissions;
- check · function · L176-L188 — fn check(&self, caller: CallerKind, action: Action) -> Decision
- tests · module · L192-L315 — mod tests
- actions_are_named_after_their_use_cases_and_classified · function · L196-L241 — fn actions_are_named_after_their_use_cases_and_classified()
- the_user_may_do_everything · function · L244-L252 — fn the_user_may_do_everything()
- an_agent_may_only_read · function · L255-L281 — fn an_agent_may_only_read()
- a_hook_may_read_and_do_only_what_its_actions_need · function · L284-L314 — fn a_hook_may_read_and_do_only_what_its_actions_need()
