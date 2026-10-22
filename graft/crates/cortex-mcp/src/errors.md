# crates/cortex-mcp/src/errors.rs

- INVALID_ARGUMENT · constant · L10-L10 — pub(crate) const INVALID_ARGUMENT: &str = "invalid_argument";
- AUTHORIZATION_ERROR · constant · L11-L11 — pub(crate) const AUTHORIZATION_ERROR: &str = "authorization_error";
- kind · function · L14-L16 — pub(crate) fn kind(error: &CortexError) -> &'static str
- kind_of · function · L18-L39 — fn kind_of(code: &str, category: ErrorCategory) -> &'static str
- error_object · function · L42-L58 — pub(crate) fn error_object(error: &CortexError, agent_id: Option<&str>) -> Value
- tests · module · L61-L158 — mod tests
- the_code_table_decides_before_the_category · function · L69-L133 — fn the_code_table_decides_before_the_category()
- any_other_code_follows_its_category · function · L136-L149 — fn any_other_code_follows_its_category()
- only_codes_of_the_auth_family_count_as_authentication · function · L152-L157 — fn only_codes_of_the_auth_family_count_as_authentication()
