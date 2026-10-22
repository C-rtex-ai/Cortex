# crates/cortex-domain/src/secret.rs

- Secret · struct · L7-L7 — pub struct Secret(String);
- new · function · L10-L12 — pub fn new(value: impl Into<String>) -> Self
- expose · function · L14-L16 — pub fn expose(&self) -> &str
- matches · function · L22-L32 — pub fn matches(&self, candidate: &str) -> bool
- fmt · function · L36-L38 — fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result
- tests · module · L42-L73 — mod tests
- debug_output_never_contains_the_value · function · L46-L51 — fn debug_output_never_contains_the_value()
- matches_only_the_exact_value · function · L54-L63 — fn matches_only_the_exact_value()
- a_clone_is_the_same_secret_and_stays_redacted · function · L66-L72 — fn a_clone_is_the_same_secret_and_stays_redacted()
