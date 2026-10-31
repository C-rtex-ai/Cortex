# apps/desktop/src-tauri/src/events.rs

- EVENT_NAME · constant · L13-L13 — pub const EVENT_NAME: &str = "cortex://event";
- is_forwarded · function · L22-L50 — pub fn is_forwarded(event_type: &str) -> bool
- subscribe · function · L52-L54 — pub fn subscribe<R: Runtime>(api: &CortexApi, app: AppHandle<R>) -> Subscription
- Bridge · struct · L58-L60 — struct Bridge<R: Runtime>
- on_event · function · L63-L81 — fn on_event(&self, event: &Event) -> Result<(), CortexError>
- tests · module · L85-L131 — mod tests
- forwards_only_the_events_that_carry_ui_state · function · L89-L130 — fn forwards_only_the_events_that_carry_ui_state()
