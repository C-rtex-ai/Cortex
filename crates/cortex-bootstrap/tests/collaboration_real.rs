//! Collaboration (WIT-22, ADR 0037) with the real Claude Code CLI, installed
//! and logged in: two agents of one project, the real Core, the real MCP
//! server, the real `cortex` command. Nothing is faked: whether the model
//! reads the skill, runs `cortex peers`, delegates, and acts on the outcome
//! that comes back is what the run shows. It spends a few cents of the user's
//! subscription (Haiku), so it is ignored unless asked for:
//! `cargo test -p cortex-bootstrap --test collaboration_real -- --ignored --nocapture`.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::thread;
use std::time::{Duration, Instant};

use cortex_application::{AgentId, CreateAgentRequest, InteractionMode};
use cortex_bootstrap::BootOptions;
use serde_json::json;

const PATIENCE: Duration = Duration::from_secs(420);

fn output_of(core: &cortex_bootstrap::RunningCore, agent_id: &AgentId) -> String {
    core.api()
        .agent_output(agent_id, None)
        .unwrap()
        .lines
        .iter()
        .map(|line| line.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
#[ignore = "drives the installed and logged-in Claude Code CLI for several minutes; run with --ignored"]
fn real_claude_code_agents_discover_each_other_delegate_and_get_the_outcome_back() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("config.json"),
        json!({"schema_version": 1, "mcp": {"port": 0}}).to_string(),
    )
    .unwrap();
    let project_dir = root.path().join("Demo Project");
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join("notes.txt"),
        "The magic word is PINEAPPLE.\n",
    )
    .unwrap();
    common::seed_verified_project(&data_dir, &project_dir);
    // The command must sit where the Core looks for it before the Core boots.
    let command = common::cortex_command();

    let core = cortex_bootstrap::start_isolated(BootOptions {
        data_dir: Some(data_dir.clone()),
    })
    .unwrap();
    let project = core.api().list_projects().unwrap().remove(0);
    core.api()
        .set_collaboration(project.project_id(), true)
        .unwrap();
    let create = |name: &str| {
        core.api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: "claude-code".to_owned(),
                config: BTreeMap::from([("model".to_owned(), "haiku".to_owned())]),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap()
    };
    let planner = create("Planner");
    let reviewer = create("Reviewer");
    core.api().start_agent(planner.agent_id()).unwrap();
    core.api().start_agent(reviewer.agent_id()).unwrap();
    let view = core.api().get_collaboration(project.project_id()).unwrap();
    assert!(
        view.participants
            .iter()
            .all(|participant| participant.standing == cortex_application::Standing::Joined),
        "both real sessions joined: {view:?}"
    );

    // One instruction to the Planner, as a person would type it.
    core.api()
        .send_to_agent(
            planner.agent_id(),
            "Use the cortex command (see the cortex-collaboration skill). Delegate to the agent \
             named Reviewer the task titled 'Read notes' with the instruction: Read the file \
             notes.txt and answer with the magic word only. Then say DELEGATED and stop. \
             The answer will reach your inbox later.",
        )
        .unwrap();

    // The delegation exists, the Reviewer does it, the outcome reaches the
    // Planner's inbox and the Core wakes the Planner for it.
    let deadline = Instant::now() + PATIENCE;
    let finished = loop {
        let delegations = core.api().list_delegations().unwrap();
        if let Some(done) = delegations.first()
            && done.delegation.notified_at().is_some()
        {
            break done.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no delegation finished.\nPlanner:\n{}\nReviewer:\n{}",
            output_of(&core, planner.agent_id()),
            output_of(&core, reviewer.agent_id())
        );
        thread::sleep(Duration::from_secs(2));
    };
    println!("delegation: {finished:?}");
    assert_eq!(finished.from_name, "Planner");
    assert_eq!(finished.to_name, "Reviewer");
    assert!(
        finished
            .answer
            .as_deref()
            .is_some_and(|answer| answer.to_uppercase().contains("PINEAPPLE")),
        "the Reviewer read the file: {finished:?}"
    );

    // The Planner was woken and acted on the notice: its output names the word.
    let woke = Instant::now() + PATIENCE;
    loop {
        let text = output_of(&core, planner.agent_id());
        if text.to_uppercase().contains("PINEAPPLE") {
            println!("Planner:\n{text}");
            break;
        }
        assert!(
            Instant::now() < woke,
            "the Planner never read the outcome.\nPlanner:\n{text}"
        );
        thread::sleep(Duration::from_secs(2));
    }
    println!("command used: {}", command.display());
    core.api().stop_agent(planner.agent_id()).unwrap();
    core.api().stop_agent(reviewer.agent_id()).unwrap();
    core.shutdown().unwrap();
}

#[test]
#[ignore = "drives the installed Claude Code and OpenCode CLIs and needs an OpenCode model with quota left (the free one runs out); run with --ignored"]
fn real_claude_code_delegates_to_a_real_opencode_agent_which_needs_no_command_to_do_the_task() {
    let root = tempfile::tempdir().unwrap();
    let data_dir = root.path().join("Cortex Data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(
        data_dir.join("config.json"),
        json!({"schema_version": 1, "mcp": {"port": 0}}).to_string(),
    )
    .unwrap();
    let project_dir = root.path().join("Demo Project");
    fs::create_dir_all(&project_dir).unwrap();
    fs::write(
        project_dir.join("notes.txt"),
        "The magic word is PINEAPPLE.\n",
    )
    .unwrap();
    common::seed_verified_project(&data_dir, &project_dir);
    common::cortex_command();

    let core = cortex_bootstrap::start_isolated(BootOptions {
        data_dir: Some(data_dir.clone()),
    })
    .unwrap();
    let project = core.api().list_projects().unwrap().remove(0);
    core.api()
        .set_collaboration(project.project_id(), true)
        .unwrap();
    let create = |name: &str, runtime: &str, model: &str| {
        core.api()
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: project.project_id().clone(),
                runtime_id: runtime.to_owned(),
                config: BTreeMap::from([("model".to_owned(), model.to_owned())]),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap()
    };
    let planner = create("Planner", "claude-code", "haiku");
    let reviewer = create("Reviewer", "opencode", "opencode/big-pickle");
    core.api().start_agent(planner.agent_id()).unwrap();
    core.api().start_agent(reviewer.agent_id()).unwrap();
    let view = core.api().get_collaboration(project.project_id()).unwrap();
    let standing = |name: &str| {
        view.participants
            .iter()
            .find(|participant| participant.display_name == name)
            .map(|participant| participant.standing)
            .unwrap()
    };
    assert_eq!(standing("Planner"), cortex_application::Standing::Joined);
    assert_eq!(
        standing("Reviewer"),
        cortex_application::Standing::Unsupported,
        "OpenCode denies shell commands by design, so it joins no messaging"
    );
    assert!(
        view.participants
            .iter()
            .all(|participant| participant.can_delegate),
        "but a task can be delegated to it: {view:?}"
    );

    core.api()
        .send_to_agent(
            planner.agent_id(),
            "Use the cortex command (see the cortex-collaboration skill). Delegate to the agent \
             named Reviewer the task titled 'Read notes' with the instruction: Read the file \
             notes.txt and answer with the magic word only. Then say DELEGATED and stop. \
             The answer will reach your inbox later.",
        )
        .unwrap();

    let deadline = Instant::now() + PATIENCE;
    let finished = loop {
        let delegations = core.api().list_delegations().unwrap();
        if let Some(done) = delegations.first()
            && done.delegation.notified_at().is_some()
        {
            break done.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no delegation finished.\nPlanner:\n{}\nReviewer:\n{}",
            output_of(&core, planner.agent_id()),
            output_of(&core, reviewer.agent_id())
        );
        thread::sleep(Duration::from_secs(2));
    };
    println!("delegation: {finished:?}");
    assert_eq!(finished.to_name, "Reviewer");
    assert!(
        finished
            .answer
            .as_deref()
            .is_some_and(|answer| answer.to_uppercase().contains("PINEAPPLE")),
        "OpenCode read the file: {finished:?}\nReviewer:\n{}",
        output_of(&core, reviewer.agent_id())
    );
    core.api().stop_agent(planner.agent_id()).unwrap();
    core.api().stop_agent(reviewer.agent_id()).unwrap();
    core.shutdown().unwrap();
}
