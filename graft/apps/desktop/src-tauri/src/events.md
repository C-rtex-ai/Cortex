# apps/desktop/src-tauri/src/events.rs

- EVENT_NAME · constant · L13-L13 — pub const EVENT_NAME: &str = "cortex://event";
- is_forwarded · function · L22-L58 — pub fn is_forwarded(event_type: &str) -> bool
- subscribe · function · L60-L62 — pub fn subscribe<R: Runtime>(api: &CortexApi, app: AppHandle<R>) -> Subscription
- Bridge · struct · L66-L68 — struct Bridge<R: Runtime>
- on_event · function · L71-L89 — fn on_event(&self, event: &Event) -> Result<(), CortexError>
- tests · module · L93-L147 — mod tests
- forwards_only_the_events_that_carry_ui_state · function · L97-L146 — fn forwards_only_the_events_that_carry_ui_state()
