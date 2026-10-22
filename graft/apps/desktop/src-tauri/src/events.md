# apps/desktop/src-tauri/src/events.rs

- EVENT_NAME · constant · L13-L13 — pub const EVENT_NAME: &str = "cortex://event";
- is_forwarded · function · L22-L49 — pub fn is_forwarded(event_type: &str) -> bool
- subscribe · function · L51-L53 — pub fn subscribe<R: Runtime>(api: &CortexApi, app: AppHandle<R>) -> Subscription
- Bridge · struct · L57-L59 — struct Bridge<R: Runtime>
- on_event · function · L62-L80 — fn on_event(&self, event: &Event) -> Result<(), CortexError>
- tests · module · L84-L129 — mod tests
- forwards_only_the_events_that_carry_ui_state · function · L88-L128 — fn forwards_only_the_events_that_carry_ui_state()
