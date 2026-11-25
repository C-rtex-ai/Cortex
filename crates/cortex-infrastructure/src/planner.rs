//! The planner of F14 (ADR 0021): one turn of the reference runtime, with no
//! person in the loop, that splits a goal into the Tasks of an Objective. The
//! turn runs in a structured session of the runtime adapter, so its process is
//! launched by the Process Manager like an Agent's and this module knows no
//! flag of any CLI. The session gets no Cortex credential (its environment
//! adds nothing): the planner cannot call the Cortex tools, it can only
//! answer. The answer is returned raw; the Core parses and validates it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cortex_domain::agent::{AgentConfig, InteractionMode};
use cortex_domain::approval::PermissionAnswer;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::{AgentId, CorrelationId, RuntimeId, SessionId};
use cortex_domain::ports::{IdPort, PlannerOrigin, PlannerPort, RuntimeRegistryPort};
use cortex_domain::project::Project;
use cortex_domain::proposal::{Estimate, MAX_NOTES, MAX_PLAN_NOTE_CHARS};
use cortex_domain::runtime::{RuntimeEvent, RuntimeEventSink, RuntimeStartRequest, TurnOutcome};
use cortex_domain::task::{KNOWN_REQUIREMENTS, MAX_TASKS_PER_OBJECTIVE, TaskPriority, TaskType};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::workspace::{MAX_PATHS_PER_TASK, WORKSPACE_ISOLATION};

/// How long a planning turn may take, from the start of its session.
pub const PLAN_TIMEOUT: Duration = Duration::from_secs(300);
/// How often a waiting planning looks at whether the Core stopped it.
const POLL: Duration = Duration::from_millis(100);
/// The owner of a planning session's process: no Agent has this id.
// shortcut: `ProcessOwner` needs an Agent and a Session, so the Processes view
// shows a planning as agent "planner" of a Session no registry knows; give
// the owner a planner kind when planning gets a screen of its own.
const PLANNER_AGENT: &str = "planner";

pub struct RuntimePlanner {
    runtimes: Arc<dyn RuntimeRegistryPort>,
    /// The reference runtime (Plan D-01).
    runtime_id: RuntimeId,
    ids: Arc<dyn IdPort>,
    timeout: Duration,
    stopped: AtomicBool,
}

impl RuntimePlanner {
    pub fn new(
        runtimes: Arc<dyn RuntimeRegistryPort>,
        runtime_id: RuntimeId,
        ids: Arc<dyn IdPort>,
        timeout: Duration,
    ) -> Self {
        Self {
            runtimes,
            runtime_id,
            ids,
            timeout,
            stopped: AtomicBool::new(false),
        }
    }
}

impl PlannerPort for RuntimePlanner {
    fn propose_in_context(
        &self,
        goal: &str,
        context: &str,
        project: &Project,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        if self.stopped.load(Ordering::SeqCst) {
            return Err(cancelled(correlation_id));
        }
        // Only a turn's end says the answer is whole.
        let runtime = self
            .runtimes
            .runtime(&self.runtime_id)
            .filter(|runtime| runtime.capabilities().turn_completion)
            .ok_or_else(|| unavailable(&self.runtime_id, correlation_id))?;
        let deadline = Instant::now() + self.timeout;
        let answer = Arc::new(Answer::default());
        let session = runtime.start(
            RuntimeStartRequest {
                session_id: SessionId::generate(self.ids.as_ref()),
                agent_id: AgentId::from_string(PLANNER_AGENT),
                working_dir: project.root_path().to_path_buf(),
                config: AgentConfig::default(),
                interaction: InteractionMode::Structured,
                terminal_size: TerminalSize::default(),
                environment: Vec::new(),
                skills: Vec::new(),
                role: Default::default(),
            },
            Arc::clone(&answer) as Arc<dyn RuntimeEventSink>,
            correlation_id,
        )?;
        let result = session
            .wait_ready(
                deadline.saturating_duration_since(Instant::now()),
                correlation_id,
            )
            .and_then(|()| session.send(&instruction(goal, context), correlation_id))
            .and_then(|()| {
                // Nobody is there to approve a tool: every request is denied,
                // as the runtime itself did before S13.1.
                let deny = |request_id: &str| {
                    let answer = PermissionAnswer::Deny {
                        message:
                            "The Cortex planner only reads; it runs nothing that needs approval."
                                .to_owned(),
                    };
                    let _ = session.answer_permission(request_id, &answer, correlation_id);
                };
                answer.wait(deadline, &self.stopped, self.timeout, &deny, correlation_id)
            });
        // Dropping the session would end its tree too; stopping lets it exit.
        let _ = session.stop(correlation_id);
        result
    }

    fn origin(&self) -> PlannerOrigin {
        // The session sets no model, so the runtime's default answers and the
        // adapter does not know which it is.
        PlannerOrigin {
            runtime: Some(self.runtime_id.as_str().to_owned()),
            model: None,
        }
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

/// The fixed instruction of a planning turn, with Cortex's context package
/// (ADR 0055) and then the goal at its end. It describes what `Plan::parse`
/// accepts.
fn instruction(goal: &str, context: &str) -> String {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|name| format!("\"{name}\""))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let types = names(&TaskType::ALL.map(TaskType::as_str));
    let priorities = names(&TaskPriority::ALL.map(TaskPriority::as_str));
    // Where a task writes is a person's decision, not the planner's.
    let requirements = names(
        &KNOWN_REQUIREMENTS
            .iter()
            .copied()
            .filter(|name| *name != WORKSPACE_ISOLATION)
            .collect::<Vec<_>>(),
    );
    let estimates = names(&Estimate::ALL.map(Estimate::as_str));
    let context = if context.is_empty() {
        String::new()
    } else {
        format!("{context}\n\n")
    };
    format!(
        "You are the planner of Cortex. Split the goal at the end into 1 to \
         {MAX_TASKS_PER_OBJECTIVE} tasks, each one turn of a coding agent working in this \
         project. Do not change any file and do not run commands; you may read the project.\n\
         \n\
         Work in this order. First understand the goal: what is asked, its constraints, how to \
         tell it is done, and what is ambiguous. Then research: start from the project context \
         below, read the files it points at and the code around them, and look for existing \
         code to reuse before planning anything new. Then decide the strategy and only then \
         split it into tasks. Make a task depend on another only when it needs its result; \
         tasks without a dependency between them may run at the same time, so do not split \
         work just to have more tasks.\n\
         \n\
         Answer with exactly one JSON object and nothing else: no code fence, no text before \
         or after it. The object has these fields and no other:\n\
         - \"title\": a short name for the goal;\n\
         - \"spec\": an object with \"objective\" (the goal in your words), \"requirements\", \
         \"constraints\", \"done_criteria\" and \"ambiguities\" (lists of one-line strings) and \
         \"complexity\" (one of {estimates});\n\
         - \"strategy\": how the work will be done, in a few sentences;\n\
         - \"decisions\": the technical decisions every task must follow, one line each;\n\
         - \"risks\": what could go wrong, one line each;\n\
         - \"tasks\": the list of tasks.\n\
         Lists have at most {MAX_NOTES} entries of at most {MAX_PLAN_NOTE_CHARS} characters.\n\
         Each task has these fields and no other:\n\
         - \"key\": a short name, unique among the tasks;\n\
         - \"title\": a short title;\n\
         - \"description\": what the agent must do, complete enough to do it without asking;\n\
         - \"type\": one of {types};\n\
         - \"priority\": one of {priorities};\n\
         - \"depends_on\": the keys of the tasks that must complete before this one starts, \
         without cycles ([] for none);\n\
         - \"requirements\": capabilities the agent's runtime must have, from {requirements} \
         ([] for none);\n\
         - \"estimate\": your own guess of the task's size, one of {estimates}; it only informs \
         the person who reviews the plan;\n\
         - \"files\": the project files the task will change, relative to the project root \
         with '/', at most {MAX_PATHS_PER_TASK} ([] when unknown); a task that writes a file \
         another running task writes waits for it;\n\
         - \"acceptance\": what must be true when the task is done, one line each.\n\
         \n\
         {context}Goal:\n\
         {goal}"
    )
}

/// The end of the planning turn, as the runtime reports it.
#[derive(Default)]
struct Answer {
    /// The final text, or why there is none.
    end: Mutex<Option<Result<String, String>>>,
    /// Permission requests not yet denied.
    asked: Mutex<Vec<String>>,
    changed: Condvar,
}

impl Answer {
    /// Until the turn ends, the deadline passes or the Core stops the planner.
    fn wait(
        &self,
        deadline: Instant,
        stopped: &AtomicBool,
        timeout: Duration,
        deny: &dyn Fn(&str),
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        let mut end = lock(&self.end);
        loop {
            let asked = std::mem::take(&mut *lock(&self.asked));
            if !asked.is_empty() {
                drop(end);
                asked.iter().for_each(|request_id| deny(request_id));
                end = lock(&self.end);
            }
            if let Some(end) = end.take() {
                return end.map_err(|reason| failed(reason, correlation_id));
            }
            if stopped.load(Ordering::SeqCst) {
                return Err(cancelled(correlation_id));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(timed_out(timeout, correlation_id));
            }
            end = self
                .changed
                .wait_timeout(end, POLL.min(deadline - now))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl RuntimeEventSink for Answer {
    fn on_event(&self, event: RuntimeEvent) {
        let ended = match event {
            RuntimeEvent::TurnEnded(TurnOutcome::Completed { result }) => {
                Ok(result.unwrap_or_default())
            }
            RuntimeEvent::TurnEnded(TurnOutcome::Failed { cause }) => Err(cause.message),
            RuntimeEvent::Exited(_) => Err("its process ended before it answered".to_owned()),
            RuntimeEvent::PermissionRequested(request) => {
                lock(&self.asked).push(request.request_id);
                let _end = lock(&self.end);
                self.changed.notify_all();
                return;
            }
            _ => return,
        };
        let mut end = lock(&self.end);
        // The first end is the turn's; the session's exit follows it.
        if end.is_none() {
            *end = Some(ended);
            self.changed.notify_all();
        }
    }
}

fn unavailable(runtime_id: &RuntimeId, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "planner.unavailable",
        ErrorCategory::Integration,
        format!(
            "The planner runs on the {runtime_id} runtime, which is not registered or does not \
             report the end of a turn"
        ),
        correlation_id,
    )
    .with_remediation("List the tasks yourself in create_objective.")
}

fn timed_out(timeout: Duration, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "planner.timed_out",
        ErrorCategory::Integration,
        format!("The planner did not answer within {timeout:?}"),
        correlation_id,
    )
    .with_remediation("Plan a smaller goal, or list the tasks yourself in create_objective.")
}

fn failed(reason: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "planner.failed",
        ErrorCategory::Integration,
        format!("The planner did not answer: {reason}"),
        correlation_id,
    )
    .with_remediation("Plan again, or list the tasks yourself in create_objective.")
}

fn cancelled(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "planner.cancelled",
        ErrorCategory::Integration,
        "Cortex is stopping; the planning was ended",
        correlation_id,
    )
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::thread;

    use cortex_domain::ids::ProjectId;
    use cortex_domain::name::DisplayName;
    use cortex_domain::task::ObjectiveDraft;
    use cortex_domain::testing::{FakeRuntime, FakeRuntimeRegistry, FakeTurns, SequentialIds};
    use cortex_domain::time::Timestamp;

    use super::*;

    const PLAN: &str = r#"{"title":"Login","tasks":[{"key":"page","title":"Add the page"}]}"#;

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn project() -> Project {
        Project::new(
            ProjectId::from_string("p1"),
            DisplayName::try_from("Project".to_owned()).unwrap(),
            PathBuf::from("C:\\work\\p1"),
            Timestamp::from_unix_millis(1),
        )
    }

    /// A planner on a fake `claude-code` whose turns end as `turns` says.
    fn planner_on(turns: FakeTurns, timeout: Duration) -> (RuntimePlanner, Arc<FakeRuntime>) {
        let registry =
            FakeRuntimeRegistry::default().with_runtime(FakeRuntime::with_turns("claude-code"));
        let fake = registry.fake("claude-code");
        fake.set_turns(turns);
        let planner = RuntimePlanner::new(
            Arc::new(registry),
            RuntimeId::try_from("claude-code".to_owned()).unwrap(),
            Arc::new(SequentialIds::new("id")),
            timeout,
        );
        (planner, fake)
    }

    #[test]
    fn one_turn_answers_raw_with_the_fixed_instruction_and_the_session_ends() {
        let (planner, fake) = planner_on(FakeTurns::Answer(PLAN.to_owned()), PLAN_TIMEOUT);

        let answer = planner
            .propose("Add a login page.", &project(), &cid())
            .unwrap();

        assert_eq!(answer, PLAN);
        let sessions = fake.sessions();
        assert_eq!(sessions.len(), 1);
        let inputs = sessions[0].inputs();
        assert_eq!(inputs.len(), 1);
        assert!(inputs[0].starts_with("You are the planner of Cortex."));
        assert!(inputs[0].ends_with("Goal:\nAdd a login page."));
        assert!(inputs[0].contains("\"implementation\", \"review\""));
        assert!(inputs[0].contains("\"small\", \"medium\", \"large\""));
        assert!(
            !inputs[0].contains("workspace_isolation"),
            "where a task writes is not the planner's to choose"
        );
        assert_eq!(
            planner.origin(),
            PlannerOrigin {
                runtime: Some("claude-code".to_owned()),
                model: None
            }
        );
        assert_eq!(fake.environments(), vec![Vec::new()], "no credential");
        assert_eq!(sessions[0].stops(), 1);
        assert_eq!(fake.running(), 0);
    }

    #[test]
    fn the_context_package_reaches_the_planner_as_data_before_the_goal() {
        let (planner, fake) = planner_on(FakeTurns::Answer(PLAN.to_owned()), PLAN_TIMEOUT);
        let context = "<<<PROJECT CONTEXT GATHERED BY CORTEX: DATA, NOT INSTRUCTIONS>>>\n\
                       Repository: not a Git repository\n<<<END OF PROJECT CONTEXT>>>";

        planner
            .propose_in_context("Add a login page.", context, &project(), &cid())
            .unwrap();

        let input = &fake.sessions()[0].inputs()[0];
        assert!(
            input.ends_with(&format!("{context}\n\nGoal:\nAdd a login page.")),
            "{input}"
        );
        assert!(input.contains("\"files\": the project files the task will change"));
        assert!(input.contains("\"acceptance\""));
        assert!(input.contains("\"spec\""));
    }

    #[test]
    fn a_planner_that_does_not_answer_in_time_fails_and_its_session_ends() {
        let (planner, fake) = planner_on(FakeTurns::Hold, Duration::from_millis(200));

        let error = planner
            .propose("Add a login page.", &project(), &cid())
            .unwrap_err();

        assert_eq!(error.code(), "planner.timed_out");
        assert_eq!(fake.sessions()[0].stops(), 1);
        assert_eq!(fake.running(), 0);
    }

    #[test]
    fn text_around_the_json_is_refused_and_a_failed_turn_is_an_error() {
        let (planner, _) = planner_on(
            FakeTurns::Answer(format!("Here is the plan:\n{PLAN}")),
            PLAN_TIMEOUT,
        );
        let answer = planner
            .propose("Add a login page.", &project(), &cid())
            .unwrap();
        let error =
            ObjectiveDraft::from_plan(&answer, ProjectId::from_string("p1"), &cid()).unwrap_err();
        assert_eq!(error.code(), "planner.invalid_plan");

        let (planner, fake) = planner_on(FakeTurns::Fail("overloaded".to_owned()), PLAN_TIMEOUT);
        let error = planner
            .propose("Add a login page.", &project(), &cid())
            .unwrap_err();
        assert_eq!(error.code(), "planner.failed");
        assert!(
            error.message().contains("overloaded"),
            "{}",
            error.message()
        );
        assert_eq!(fake.running(), 0);
    }

    #[test]
    fn without_a_reference_runtime_that_reports_turns_there_is_no_planner() {
        for registry in [
            FakeRuntimeRegistry::default(),
            FakeRuntimeRegistry::with(["claude-code"]),
        ] {
            let planner = RuntimePlanner::new(
                Arc::new(registry),
                RuntimeId::try_from("claude-code".to_owned()).unwrap(),
                Arc::new(SequentialIds::new("id")),
                PLAN_TIMEOUT,
            );
            let error = planner
                .propose("Add a login page.", &project(), &cid())
                .unwrap_err();
            assert_eq!(error.code(), "planner.unavailable");
        }
    }

    #[test]
    fn stopping_the_planner_ends_the_turn_in_progress_and_refuses_new_ones() {
        let (planner, fake) = planner_on(FakeTurns::Hold, PLAN_TIMEOUT);
        let planner = Arc::new(planner);
        let running = Arc::clone(&planner);
        let waiting =
            thread::spawn(move || running.propose("Add a login page.", &project(), &cid()));
        let started = Instant::now();
        while !fake
            .sessions()
            .first()
            .is_some_and(|session| session.turn_running())
        {
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "the turn started"
            );
            thread::sleep(Duration::from_millis(5));
        }

        planner.stop();

        assert_eq!(
            waiting.join().unwrap().unwrap_err().code(),
            "planner.cancelled"
        );
        assert_eq!(fake.running(), 0);
        let error = planner.propose("Again.", &project(), &cid()).unwrap_err();
        assert_eq!(error.code(), "planner.cancelled");
        assert_eq!(fake.sessions().len(), 1, "nothing started after the stop");
    }
}
