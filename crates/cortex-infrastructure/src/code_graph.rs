//! Graphify through its CLI (WIT-58, ADR 0057): `graphify update <root>` for
//! the incremental build, `graphify query|explain|affected --graph <file>` for
//! questions. Every command runs through the [`CommandPort`] (no shell, no
//! window, its whole tree ended on timeout or cancel), so no Graphify process
//! outlives Cortex or its timeout.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use cortex_domain::code_graph::{
    CodeGraphPort, GraphBuild, GraphQuestion, GraphStatus, MAX_QUERY_BUDGET, parse_benchmark,
    parse_build,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::FilesystemPort;
use cortex_domain::setup::{
    CommandOutcome, CommandPort, CommandSpec, ExecutableLocator, KnownFolder, find_in_dirs,
    in_known_folder, parse_version,
};

const EXECUTABLE: &str = "graphify.exe";
/// Where `uv tool install graphifyy` puts it when that folder is not on PATH.
const UV_TOOL_DIR: [&str; 2] = [".local", "bin"];
const OUTPUT_DIR: &str = "graphify-out";
const GRAPH_FILE: &str = "graph.json";
/// Cortex's own file beside the graph: the status of the latest update.
const STATUS_FILE: &str = "cortex-status.json";
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
/// A first build of a large project reads every file once.
const UPDATE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const ASK_TIMEOUT: Duration = Duration::from_secs(60);
const BENCHMARK_TIMEOUT: Duration = Duration::from_secs(180);
/// The most an answer keeps: a query is bounded by its token budget anyway.
const MAX_ANSWER_CHARS: usize = 64 * 1024;
const INSTALL: &str = "uv tool install graphifyy";

pub struct GraphifyCli {
    commands: Arc<dyn CommandPort>,
    locator: Arc<dyn ExecutableLocator>,
    filesystem: Arc<dyn FilesystemPort>,
}

impl GraphifyCli {
    pub fn new(
        commands: Arc<dyn CommandPort>,
        locator: Arc<dyn ExecutableLocator>,
        filesystem: Arc<dyn FilesystemPort>,
    ) -> Self {
        Self {
            commands,
            locator,
            filesystem,
        }
    }

    fn executable(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        find_in_dirs(&self.locator.search_path(), EXECUTABLE)
            .or_else(|| {
                in_known_folder(
                    self.locator.as_ref(),
                    KnownFolder::UserProfile,
                    &UV_TOOL_DIR,
                )
                .map(|dir| dir.join(EXECUTABLE))
                .filter(|path| path.is_file())
            })
            .ok_or_else(|| {
                CortexError::new(
                    "graph.tool_missing",
                    ErrorCategory::Integration,
                    "The code graph tool is not installed (no graphify.exe on PATH or in ~/.local/bin)",
                    correlation_id,
                )
                .with_remediation(format!(
                    "Install it once with `{INSTALL}` (needs uv), then ask for the graph again."
                ))
            })
    }

    /// Runs `args` and returns the outcome with every line it wrote, bounded.
    fn run(
        &self,
        args: &[&str],
        timeout: Duration,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<(CommandOutcome, String), CortexError> {
        let mut spec = CommandSpec::new(&self.executable(correlation_id)?, args, timeout);
        // Graphify prints Unicode; a legacy console code page must not stop it.
        spec.environment
            .push(("PYTHONIOENCODING".to_owned(), "utf-8".to_owned()));
        let mut lines = String::new();
        let outcome = self.commands.run(
            &spec,
            &mut |line| {
                if lines.len() < MAX_ANSWER_CHARS {
                    lines.push_str(line);
                    lines.push('\n');
                }
            },
            cancel,
            correlation_id,
        )?;
        Ok((outcome, lines))
    }

    fn graph_file(root: &Path) -> PathBuf {
        root.join(OUTPUT_DIR).join(GRAPH_FILE)
    }
}

fn ended(outcome: &CommandOutcome, what: &str, correlation_id: &CorrelationId) -> CortexError {
    let (code, message) = if outcome.cancelled {
        ("graph.cancelled", format!("The code graph {what} was cancelled"))
    } else if outcome.timed_out {
        (
            "graph.timeout",
            format!("The code graph {what} did not end in time"),
        )
    } else {
        (
            "graph.update_failed",
            format!(
                "The code graph {what} failed (exit {}): {}",
                outcome
                    .exit_code
                    .map_or_else(|| "none".to_owned(), |code| code.to_string()),
                outcome.last_line().unwrap_or("no output")
            ),
        )
    };
    CortexError::new(code, ErrorCategory::Integration, message, correlation_id)
}

impl CodeGraphPort for GraphifyCli {
    fn probe(&self, correlation_id: &CorrelationId) -> Result<String, CortexError> {
        let (outcome, lines) = self.run(
            &["--version"],
            PROBE_TIMEOUT,
            &AtomicBool::new(false),
            correlation_id,
        )?;
        if !outcome.succeeded() {
            return Err(ended(&outcome, "--version", correlation_id));
        }
        Ok(parse_version(&lines).unwrap_or_else(|| lines.trim().to_owned()))
    }

    fn update(
        &self,
        root: &Path,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<GraphBuild, CortexError> {
        let root_arg = root.to_string_lossy();
        let (outcome, lines) = self.run(
            &["update", &root_arg],
            UPDATE_TIMEOUT,
            cancel,
            correlation_id,
        )?;
        if !outcome.succeeded() {
            return Err(ended(&outcome, "update", correlation_id));
        }
        let mut build = parse_build(&lines);
        // How many tokens the graph spares an agent, measured once per update: a
        // failed measure leaves the figures out and the update stands.
        let graph = Self::graph_file(root);
        let graph_arg = graph.to_string_lossy();
        if let Ok((measured, output)) = self.run(
            &["benchmark", &graph_arg],
            BENCHMARK_TIMEOUT,
            cancel,
            correlation_id,
        ) && measured.succeeded()
        {
            (build.corpus_tokens, build.query_tokens) = parse_benchmark(&output);
        }
        Ok(build)
    }

    fn ask(
        &self,
        root: &Path,
        question: &GraphQuestion,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        let graph = Self::graph_file(root);
        if !graph.is_file() {
            return Err(CortexError::new(
                "graph.not_built",
                ErrorCategory::User,
                "This project has no code graph yet",
                correlation_id,
            )
            .with_remediation("Ask Cortex to update the code graph, then query it again."));
        }
        let graph_arg = graph.to_string_lossy();
        let budget;
        let args: Vec<&str> = match question {
            GraphQuestion::Query {
                text,
                budget: asked,
            } => {
                budget = (*asked).clamp(1, MAX_QUERY_BUDGET).to_string();
                vec!["query", text, "--budget", &budget, "--graph", &graph_arg]
            }
            GraphQuestion::Explain { name } => vec!["explain", name, "--graph", &graph_arg],
            GraphQuestion::Affected { name } => vec!["affected", name, "--graph", &graph_arg],
        };
        let (outcome, lines) =
            self.run(&args, ASK_TIMEOUT, &AtomicBool::new(false), correlation_id)?;
        // 3: the name is ambiguous (the candidates are listed); 4: nothing
        // matches. Both are answers.
        if matches!(outcome.exit_code, Some(0 | 3 | 4)) {
            Ok(lines)
        } else {
            Err(ended(&outcome, "query", correlation_id))
        }
    }

    fn read_status(&self, root: &Path) -> Option<GraphStatus> {
        let bytes = std::fs::read(root.join(OUTPUT_DIR).join(STATUS_FILE)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    fn write_status(
        &self,
        root: &Path,
        status: &GraphStatus,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let dir = root.join(OUTPUT_DIR);
        self.filesystem.create_dir_all(&dir, correlation_id)?;
        let bytes = serde_json::to_vec_pretty(status).map_err(|error| {
            CortexError::new(
                "graph.status_not_saved",
                ErrorCategory::Internal,
                "The code graph status could not be serialized",
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.filesystem
            .write_file_atomic(&dir.join(STATUS_FILE), &bytes, correlation_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::SystemCommands;
    use crate::filesystem::LocalFilesystem;
    use crate::locator::SystemLocator;
    use cortex_domain::code_graph::{GraphState, GraphStatus};
    use cortex_domain::testing::SequentialIds;

    fn graphify() -> GraphifyCli {
        let locator: Arc<dyn ExecutableLocator> = Arc::new(SystemLocator);
        GraphifyCli::new(
            Arc::new(SystemCommands::new(Arc::clone(&locator))),
            locator,
            Arc::new(LocalFilesystem),
        )
    }

    /// The real Graphify, when this machine has it (WIT-58): an incremental
    /// update, then the questions agents ask, then the kept status.
    #[test]
    fn the_real_graphify_updates_answers_and_keeps_the_status_when_installed() {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("graph"));
        let graph = graphify();
        if graph.probe(&correlation_id).is_err() {
            eprintln!("graphify is not installed: skipped");
            return;
        }
        let project = tempfile::tempdir().unwrap();
        std::fs::write(
            project.path().join("mod.py"),
            "def alpha():\n    return beta()\n\ndef beta():\n    return 1\n",
        )
        .unwrap();

        let built = graph
            .update(project.path(), &AtomicBool::new(false), &correlation_id)
            .unwrap();
        assert!(built.nodes.is_some_and(|nodes| nodes >= 3), "{built:?}");
        // Nothing changed: the graph is left as it is.
        let again = graph
            .update(project.path(), &AtomicBool::new(false), &correlation_id)
            .unwrap();
        assert_eq!(again.nodes, None);

        let answer = graph
            .ask(
                project.path(),
                &GraphQuestion::Query {
                    text: "alpha".to_owned(),
                    budget: 300,
                },
                &correlation_id,
            )
            .unwrap();
        assert!(answer.contains("alpha()"), "{answer}");
        let affected = graph
            .ask(
                project.path(),
                &GraphQuestion::Affected {
                    name: "beta()".to_owned(),
                },
                &correlation_id,
            )
            .unwrap();
        assert!(affected.contains("alpha"), "{affected}");
        let unknown = graph
            .ask(
                project.path(),
                &GraphQuestion::Explain {
                    name: "nothing_like_this".to_owned(),
                },
                &correlation_id,
            )
            .unwrap();
        assert!(unknown.contains("No node"), "{unknown}");

        let mut status = GraphStatus::missing();
        status.state = GraphState::Ready;
        graph
            .write_status(project.path(), &status, &correlation_id)
            .unwrap();
        assert_eq!(graph.read_status(project.path()), Some(status));
    }

    #[test]
    fn a_project_without_a_graph_is_not_built() {
        let correlation_id = CorrelationId::generate(&SequentialIds::new("graph"));
        let project = tempfile::tempdir().unwrap();
        let error = graphify()
            .ask(
                project.path(),
                &GraphQuestion::Explain {
                    name: "x".to_owned(),
                },
                &correlation_id,
            )
            .unwrap_err();
        assert_eq!(error.code(), "graph.not_built");
    }
}
