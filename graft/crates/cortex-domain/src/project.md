# crates/cortex-domain/src/project.rs

- Project · struct · L13-L18 — pub struct Project
- new · function · L21-L33 — pub fn new(
- project_id · function · L35-L37 — pub fn project_id(&self) -> &ProjectId
- name · function · L39-L41 — pub fn name(&self) -> &DisplayName
- root_path · function · L43-L45 — pub fn root_path(&self) -> &Path
- created_at · function · L47-L49 — pub fn created_at(&self) -> Timestamp
- tests · module · L53-L83 — mod tests
- round_trips_through_json_keeping_a_path_with_spaces · function · L57-L73 — fn round_trips_through_json_keeping_a_path_with_spaces()
- loading_does_not_revalidate_the_root_path · function · L76-L82 — fn loading_does_not_revalidate_the_root_path()
