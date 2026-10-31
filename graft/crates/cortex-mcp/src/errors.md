# crates/cortex-mcp/src/errors.rs

- INVALID_ARGUMENT · constant · L10-L10 — pub(crate) const INVALID_ARGUMENT: &str = "invalid_argument";
- AUTHORIZATION_ERROR · constant · L11-L11 — pub(crate) const AUTHORIZATION_ERROR: &str = "authorization_error";
- kind · function · L14-L16 — pub(crate) fn kind(error: &CortexError) -> &'static str
- kind_of · function · L18-L50 — fn kind_of(code: &str, category: ErrorCategory) -> &'static str
- error_object · function · L53-L69 — pub(crate) fn error_object(error: &CortexError, agent_id: Option<&str>) -> Value
- tests · module · L72-L205 — mod tests
- the_code_table_decides_before_the_category · function · L80-L180 — fn the_code_table_decides_before_the_category()
- any_other_code_follows_its_category · function · L183-L196 — fn any_other_code_follows_its_category()
- only_codes_of_the_auth_family_count_as_authentication · function · L199-L204 — fn only_codes_of_the_auth_family_count_as_authentication()
