# crates/cortex-domain/src/oauth.rs

- ClientAuthMethod · enum · L14-L21 — pub enum ClientAuthMethod
- as_str · function · L24-L30 — pub fn as_str(self) -> &'static str
- parse · function · L32-L39 — pub fn parse(value: &str) -> Option<Self>
- has_secret · function · L42-L44 — pub fn has_secret(self) -> bool
- ApprovedClient · struct · L49-L57 — pub struct ApprovedClient
- RefreshGrant · struct · L61-L65 — pub struct RefreshGrant
- OAuthRecords · struct · L69-L72 — pub struct OAuthRecords
- OAuthStore · interface · L76-L88 — pub trait OAuthStore: Send + Sync
- load · function · L80-L80 — fn load(&self, correlation_id: &CorrelationId) -> Result<OAuthRecords, CortexError>;
- save · function · L83-L87 — fn save(
- tests · module · L91-L131 — mod tests
- the_methods_round_trip_through_their_registered_names · function · L95-L108 — fn the_methods_round_trip_through_their_registered_names()
- a_grant_and_a_client_never_show_their_secrets · function · L111-L130 — fn a_grant_and_a_client_never_show_their_secrets()
