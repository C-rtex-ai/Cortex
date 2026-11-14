//! The project's repository as the person sees it, and the link to a GitHub repository (session 06, ADR 0041).
//!
//! Changed files, recent commits and the diff of one file come from the project's own Git repository, never from
//! GitHub, and are read-only: nothing is committed, fetched or written. Their text is for the screen of the person
//! who asked; no use case here hands it to an Agent or an MCP tool. A link is a name kept for the project (the
//! repository and the branch it follows) and is accepted only when a remote of the project's folder points to that
//! repository, so it can never make Cortex talk about a repository the folder is not.

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::github::{
    GitHubLink, REMOTE_MISMATCH, error as github_error, is_branch_name, is_full_name,
};
use cortex_domain::ids::{CorrelationId, ProjectId};
use cortex_domain::local_repository::{CommitSummary, FileDiff, MAX_HISTORY, RepositoryChanges};
use cortex_domain::ports::{LogLevel, LogRecord};

use crate::{Access, CortexApi};

const MODULE: &str = "application.repository";

pub const INVALID_LINK: &str = "github.invalid_link";

fn invalid_link(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        INVALID_LINK,
        ErrorCategory::User,
        "That repository or branch name is not valid",
        correlation_id,
    )
    .with_remediation("Pick the repository and the branch from the lists.")
}

impl CortexApi {
    /// The working tree of the project's repository as Git reports it now: branch, upstream, files that differ
    /// from `HEAD` (staged, unstaged and untracked together) and whether the list was cut. Refused with
    /// `project.not_found`; `repository.not_a_repository` and `repository.git_missing` say why there is no answer.
    pub fn repository_changes(
        &self,
        project_id: &ProjectId,
    ) -> Result<RepositoryChanges, CortexError> {
        self.run_use_case("repository_changes", Access::Read, |correlation_id| {
            let project = self.project_of(project_id, correlation_id)?;
            self.local_repository
                .changes(project.root_path(), correlation_id)
        })
    }

    /// The latest commits of the project's repository, newest first, at most [`MAX_HISTORY`].
    pub fn repository_history(
        &self,
        project_id: &ProjectId,
    ) -> Result<Vec<CommitSummary>, CortexError> {
        self.run_use_case("repository_history", Access::Read, |correlation_id| {
            let project = self.project_of(project_id, correlation_id)?;
            self.local_repository
                .history(project.root_path(), MAX_HISTORY, correlation_id)
        })
    }

    /// The diff of one changed file against `HEAD`, bounded and with secret-shaped values masked. Only a path of
    /// the current list of changes has a diff (`repository.path_not_changed`). The text is for the screen: it is
    /// not stored, logged or sent to an Agent.
    pub fn repository_diff(
        &self,
        project_id: &ProjectId,
        path: &str,
    ) -> Result<FileDiff, CortexError> {
        self.run_use_case("repository_diff", Access::Read, |correlation_id| {
            let project = self.project_of(project_id, correlation_id)?;
            self.local_repository
                .diff(project.root_path(), path, correlation_id)
        })
    }

    /// The repository and branch the project follows on GitHub, if the person chose one.
    pub fn github_link(&self, project_id: &ProjectId) -> Result<Option<GitHubLink>, CortexError> {
        self.run_use_case("github_link", Access::Read, |correlation_id| {
            self.project_of(project_id, correlation_id)?;
            self.github_links.get(project_id, correlation_id)
        })
    }

    /// Makes the project follow `branch` of `full_name`. Accepted only when a remote of the project's folder points
    /// to that repository (`github.remote_mismatch`): a link never changes the folder, and nothing is cloned or
    /// fetched. The names are checked (`github.invalid_link`), not asked of GitHub: whether the branch exists is
    /// what the status says.
    pub fn set_github_link(
        &self,
        project_id: &ProjectId,
        repository_id: u64,
        full_name: &str,
        branch: &str,
    ) -> Result<GitHubLink, CortexError> {
        self.run_use_case("set_github_link", Access::Write, |correlation_id| {
            if !is_full_name(full_name) || !is_branch_name(branch) {
                return Err(invalid_link(correlation_id));
            }
            let project = self.project_of(project_id, correlation_id)?;
            let remotes = self
                .local_repository
                .github_remotes(project.root_path(), correlation_id)?;
            if !remotes
                .iter()
                .any(|remote| remote.full_name.eq_ignore_ascii_case(full_name))
            {
                return Err(github_error(REMOTE_MISMATCH, correlation_id));
            }
            let link = GitHubLink {
                repository_id,
                full_name: full_name.to_owned(),
                branch: branch.to_owned(),
            };
            self.github_links.set(project_id, &link, correlation_id)?;
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "github.linked", correlation_id)
                    .field("project_id", project_id.as_str()),
            );
            Ok(link)
        })
    }

    /// Stops following a GitHub repository; the folder, its remotes and the GitHub connection are untouched.
    pub fn clear_github_link(&self, project_id: &ProjectId) -> Result<(), CortexError> {
        self.run_use_case("clear_github_link", Access::Write, |correlation_id| {
            self.project_of(project_id, correlation_id)?;
            self.github_links.remove(project_id, correlation_id)?;
            self.log.log(
                LogRecord::new(LogLevel::Info, MODULE, "github.unlinked", correlation_id)
                    .field("project_id", project_id.as_str()),
            );
            Ok(())
        })
    }
}
