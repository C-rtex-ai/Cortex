# apps/desktop/src-tauri/src/events.rs

- EVENT_NAME · constant · L13-L13 — pub const EVENT_NAME: &str = "cortex://event";
- is_forwarded · function · L24-L70 — pub fn is_forwarded(event_type: &str) -> bool
- subscribe · function · L72-L74 — pub fn subscribe<R: Runtime>(api: &CortexApi, app: AppHandle<R>) -> Subscription
- Bridge · struct · L78-L80 — struct Bridge<R: Runtime>
- on_event · function · L83-L101 — fn on_event(&self, event: &Event) -> Result<(), CortexError>
- tests · module · L105-L168 — mod tests
- forwards_only_the_events_that_carry_ui_state · function · L109-L167 — fn forwards_only_the_events_that_carry_ui_state()
