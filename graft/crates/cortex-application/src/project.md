# crates/cortex-application/src/project.rs

- create_project · function · L16-L49 — pub fn create_project(&self, name: &str, root_path: &Path) -> Result<Project, CortexError>
- list_projects · function · L51-L53 — pub fn list_projects(&self) -> Result<Vec<Project>, CortexError>
- list_projects_as · function · L55-L59 — pub fn list_projects_as(&self, context: &CallContext) -> Result<Vec<Project>, CortexError>
- invalid_root · function · L62-L70 — fn invalid_root(root_path: &Path, problem: &str, correlation_id: &CorrelationId) -> CortexError
- tests · module · L73-L165 — mod tests
- creates_a_project_whose_root_path_contains_spaces · function · L82-L95 — fn creates_a_project_whose_root_path_contains_spaces()
- rejects_a_root_that_is_not_an_absolute_existing_directory · function · L98-L117 — fn rejects_a_root_that_is_not_an_absolute_existing_directory()
- rejects_a_root_that_is_not_valid_unicode_because_it_is_persisted_as_text · function · L121-L140 — fn rejects_a_root_that_is_not_valid_unicode_because_it_is_persisted_as_text()
- validates_the_name_before_the_root_and_persists_nothing · function · L143-L154 — fn validates_the_name_before_the_root_and_persists_nothing()
- lists_projects_in_creation_order · function · L157-L164 — fn lists_projects_in_creation_order()
