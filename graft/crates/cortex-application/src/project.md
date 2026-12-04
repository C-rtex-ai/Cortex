# crates/cortex-application/src/project.rs

- create_project · function · L17-L81 — pub fn create_project(&self, name: &str, root_path: &Path) -> Result<Project, CortexError>
- list_projects · function · L83-L85 — pub fn list_projects(&self) -> Result<Vec<Project>, CortexError>
- list_projects_as · function · L87-L91 — pub fn list_projects_as(&self, context: &CallContext) -> Result<Vec<Project>, CortexError>
- invalid_root · function · L94-L102 — fn invalid_root(root_path: &Path, problem: &str, correlation_id: &CorrelationId) -> CortexError
- tests · module · L105-L197 — mod tests
- creates_a_project_whose_root_path_contains_spaces · function · L114-L127 — fn creates_a_project_whose_root_path_contains_spaces()
- rejects_a_root_that_is_not_an_absolute_existing_directory · function · L130-L149 — fn rejects_a_root_that_is_not_an_absolute_existing_directory()
- rejects_a_root_that_is_not_valid_unicode_because_it_is_persisted_as_text · function · L153-L172 — fn rejects_a_root_that_is_not_valid_unicode_because_it_is_persisted_as_text()
- validates_the_name_before_the_root_and_persists_nothing · function · L175-L186 — fn validates_the_name_before_the_root_and_persists_nothing()
- lists_projects_in_creation_order · function · L189-L196 — fn lists_projects_in_creation_order()
