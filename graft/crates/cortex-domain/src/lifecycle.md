# crates/cortex-domain/src/lifecycle.rs

- CorePhase · enum · L9-L14 — pub enum CorePhase
- MACHINE · constant · L17-L17 — pub const MACHINE: &'static str = "core_lifecycle";
- as_str · function · L19-L26 — pub fn as_str(self) -> &'static str
- transition_to · function · L29-L40 — pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition>
- AgentState · enum · L62-L72 — pub enum AgentState
- MACHINE · constant · L75-L75 — pub const MACHINE: &'static str = "agent_lifecycle";
- as_str · function · L77-L89 — pub fn as_str(self) -> &'static str
- transition_to · function · L93-L111 — pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition>
- has_live_session · function · L116-L121 — pub fn has_live_session(self) -> bool
- tests · module · L125-L247 — mod tests
- ALL · constant · L128-L133 — const ALL: [CorePhase; 4] = [
- VALID · constant · L135-L139 — const VALID: [(CorePhase, CorePhase); 3] = [
- accepts_exactly_the_forward_steps_of_the_cycle · function · L142-L161 — fn accepts_exactly_the_forward_steps_of_the_cycle()
- ALL_AGENT_STATES · constant · L163-L173 — const ALL_AGENT_STATES: [AgentState; 9] = [
- VALID_AGENT_TRANSITIONS · constant · L175-L199 — const VALID_AGENT_TRANSITIONS: [(AgentState, AgentState); 23] = [
- agent_state_accepts_exactly_the_documented_transitions · function · L202-L221 — fn agent_state_accepts_exactly_the_documented_transitions()
- only_starting_ready_busy_paused_and_stopping_have_a_live_session · function · L224-L236 — fn only_starting_ready_busy_paused_and_stopping_have_a_live_session()
- agent_state_is_persisted_as_its_screaming_name_and_rejects_unknown_ones · function · L239-L246 — fn agent_state_is_persisted_as_its_screaming_name_and_rejects_unknown_ones()
