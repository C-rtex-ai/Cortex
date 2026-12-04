use std::time::{Duration, Instant};

use cortex_domain::ponytail::{HookState, Integration, Mechanism, PonytailReport};
use cortex_domain::setup::{CommandOutcome, CommandSpec};
use cortex_domain::testing::FakeRuntimeRegistry;

use super::*;
use crate::fixture::Fixture;

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn fixture() -> Fixture {
    Fixture::with_runtimes(FakeRuntimeRegistry::with(["claude-code", "codex", "cursor"]))
}

fn integration(runtime_id: &'static str, installed: bool, hooks: HookState) -> Integration {
    Integration {
        runtime_id,
        mechanism: Mechanism::Plugin,
        installed,
        enabled: installed,
        version: installed.then(|| "5.3.3".to_owned()),
        hooks,
        problem: None,
        scopes: Vec::new(),
        manual_install: "by hand",
        can_install: true,
    }
}

fn set_report(fixture: &Fixture, integrations: Vec<Integration>) {
    *fixture.ponytail.report.lock().unwrap() = Some(PonytailReport {
        integrations,
        active_mode: Some("full".to_owned()),
        default_mode: "full".to_owned(),
        ledger: Default::default(),
    });
}

/// The status once the setup checks of every runtime are over.
fn status(fixture: &Fixture) -> PonytailView {
    let mut view = None;
    wait_until("the runtimes are checked", || {
        let checked = fixture.api.ponytail_status().unwrap();
        let done = checked.runtimes.iter().all(|runtime| {
            fixture.api.runtime_setup().unwrap().runtimes.iter().any(|item| {
                item.runtime_id == runtime.integration.runtime_id && !item.checking
            })
        });
        view = Some(checked);
        done
    });
    fixture.api.ponytail_status().unwrap()
}

#[test]
fn the_state_covers_the_runtimes_whose_cli_is_here() {
    let fixture = fixture();
    set_report(
        &fixture,
        vec![
            integration("claude-code", true, HookState::Active),
            integration("codex", true, HookState::Untrusted),
            integration("cursor", false, HookState::None),
        ],
    );
    let view = status(&fixture);
    assert_eq!(view.version, PONYTAIL_VERSION);
    assert!(view.runtimes.iter().all(|runtime| runtime.present));
    assert_eq!(view.state, PonytailState::Incomplete);
    assert_eq!(view.active_mode.as_deref(), Some("full"));

    // Codex's hooks trusted and Cursor's CLI gone: everything here works.
    fixture.runtimes.fake("cursor").set_unavailable(Some("no cursor"));
    fixture.api.check_runtime_setup().unwrap();
    set_report(
        &fixture,
        vec![
            integration("claude-code", true, HookState::Active),
            integration("codex", true, HookState::Active),
            integration("cursor", false, HookState::None),
        ],
    );
    let view = status(&fixture);
    assert!(!view.runtimes[2].present);
    assert_eq!(view.state, PonytailState::Working);
}

#[test]
fn a_file_that_cannot_be_read_is_an_integration_error_and_nothing_is_not_installed() {
    let fixture = fixture();
    set_report(&fixture, vec![integration("claude-code", false, HookState::None)]);
    assert_eq!(status(&fixture).state, PonytailState::NotInstalled);
    let mut broken = integration("claude-code", false, HookState::None);
    broken.problem = Some("settings.json is not valid JSON".to_owned());
    set_report(&fixture, vec![broken]);
    assert_eq!(status(&fixture).state, PonytailState::IntegrationError);
}

#[test]
fn an_install_runs_the_runtime_commands_in_order_as_the_setup_job() {
    let fixture = fixture();
    set_report(
        &fixture,
        vec![
            integration("claude-code", false, HookState::None),
            integration("codex", false, HookState::None),
        ],
    );
    let step =|args: &[&str]| CommandSpec::new(std::path::Path::new("x"), args, Duration::from_secs(1));
    fixture.ponytail.commands.lock().unwrap().insert(
        "claude-code".to_owned(),
        vec![step(&["plugin", "marketplace", "add", "DietrichGebert/ponytail"]), step(&["plugin", "install", "ponytail@ponytail"])],
    );
    fixture.ponytail.commands.lock().unwrap().insert("codex".to_owned(), vec![step(&["plugin", "add", "ponytail@ponytail"])]);
    fixture.commands.respond(|spec| {
        let failing = spec.args.contains(&"add".to_owned()) && spec.executable.ends_with("codex.exe");
        (
            vec!["working".to_owned()],
            Ok(CommandOutcome {
                exit_code: Some(if failing { 1 } else { 0 }),
                stderr: if failing { "marketplace not found".to_owned() } else { String::new() },
                ..CommandOutcome::default()
            }),
        )
    });

    fixture
        .api
        .install_ponytail(&["claude-code".to_owned(), "codex".to_owned()])
        .unwrap();
    wait_until("the job ends", || !fixture.api.ponytail_status().unwrap().installing);
    let runs: Vec<(String, String)> = fixture
        .commands
        .runs()
        .iter()
        .map(|run| (run.executable.display().to_string(), run.args.join(" ")))
        .filter(|(_, args)| args.starts_with("plugin"))
        .collect();
    assert_eq!(
        runs,
        [
            ("claude-code.exe".to_owned(), "plugin marketplace add DietrichGebert/ponytail".to_owned()),
            ("claude-code.exe".to_owned(), "plugin install ponytail@ponytail".to_owned()),
            ("codex.exe".to_owned(), "plugin add ponytail@ponytail".to_owned()),
        ]
    );
    let view = fixture.api.ponytail_status().unwrap();
    let task = |runtime_id: &str| {
        view.runtimes
            .iter()
            .find(|runtime| runtime.integration.runtime_id == runtime_id)
            .and_then(|runtime| runtime.task.clone())
    };
    assert_eq!(task("claude-code").unwrap().state, "installed");
    let failed = task("codex").unwrap();
    assert_eq!(failed.state, "failed");
    assert!(failed.message.unwrap().contains("marketplace not found"));
    assert_eq!(view.state, PonytailState::IntegrationError);
}

#[test]
fn a_runtime_cortex_cannot_install_for_is_refused_before_any_job() {
    let fixture = fixture();
    let error = fixture.api.install_ponytail(&["cursor".to_owned()]).unwrap_err();
    assert_eq!(error.code(), "ponytail.not_installable");
    let error = fixture.api.install_ponytail(&["nope".to_owned()]).unwrap_err();
    assert_eq!(error.code(), "ponytail.not_installable");
    assert_eq!(fixture.api.install_ponytail(&[]).unwrap_err().code(), "ponytail.nothing_selected");
    assert!(fixture.commands.runs().iter().all(|run| !run.args.join(" ").starts_with("plugin")));
}
