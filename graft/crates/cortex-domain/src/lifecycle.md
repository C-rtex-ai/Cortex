# crates/cortex-domain/src/lifecycle.rs

- CorePhase · enum · L9-L14 — pub enum CorePhase
- MACHINE · constant · L17-L17 — pub const MACHINE: &'static str = "core_lifecycle";
- as_str · function · L19-L26 — pub fn as_str(self) -> &'static str
- transition_to · function · L29-L40 — pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition>
- AgentState · enum · L57-L66 — pub enum AgentState
- MACHINE · constant · L69-L69 — pub const MACHINE: &'static str = "agent_lifecycle";
- as_str · function · L71-L82 — pub fn as_str(self) -> &'static str
- transition_to · function · L86-L100 — pub fn transition_to(self, next: Self) -> Result<Self, InvalidStateTransition>
- has_live_session · function · L105-L110 — pub fn has_live_session(self) -> bool
- tests · module · L114-L226 — mod tests
- ALL · constant · L117-L122 — const ALL: [CorePhase; 4] = [
- VALID · constant · L124-L128 — const VALID: [(CorePhase, CorePhase); 3] = [
- accepts_exactly_the_forward_steps_of_the_cycle · function · L131-L150 — fn accepts_exactly_the_forward_steps_of_the_cycle()
- ALL_AGENT_STATES · constant · L152-L161 — const ALL_AGENT_STATES: [AgentState; 8] = [
- VALID_AGENT_TRANSITIONS · constant · L163-L182 — const VALID_AGENT_TRANSITIONS: [(AgentState, AgentState); 18] = [
- agent_state_accepts_exactly_the_documented_transitions · function · L185-L204 — fn agent_state_accepts_exactly_the_documented_transitions()
- only_starting_ready_busy_and_stopping_have_a_live_session · function · L207-L215 — fn only_starting_ready_busy_and_stopping_have_a_live_session()
- agent_state_is_persisted_as_its_screaming_name_and_rejects_unknown_ones · function · L218-L225 — fn agent_state_is_persisted_as_its_screaming_name_and_rejects_unknown_ones()
