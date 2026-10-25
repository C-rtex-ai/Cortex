# crates/cortex-mcp/src/html.rs

- REFRESH_SECONDS · constant · L10-L10 — const REFRESH_SECONDS: u32 = 2;
- escape · function · L13-L26 — pub(crate) fn escape(text: &str) -> String
- wait_page · function · L30-L47 — pub(crate) fn wait_page(waiting: &WaitingAuthorization) -> String
- error_page · function · L50-L57 — pub(crate) fn error_page(heading: &str, message: &str) -> String
- page · function · L59-L79 — fn page(title: &str, head_extra: &str, body: &str) -> String
- STYLE · constant · L81-L92 — const STYLE: &str = "\
- tests · module · L95-L163 — mod tests
- waiting · function · L98-L105 — fn waiting(name: &str, code: &str, host: &str) -> WaitingAuthorization
- escaping_covers_the_characters_that_open_markup_or_close_an_attribute · function · L108-L117 — fn escaping_covers_the_characters_that_open_markup_or_close_an_attribute()
- the_wait_page_shows_the_code_and_asks_again · function · L120-L135 — fn the_wait_page_shows_the_code_and_asks_again()
- text_the_client_chose_cannot_add_markup_to_the_wait_page · function · L138-L151 — fn text_the_client_chose_cannot_add_markup_to_the_wait_page()
- the_error_page_escapes_what_it_shows_and_does_not_refresh · function · L154-L162 — fn the_error_page_escapes_what_it_shows_and_does_not_refresh()
