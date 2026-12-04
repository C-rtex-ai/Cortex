//! Code graph (WIT-58, ADR 0057): a project's files, functions, classes and
//! the relations between them, built by Graphify (`graphify update`, from the
//! syntax tree only, no model) into the project's `graphify-out/`. Cortex
//! rebuilds it in the background when an Objective ends or an Agent's Session
//! closes, one project at a time, and agents query it through the MCP server
//! before they change a part of the project.
//!
//! The update is incremental (Graphify keeps a manifest and a cache): an
//! unchanged project costs about a second. A failed update leaves the last
//! graph in place, so queries keep answering from it.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::error::CortexError;
use crate::ids::CorrelationId;
use crate::time::Timestamp;

/// The longest question or node name an agent may ask about.
pub const MAX_QUESTION_CHARS: usize = 500;
/// The token budget of a query answer, and its ceiling.
pub const DEFAULT_QUERY_BUDGET: u32 = 1_500;
pub const MAX_QUERY_BUDGET: u32 = 8_000;

/// Where the graph of a project stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphState {
    /// Never built.
    Missing,
    /// An update waits its turn (one project at a time).
    Queued,
    Running,
    Ready,
    /// The last update failed; the graph before it, if any, still answers.
    Failed,
    /// Graphify is not installed.
    ToolMissing,
}

impl GraphState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::ToolMissing => "tool_missing",
        }
    }
}

/// What Cortex knows of a project's graph; persisted beside the graph, so a
/// restart recovers it and resumes an update it cut short.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphStatus {
    pub state: GraphState,
    /// Why the latest update was asked for (`objective_finished`,
    /// `session_closed`, `requested`, `recovered`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// When the latest update that succeeded ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,
    /// What the latest rebuild counted (absent when nothing had changed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nodes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edges: Option<u64>,
    /// What reading the whole project would cost an agent, in tokens, and what
    /// one question to the graph costs on average (`graphify benchmark`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corpus_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl GraphStatus {
    pub fn missing() -> Self {
        Self {
            state: GraphState::Missing,
            reason: None,
            updated_at: None,
            started_at: None,
            duration_ms: None,
            nodes: None,
            edges: None,
            corpus_tokens: None,
            query_tokens: None,
            error_code: None,
            error: None,
        }
    }

    /// Whether the graph can answer queries: some update succeeded once.
    pub fn answers(&self) -> bool {
        self.updated_at.is_some()
    }
}

/// What one update found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GraphBuild {
    /// `None` when nothing had changed and the graph was left as it was.
    pub nodes: Option<u64>,
    pub edges: Option<u64>,
    /// The token measure taken after the update; `None` when it could not be taken.
    pub corpus_tokens: Option<u64>,
    pub query_tokens: Option<u64>,
}

/// A question to a project's graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphQuestion {
    /// The part of the graph around the words of a question.
    Query { text: String, budget: u32 },
    /// A node and its connections, in plain words.
    Explain { name: String },
    /// What depends on a node (reverse traversal): what a change may break.
    Affected { name: String },
}

/// Graphify (port).
pub trait CodeGraphPort: Send + Sync {
    /// The tool's version; `graph.tool_missing` when it is not installed.
    fn probe(&self, correlation_id: &CorrelationId) -> Result<String, CortexError>;

    /// Updates the graph of the project at `root`, incrementally. Its whole
    /// process tree ends when `cancel` is set or its timeout passes.
    fn update(
        &self,
        root: &Path,
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<GraphBuild, CortexError>;

    /// The answer of the graph of `root`, as Graphify writes it.
    fn ask(
        &self,
        root: &Path,
        question: &GraphQuestion,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError>;

    /// The status kept beside the graph of `root`, if any.
    fn read_status(&self, root: &Path) -> Option<GraphStatus>;

    fn write_status(
        &self,
        root: &Path,
        status: &GraphStatus,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;
}

/// The node and edge counts of a Graphify update's output
/// (`Rebuilt: 5 nodes, 6 edges, 2 communities`); `None` when it rebuilt
/// nothing (`No relevant changes`).
pub fn parse_build(output: &str) -> GraphBuild {
    let Some(line) = output.lines().find(|line| line.contains("Rebuilt:")) else {
        return GraphBuild::default();
    };
    let count = |unit: &str| {
        let words: Vec<&str> = line
            .split(|c: char| c.is_whitespace() || c == ',' || c == ':')
            .filter(|word| !word.is_empty())
            .collect();
        words
            .windows(2)
            .find(|pair| pair[1] == unit)
            .and_then(|pair| pair[0].parse().ok())
    };
    GraphBuild {
        nodes: count("nodes"),
        edges: count("edges"),
        ..GraphBuild::default()
    }
}

/// The two token figures of `graphify benchmark`: what the whole corpus costs
/// (`Corpus: 856,800 words -> ~1,142,400 tokens (naive)`) and what one query
/// to the graph costs on average (`Avg query cost:  ~1,615 tokens`).
pub fn parse_benchmark(output: &str) -> (Option<u64>, Option<u64>) {
    let tokens_on = |label: &str| {
        let line = output
            .lines()
            .find(|line| line.trim_start().starts_with(label))?;
        let before = line.split("tokens").next()?;
        let number: String = before
            .rsplit('~')
            .next()?
            .chars()
            .filter(char::is_ascii_digit)
            .collect();
        number.parse().ok()
    };
    (tokens_on("Corpus:"), tokens_on("Avg query cost:"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_counts_of_a_rebuild_are_read_and_an_unchanged_project_has_none() {
        let rebuilt = "Updating code graph in C:\\p (no LLM needed)...\n  AST cache: 0/1 files\n\
                       [graphify watch] Rebuilt: 5 nodes, 6 edges, 2 communities\n";
        assert_eq!(
            parse_build(rebuilt),
            GraphBuild {
                nodes: Some(5),
                edges: Some(6),
                ..GraphBuild::default()
            }
        );
        let unchanged = "[graphify watch] No relevant changes; graphify-out left untouched.";
        assert_eq!(parse_build(unchanged), GraphBuild::default());
    }

    #[test]
    fn the_token_figures_of_a_benchmark_are_read() {
        let output = "graphify token reduction benchmark\n  Corpus:          856,800 words \u{2192} ~1,142,400 tokens (naive)\n\
                      Graph:           17,136 nodes, 54,562 edges\n  Avg query cost:  ~1,615 tokens\n";
        assert_eq!(parse_benchmark(output), (Some(1_142_400), Some(1_615)));
        assert_eq!(parse_benchmark("nothing here"), (None, None));
    }

    #[test]
    fn a_status_answers_once_an_update_succeeded_and_round_trips() {
        let mut status = GraphStatus::missing();
        assert!(!status.answers());
        status.state = GraphState::Failed;
        status.updated_at = Some(Timestamp::from_unix_millis(5));
        status.error_code = Some("graph.update_failed".to_owned());
        assert!(status.answers());
        let json = serde_json::to_string(&status).unwrap();
        assert!(json.contains("\"state\":\"failed\""));
        assert_eq!(serde_json::from_str::<GraphStatus>(&json).unwrap(), status);
    }
}
