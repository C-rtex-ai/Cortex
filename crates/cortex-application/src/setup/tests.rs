//! Runtime setup over the fake runtimes and the fake command port: no
//! process is launched and no real CLI is touched.

use std::path::Path;
use std::sync::atomic::AtomicUsize;
use std::thread;
use std::time::Instant;

use cortex_domain::lifecycle::CorePhase;
use cortex_domain::ports::SetupRecordRepository;
use cortex_domain::setup::InstallMethod;
use cortex_domain::testing::{FakeAnswer, FakeRuntime, FakeRuntimeRegistry, SequentialIds};

use super::*;
use crate::fixture::Fixture;
use crate::threads::{os_thread, refused_thread};

const TOOL: &str = "tool-a";
const OTHER: &str = "tool-b";
const PLAIN: &str = "plain";

/// Waits until `done` holds, failing after 10 s.
fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(5));
    }
}

/// 0 is signed in, 1 signed out, anything else unknown.
fn read_exit(outcome: &CommandOutcome) -> SignIn {
    match outcome.exit_code {
        Some(0) => SignIn::SignedIn,
        Some(1) => SignIn::SignedOut,
        _ => SignIn::Unknown,
    }
}

fn spec(package_id: &'static str, sign_in_required: bool) -> RuntimeSetup {
    RuntimeSetup {
        install: InstallMethod::Winget { package_id },
        manual_install: "winget install Fake.Tool",
        docs_url: "https://example.invalid/docs",
        version_args: &["--version"],
        probe_environment: &[("TOOL_NO_UPDATE", "1")],
        sign_in: cortex_domain::setup::SignInProbe {
            args: &["auth", "status"],
            read: read_exit,
        },
        sign_in_command: "tool login",
        sign_in_required,
        configured_executable: None,
    }
}

/// Two installable runtimes (`tool-a` needs a sign-in, `tool-b` does not)
/// and one Cortex cannot install.
fn fixture() -> Fixture {
    let fixture = Fixture::with_runtimes(
        FakeRuntimeRegistry::with([TOOL, OTHER]).with_runtime(FakeRuntime::new(PLAIN)),
    );
    fixture
        .runtimes
        .fake(TOOL)
        .set_setup(Some(spec("Fake.ToolA", true)));
    fixture
        .runtimes
        .fake(OTHER)
        .set_setup(Some(spec("Fake.ToolB", false)));
    fixture
}

/// `--version` prints `<runtime> 1.2.3`; the sign-in check exits `sign_in`
/// and names an account; an install makes its runtime healthy, unless
/// `install_exit` says it fails.
fn respond(fixture: &Fixture, sign_in: i32, install_exit: i32) {
    let runtimes = Arc::clone(&fixture.runtimes);
    fixture
        .commands
        .respond(move |spec: &CommandSpec| -> FakeAnswer {
            let ok = |stdout: &str, exit_code: i32| CommandOutcome {
                exit_code: Some(exit_code),
                stdout: stdout.to_owned(),
                ..CommandOutcome::default()
            };
            if spec.args == ["--version"] {
                let name = spec
                    .executable
                    .file_stem()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                return (Vec::new(), Ok(ok(&format!("{name} 1.2.3 (fake)"), 0)));
            }
            if spec.args == ["auth", "status"] {
                return (Vec::new(), Ok(ok("someone@example.invalid", sign_in)));
            }
            // An install: `winget package Fake.ToolA`.
            let lines = vec!["-".to_owned(), "Downloading 40 MB".to_owned()];
            if install_exit == 0 {
                let target = if spec.args[0].ends_with("ToolA") {
                    TOOL
                } else {
                    OTHER
                };
                runtimes.fake(target).set_unavailable(None);
            }
            let outcome = CommandOutcome {
                exit_code: Some(install_exit),
                stderr: "Installer failed: no network\n".to_owned(),
                ..CommandOutcome::default()
            };
            (lines, Ok(outcome))
        });
}

fn view(fixture: &Fixture) -> RuntimeSetupView {
    fixture.api.runtime_setup().unwrap()
}

fn item_of(fixture: &Fixture, runtime_id: &str) -> RuntimeSetupItem {
    view(fixture)
        .runtimes
        .into_iter()
        .find(|item| item.runtime_id == runtime_id)
        .expect("the runtime is listed")
}

/// The item once its first check is over.
fn checked(fixture: &Fixture, runtime_id: &str) -> RuntimeSetupItem {
    wait_until("the check", || {
        let item = item_of(fixture, runtime_id);
        item.status != SetupStatus::Checking && !item.checking
    });
    item_of(fixture, runtime_id)
}

fn task_ended(fixture: &Fixture, runtime_id: &str) -> InstallTaskView {
    wait_until("the install job", || !view(fixture).installing);
    item_of(fixture, runtime_id).task.expect("an install task")
}

#[test]
fn a_signed_in_cli_is_ready_with_its_version_and_executable() {
    let fixture = fixture();
    respond(&fixture, 0, 0);

    let item = checked(&fixture, TOOL);

    assert_eq!(item.status, SetupStatus::Ready);
    assert_eq!(item.version.as_deref(), Some("1.2.3"));
    assert_eq!(item.executable, Some(PathBuf::from("tool-a.exe")));
    assert!(item.checked_at.is_some());
    assert!(
        !item.can_install,
        "an installed CLI is never installed again"
    );
    assert_eq!(item.sign_in_command, Some("tool login"));
    // The checks ask the CLI not to update itself.
    let probes: Vec<_> = fixture
        .commands
        .runs()
        .into_iter()
        .filter(|spec| spec.executable.as_path() == Path::new("tool-a.exe"))
        .collect();
    assert_eq!(probes.len(), 2);
    assert!(
        probes
            .iter()
            .all(|spec| spec.environment == [("TOOL_NO_UPDATE".to_owned(), "1".to_owned())])
    );
    let install = item.install.unwrap();
    assert_eq!(
        (install.method, install.source.as_str()),
        ("winget", "winget package Fake.ToolA")
    );
    // The sign-in answer named an account: it is nowhere in the logs.
    assert!(
        fixture
            .log
            .records()
            .iter()
            .all(|record| !format!("{record:?}").contains("someone@example.invalid"))
    );
}

#[test]
fn finding_the_executable_is_not_enough_to_be_ready() {
    let fixture = fixture();
    respond(&fixture, 1, 0);

    let required = checked(&fixture, TOOL);
    assert_eq!(required.status, SetupStatus::SignInRequired);
    assert!(required.remediation.unwrap().contains("`tool login`"));

    let optional = checked(&fixture, OTHER);
    assert_eq!(
        optional.status,
        SetupStatus::Limited,
        "sign-in is optional for tool-b"
    );

    respond(&fixture, 7, 0);
    fixture.api.check_runtime_setup().unwrap();
    wait_until("the second check", || {
        item_of(&fixture, TOOL).status == SetupStatus::Installed
    });
    assert!(
        item_of(&fixture, TOOL)
            .message
            .unwrap()
            .contains("could not tell")
    );
}

#[test]
fn a_cli_that_does_not_answer_its_version_is_unavailable_and_not_offered_for_install() {
    let fixture = fixture();
    fixture.commands.respond(|_| {
        (
            Vec::new(),
            Ok(CommandOutcome {
                exit_code: Some(-1_978_335_212),
                stderr: "broken\n".to_owned(),
                ..CommandOutcome::default()
            }),
        )
    });

    let item = checked(&fixture, TOOL);

    assert_eq!(item.status, SetupStatus::Unavailable);
    assert!(!item.can_install);
    let message = item.message.unwrap();
    assert!(message.contains("tool-a.exe --version"), "{message}");
    assert!(message.contains("0x8A150014: broken"), "{message}");
    assert!(
        item.remediation
            .unwrap()
            .contains("winget install Fake.Tool")
    );
}

#[test]
fn a_missing_cli_is_offered_for_install_and_a_runtime_without_setup_is_not() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("tool-a.exe was not found"));

    let missing = checked(&fixture, TOOL);
    assert_eq!(missing.status, SetupStatus::NotInstalled);
    assert!(missing.can_install);
    assert_eq!(missing.message.as_deref(), Some("tool-a.exe was not found"));

    let plain = checked(&fixture, PLAIN);
    assert_eq!(plain.install, None);
    assert!(!plain.can_install);
    assert_eq!(plain.status, SetupStatus::Installed);
    assert!(
        fixture
            .commands
            .runs()
            .iter()
            .all(|spec| spec.executable.as_path() != Path::new("plain.exe")),
        "nothing is asked of a runtime without setup"
    );
}

#[test]
fn an_install_installs_only_what_is_missing_and_verifies_it() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));

    fixture
        .api
        .install_runtimes(&[TOOL.to_owned(), OTHER.to_owned(), TOOL.to_owned()])
        .unwrap();

    let installed = task_ended(&fixture, TOOL);
    assert_eq!(installed.state, InstallState::Installed);
    assert_eq!(
        installed.message.as_deref(),
        Some("Fake tool-a 1.2.3 is installed.")
    );
    assert!(installed.ended_at.is_some());
    let kept = item_of(&fixture, OTHER).task.unwrap();
    assert_eq!(kept.state, InstallState::AlreadyInstalled);
    assert!(kept.message.unwrap().contains("kept it as it is"));

    let installs = fixture.commands.installs();
    assert_eq!(installs.len(), 1, "an existing CLI is never reinstalled");
    assert_eq!(installs[0].args, ["winget package Fake.ToolA"]);
    assert_eq!(installs[0].timeout, INSTALL_TIMEOUT);
    assert_eq!(item_of(&fixture, TOOL).status, SetupStatus::Ready);

    // The runtimes' health follows, so the Agents screen sees the new CLI.
    wait_until("the health refresh", || {
        fixture.api.list_runtimes().unwrap().iter().any(|view| {
            view.runtime_id == TOOL && view.health.state == crate::HealthState::Available
        })
    });
    let finished: Vec<_> = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "setup.install_finished")
        .collect();
    assert_eq!(finished.len(), 2);
}

#[test]
fn a_failed_install_says_why_and_how_to_install_by_hand() {
    let fixture = fixture();
    respond(&fixture, 0, 3);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));

    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();

    let failed = task_ended(&fixture, TOOL);
    assert_eq!(failed.state, InstallState::Failed);
    assert_eq!(
        failed.message.as_deref(),
        Some("The installer ended with code 3: Installer failed: no network")
    );
    let remediation = failed.remediation.unwrap();
    assert!(remediation.contains("winget install Fake.Tool"));
    assert!(remediation.contains("`runtimes.tool-a.executable`"));
    assert_eq!(item_of(&fixture, TOOL).status, SetupStatus::NotInstalled);
    assert!(item_of(&fixture, TOOL).can_install, "it can be retried");
}

#[test]
fn a_missing_installer_tool_fails_with_the_manual_command() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture.commands.set_tools_missing(true);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));

    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();

    let failed = task_ended(&fixture, TOOL);
    assert_eq!(failed.state, InstallState::Failed);
    assert!(failed.message.unwrap().contains("was not found"));
    assert!(
        failed
            .remediation
            .unwrap()
            .contains("winget install Fake.Tool")
    );
    assert!(fixture.commands.installs().is_empty());
}

#[test]
fn a_cli_that_is_there_but_broken_is_never_replaced() {
    let fixture = fixture();
    fixture.commands.respond(|spec| {
        let exit_code = if spec.args == ["--version"] { 1 } else { 0 };
        (
            Vec::new(),
            Ok(CommandOutcome {
                exit_code: Some(exit_code),
                ..CommandOutcome::default()
            }),
        )
    });

    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();

    let failed = task_ended(&fixture, TOOL);
    assert_eq!(failed.state, InstallState::Failed);
    assert!(
        failed
            .message
            .unwrap()
            .contains("does not replace an existing installation")
    );
    assert!(fixture.commands.installs().is_empty());
}

#[test]
fn nothing_is_installed_over_a_path_set_in_config_json() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    let mut configured = spec("Fake.ToolA", true);
    configured.configured_executable = Some(PathBuf::from("D:/tools/tool-a.exe"));
    fixture.runtimes.fake(TOOL).set_setup(Some(configured));
    fixture.runtimes.fake(TOOL).set_unavailable(Some(
        "The configured executable D:/tools/tool-a.exe does not exist",
    ));

    assert!(!checked(&fixture, TOOL).can_install);
    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();

    let failed = task_ended(&fixture, TOOL);
    assert_eq!(failed.state, InstallState::Failed);
    assert!(
        failed
            .message
            .unwrap()
            .contains("does not install over a path set in config.json")
    );
    assert!(
        failed
            .remediation
            .unwrap()
            .contains("`runtimes.tool-a.executable`")
    );
    assert!(fixture.commands.installs().is_empty());
}

#[test]
fn a_cancel_stops_the_installer_and_skips_the_rest() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));
    fixture
        .runtimes
        .fake(OTHER)
        .set_unavailable(Some("not found"));
    fixture.commands.hold_installs(true);

    fixture
        .api
        .install_runtimes(&[TOOL.to_owned(), OTHER.to_owned()])
        .unwrap();
    wait_until("the installer to start", || {
        item_of(&fixture, TOOL).task.unwrap().state == InstallState::Installing
    });
    assert_eq!(
        item_of(&fixture, OTHER).task.unwrap().state,
        InstallState::Queued
    );
    let refused = fixture
        .api
        .install_runtimes(&[OTHER.to_owned()])
        .unwrap_err();
    assert_eq!(refused.code(), "setup.busy");
    assert!(
        !item_of(&fixture, OTHER).can_install,
        "nothing is offered while a job runs"
    );

    fixture.api.cancel_runtime_install().unwrap();

    assert_eq!(task_ended(&fixture, TOOL).state, InstallState::Cancelled);
    assert_eq!(
        item_of(&fixture, OTHER).task.unwrap().state,
        InstallState::Cancelled
    );
    assert_eq!(fixture.commands.installs().len(), 1);
    // A cancel without a job does nothing.
    fixture.api.cancel_runtime_install().unwrap();
}

#[test]
fn only_registered_runtimes_with_a_setup_can_be_installed() {
    let fixture = fixture();
    for (ids, code) in [
        (vec!["nope".to_owned()], "setup.unknown_runtime"),
        (vec![PLAIN.to_owned()], "setup.unknown_runtime"),
        (vec!["Not A Slug".to_owned()], "setup.unknown_runtime"),
        (Vec::new(), "setup.nothing_selected"),
    ] {
        let error = fixture.api.install_runtimes(&ids).unwrap_err();
        assert_eq!(error.code(), code, "{ids:?}");
    }
    assert!(!view(&fixture).installing);
}

#[test]
fn the_first_run_is_offered_until_finished_or_once_an_agent_exists() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    assert!(view(&fixture).first_run);

    fixture.api.finish_runtime_setup().unwrap();
    assert!(!view(&fixture).first_run);
    let first = fixture.setup_record.finished_at(&cid()).unwrap();
    fixture.clock.advance(5_000);
    fixture.api.finish_runtime_setup().unwrap();
    assert_eq!(fixture.setup_record.finished_at(&cid()).unwrap(), first);

    let existing = self::fixture();
    existing.agent_on(TOOL);
    assert!(
        !view(&existing).first_run,
        "someone who already has agents is not set up again"
    );
}

#[test]
fn shutting_down_cancels_the_job_and_refuses_new_ones() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));
    fixture.commands.hold_installs(true);
    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();
    wait_until("the installer to start", || {
        item_of(&fixture, TOOL).task.unwrap().state == InstallState::Installing
    });

    fixture
        .api
        .advance_lifecycle(CorePhase::Draining, &cid())
        .unwrap();

    // Draining waited for the job, which the cancel ended.
    assert!(!view(&fixture).installing);
    assert_eq!(
        item_of(&fixture, TOOL).task.unwrap().state,
        InstallState::Cancelled
    );
    let refused = fixture
        .api
        .install_runtimes(&[TOOL.to_owned()])
        .unwrap_err();
    assert_eq!(refused.code(), "core.not_ready");
}

#[test]
fn a_path_set_in_config_json_that_does_not_exist_is_unavailable_not_offered() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    let mut configured = spec("Fake.ToolA", true);
    configured.configured_executable = Some(PathBuf::from("D:/tools/tool-a.exe"));
    fixture.runtimes.fake(TOOL).set_setup(Some(configured));
    fixture.runtimes.fake(TOOL).set_unavailable(Some(
        "The configured executable D:/tools/tool-a.exe does not exist",
    ));

    let item = checked(&fixture, TOOL);

    assert_eq!(item.status, SetupStatus::Unavailable);
    assert!(!item.can_install);
    assert!(
        item.remediation
            .unwrap()
            .contains("Fix or remove `runtimes.tool-a.executable`")
    );
}

#[test]
fn a_cancel_while_verifying_ends_the_task_cancelled_and_records_nothing() {
    let fixture = fixture();
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));
    let installed = Arc::new(AtomicBool::new(false));
    {
        let runtimes = Arc::clone(&fixture.runtimes);
        let installed = Arc::clone(&installed);
        fixture
            .commands
            .respond(move |spec: &CommandSpec| -> FakeAnswer {
                let mut outcome = CommandOutcome {
                    exit_code: Some(0),
                    ..CommandOutcome::default()
                };
                if spec.executable.to_string_lossy().ends_with("-installer") {
                    runtimes.fake(TOOL).set_unavailable(None);
                    installed.store(true, Ordering::SeqCst);
                } else if installed.load(Ordering::SeqCst) {
                    // The first start after the install is slow, and the user cancels it.
                    outcome = CommandOutcome {
                        cancelled: true,
                        ..CommandOutcome::default()
                    };
                }
                (Vec::new(), Ok(outcome))
            });
    }

    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();

    let task = task_ended(&fixture, TOOL);
    assert_eq!(task.state, InstallState::Cancelled);
    assert!(task.message.unwrap().contains("after its installer ended"));
    // The check before the install stays: the cancelled one taught nothing.
    assert_eq!(item_of(&fixture, TOOL).status, SetupStatus::NotInstalled);
}

#[test]
fn a_check_whose_thread_the_os_refuses_leaves_the_runtime_free_for_the_next_check() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture.api.runtime_setup.set_spawn(refused_thread);

    let item = item_of(&fixture, TOOL);

    assert!(!item.checking, "a check that never started is not running");
    assert_eq!(item.status, SetupStatus::Unavailable);
    assert!(item.message.unwrap().contains("refused to create a thread"));
    assert!(item.remediation.is_some());
    let refusals: Vec<_> = fixture
        .log
        .records()
        .into_iter()
        .filter(|record| record.event == "setup.check_not_started")
        .collect();
    assert_eq!(refusals.len(), 3, "one per registered runtime");
    item_of(&fixture, TOOL);
    assert_eq!(
        fixture
            .log
            .records()
            .iter()
            .filter(|record| record.event == "setup.check_not_started")
            .count(),
        3,
        "looking again does not ask the OS for another thread"
    );

    fixture.api.runtime_setup.set_spawn(os_thread);
    fixture.api.check_runtime_setup().unwrap();
    assert_eq!(checked(&fixture, TOOL).status, SetupStatus::Ready);
}

#[test]
fn an_install_whose_thread_the_os_refuses_fails_its_tasks_and_frees_the_job() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    checked(&fixture, TOOL);
    fixture
        .runtimes
        .fake(TOOL)
        .set_unavailable(Some("not found"));
    fixture.api.runtime_setup.set_spawn(refused_thread);

    let error = fixture
        .api
        .install_runtimes(&[TOOL.to_owned()])
        .unwrap_err();

    assert_eq!(error.code(), "setup.thread_not_started");
    assert!(error.remediation().is_some());
    assert!(
        !view(&fixture).installing,
        "no job is left holding the board"
    );
    let task = item_of(&fixture, TOOL).task.expect("an install task");
    assert_eq!(task.state, InstallState::Failed);
    assert!(fixture.commands.installs().is_empty());
    assert!(
        fixture
            .log
            .records()
            .iter()
            .any(|record| record.event == "setup.install_not_started")
    );

    // The board accepts the next job.
    fixture.api.runtime_setup.set_spawn(os_thread);
    fixture.api.install_runtimes(&[TOOL.to_owned()]).unwrap();
    assert_eq!(task_ended(&fixture, TOOL).state, InstallState::Installed);
}

#[test]
fn checking_again_never_overlaps_a_running_check() {
    let fixture = fixture();
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    {
        let (running, peak) = (Arc::clone(&running), Arc::clone(&peak));
        fixture.commands.respond(move |spec| {
            if spec.executable.as_path() == Path::new("tool-a.exe") && spec.args == ["--version"] {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(40));
                running.fetch_sub(1, Ordering::SeqCst);
            }
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(0),
                    ..CommandOutcome::default()
                }),
            )
        });
    }
    for _ in 0..4 {
        fixture.api.check_runtime_setup().unwrap();
    }
    checked(&fixture, TOOL);
    assert_eq!(peak.load(Ordering::SeqCst), 1);
}

#[test]
fn an_unreadable_setup_record_never_disables_the_screen() {
    let fixture = fixture();
    respond(&fixture, 0, 0);
    fixture.setup_record.set_unreadable(true);

    let view = fixture.api.runtime_setup().unwrap();

    assert!(
        !view.first_run,
        "an unreadable record does not offer the first run"
    );
    assert_eq!(view.runtimes.len(), 3);
    assert!(
        fixture
            .log
            .records()
            .iter()
            .any(|record| record.event == "setup.record_unreadable")
    );
}

#[test]
fn an_older_check_never_overwrites_a_newer_one() {
    let check = |at: i64| Check {
        at: Timestamp::from_unix_millis(at),
        found: Found::Answering {
            executable: None,
            version: None,
            sign_in: SignIn::Unknown,
        },
    };
    let mut entry = Entry::default();
    record(&mut entry, 2, check(20));
    record(&mut entry, 1, check(10));
    assert_eq!(
        entry.check.as_ref().unwrap().1.at,
        Timestamp::from_unix_millis(20)
    );
    record(&mut entry, 3, check(30));
    assert_eq!(
        entry.check.as_ref().unwrap().1.at,
        Timestamp::from_unix_millis(30)
    );
}

#[test]
fn checks_of_one_runtime_never_overlap() {
    let fixture = fixture();
    let running = Arc::new(AtomicUsize::new(0));
    let peak = Arc::new(AtomicUsize::new(0));
    {
        let (running, peak) = (Arc::clone(&running), Arc::clone(&peak));
        fixture.commands.respond(move |spec| {
            if spec.executable.as_path() == Path::new("tool-a.exe") && spec.args == ["--version"] {
                let now = running.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(30));
                running.fetch_sub(1, Ordering::SeqCst);
            }
            (
                Vec::new(),
                Ok(CommandOutcome {
                    exit_code: Some(0),
                    ..CommandOutcome::default()
                }),
            )
        });
    }
    for _ in 0..5 {
        let _ = view(&fixture);
    }
    checked(&fixture, TOOL);
    assert_eq!(peak.load(Ordering::SeqCst), 1);
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("test"))
}
