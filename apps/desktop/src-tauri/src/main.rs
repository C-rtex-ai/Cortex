// Release builds are GUI applications without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod cli_hooks;
mod commands;
mod dto;
mod events;
mod instance;
mod state;
mod voice;
#[cfg(test)]
mod test_support;

use std::cell::Cell;
use std::error::Error;
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use cortex_application::CortexError;
use cortex_bootstrap::{BootOptions, WindowStep};
use tauri::{Manager, RunEvent, Runtime, WindowEvent};

use crate::state::CoreState;

/// The label Tauri gives the window of the configuration.
const MAIN_WINDOW: &str = "main";

/// How long WebView2 may take to open the window. A healthy start takes about
/// a second; a cold one (first profile, antivirus, runtime update) a few
/// seconds more, so this only ever ends a start that is stuck.
const WINDOW_OPEN_TIMEOUT: Duration = Duration::from_secs(60);

/// How long the app may take to exit after its main window was asked to close.
/// A healthy close takes well under a second even on a loaded machine; this
/// only ever ends one whose `Destroyed` event never came (QA F-02, 2026-10-22:
/// the window gone, the process alive).
const WINDOW_CLOSE_TIMEOUT: Duration = Duration::from_secs(10);

/// How long the process may take to end once the Core stopped. Returning from
/// `main` ends it at once; this only ever ends one that lingers (QA B-02: a
/// closed Cortex stayed alive without a window until a CLI it ran ended).
const EXIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Desktop entrypoint: starts the Core through the composition root, runs the
/// window until it is closed, then shuts down the Core that runs then (a
/// workspace switch may have replaced the first one, ADR 0017). When the Core
/// cannot start the window still opens, so the UI can show why, and the exit
/// code reports the failure. When the window cannot open the app leaves, also
/// through the shutdown: a Cortex without a window has nothing left to close.
fn main() -> ExitCode {
    // The installer's "Local Whisper" option (WIT-48): install, then leave.
    if std::env::args().skip(1).any(|arg| arg == "--install-whisper") {
        return voice::install_for_installer();
    }
    // The uninstaller gives the CLIs their own status lines back (QA B-01).
    if std::env::args().skip(1).any(|arg| arg == "--release-status-lines") {
        return match cortex_bootstrap::release_status_lines() {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                report("Cortex could not give the status lines back", &error);
                ExitCode::FAILURE
            }
        };
    }
    // A Cortex closing right now still holds its WebView2: this start's window
    // would not open (QA B-02).
    instance::wait_for_closing(instance::CLOSING_WAIT);
    let history = cortex_bootstrap::user_workspace_history();
    // The default workspace of Settings (S13.1), else the default data
    // directory; one that does not start is reported and skipped. A workspace
    // another Cortex runs brings that one's window forward instead (QA B-08).
    let preferred = history
        .as_ref()
        .and_then(|history| cortex_bootstrap::preferences_beside(history).load().ok())
        .and_then(|preferences| preferences.default_workspace);
    let started = match preferred {
        Some(data_dir) => match start_or_focus(BootOptions {
            data_dir: Some(data_dir),
        }) {
            None => return ExitCode::SUCCESS,
            Some(Err(error)) => {
                report(
                    "Cortex could not open the default workspace of Settings",
                    &error,
                );
                match start_or_focus(BootOptions::default()) {
                    None => return ExitCode::SUCCESS,
                    Some(started) => started,
                }
            }
            Some(started) => started,
        },
        None => match start_or_focus(BootOptions::default()) {
            None => return ExitCode::SUCCESS,
            Some(started) => started,
        },
    };
    let core_state = match started {
        Ok(core) => CoreState::running(Arc::new(core), history),
        Err(error) => {
            report("Cortex could not start", &error);
            CoreState::unavailable(&error, history)
        }
    };

    let shutdown_failed = Rc::new(Cell::new(false));
    let (window_state, window_shutdown_failed) = (core_state.clone(), Rc::clone(&shutdown_failed));
    let window_missing = Arc::new(AtomicBool::new(false));
    let setup_window_missing = Arc::clone(&window_missing);
    let guard_state = core_state.clone();
    let close_state = core_state.clone();
    // Armed before the event loop; the `setup` hook disarms it (see there).
    // Not armed without the WebView2 runtime: a release build then shows
    // Tauri's own dialog (with the download link) from inside that call, and
    // it stays up as long as the user reads it. The hook ends the app after.
    let window_opened = tauri::webview_version().is_ok().then(|| {
        guard_window_opening(WINDOW_OPEN_TIMEOUT, move || {
            eprintln!("Cortex could not open its window: WebView2 did not finish starting");
            guard_state.window_unavailable();
            shutdown(&guard_state);
            std::process::exit(1);
        })
    });
    // Tauri reports a window whose configuration cannot be built by panicking
    // inside its event loop; catching the unwind lets the Core still drain and
    // stop. A window its runtime fails to create is another matter (see the
    // `setup` hook).
    let window = panic::catch_unwind(AssertUnwindSafe(|| {
        tauri::Builder::default()
            .plugin(tauri_plugin_dialog::init())
            .manage(window_state)
            .manage(voice::VoiceState::default())
            .invoke_handler(tauri::generate_handler![
                commands::core_status,
                commands::beta_access_token,
                commands::store_beta_access_token,
                commands::feedback_invitation_due,
                commands::record_feedback_submitted,
                commands::list_workspaces,
                commands::switch_workspace,
                commands::list_projects,
                commands::create_project,
                commands::list_code_graphs,
                commands::refresh_code_graph,
                commands::ponytail_status,
                commands::install_ponytail,
                commands::browser_view,
                commands::install_browser,
                commands::close_browser_session,
                commands::list_agent_conversations,
                commands::read_agent_conversation,
                commands::list_runtimes,
                commands::list_cli_accounts,
                commands::add_cli_account,
                commands::sign_in_cli_account,
                commands::remove_cli_account,
                commands::set_cli_account_enabled,
                commands::select_cli_account,
                commands::pin_cli_account,
                commands::refresh_cli_accounts,
                commands::set_cli_account_settings,
                commands::list_agents,
                commands::get_agent,
                commands::create_agent,
                commands::update_agent_config,
                commands::start_agent,
                commands::stop_agent,
                commands::restart_agent,
                commands::pause_agent,
                commands::resume_agent,
                commands::remove_agent,
                commands::list_runtime_models,
                commands::list_processes,
                commands::list_objectives,
                commands::create_objective,
                commands::list_conversations,
                commands::create_conversation,
                commands::propose_objective,
                commands::list_proposals,
                commands::edit_proposal,
                commands::approve_proposal,
                commands::reject_proposal,
                commands::cancel_task,
                commands::approve_task,
                commands::retry_task,
                commands::cancel_objective,
                commands::pause_objective,
                commands::resume_objective,
                commands::reassign_task,
                commands::send_to_agent,
                commands::agent_output,
                commands::agent_terminal,
                commands::read_terminal,
                commands::write_terminal,
                commands::resize_terminal,
                commands::list_pending_authorizations,
                commands::decide_authorization,
                commands::list_mcp_clients,
                commands::revoke_mcp_client,
                commands::reset_configuration,
                commands::local_token_status,
                commands::set_local_token_enabled,
                commands::regenerate_local_token,
                commands::reveal_local_token,
                commands::list_skills,
                commands::set_skill_enabled,
                commands::inspect_project,
                commands::set_project_instruction,
                commands::remove_project,
                commands::get_collaboration,
                commands::read_group,
                commands::post_to_group,
                voice::speech_status,
                voice::install_whisper,
                voice::transcribe_voice,
                voice::start_dictation,
                voice::stop_dictation,
                voice::cancel_dictation,
                voice::save_voice_clip,
                voice::read_voice_clip,
                commands::search_project_files,
                commands::set_collaboration,
                commands::list_hooks,
                commands::list_behaviors,
                commands::set_behavior_enabled,
                commands::save_behavior,
                commands::remove_behavior,
                commands::list_cli_hooks,
                commands::set_cli_hook_enabled,
                commands::remove_cli_hook,
                commands::runtime_setup,
                commands::usage_snapshot,
                commands::refresh_usage,
                commands::check_runtime_setup,
                commands::install_runtimes,
                commands::cancel_runtime_install,
                commands::finish_runtime_setup,
                commands::get_settings,
                commands::update_settings,
                commands::list_approvals,
                commands::decide_approval,
                commands::list_snapshots,
                commands::restore_snapshots,
                commands::get_yolo,
                commands::set_yolo,
                commands::get_preferences,
                commands::update_preferences,
                commands::get_onboarding,
                commands::update_onboarding,
                commands::open_logs_folder,
                commands::open_download_url,
                commands::account_status,
                commands::account_avatar,
                commands::sign_in,
                commands::cancel_sign_in,
                commands::link_identity,
                commands::unlink_identity,
                commands::sign_out,
                commands::github_status,
                commands::github_begin_connect,
                commands::github_finish_connect,
                commands::github_cancel,
                commands::github_open_page,
                commands::github_disconnect,
                commands::github_repositories,
                commands::github_branches,
                commands::project_github,
                commands::set_project_github_link,
                commands::clear_project_github_link,
                commands::repository_changes,
                commands::repository_history,
                commands::repository_diff,
            ])
            .setup(move |app| {
                // Tauri runs this hook on the event loop's first event, right
                // after it asked the runtime for the window. A WebView2 that
                // never answers keeps the loop inside that call, so the hook
                // never runs and the guard exits the app (QA F-02, `profile`
                // case). One that fails fast is only logged by the runtime
                // (Tauri has no logger here): the loop then runs with no
                // window, nothing ever asks it to exit and the Core never
                // drains. Leave through the normal exit instead.
                if let Some(opened) = &window_opened {
                    let _ = opened.send(());
                }
                if !window_is_open(app) {
                    eprintln!(
                        "Cortex could not open its window: the WebView2 runtime did not create it"
                    );
                    setup_window_missing.store(true, Ordering::SeqCst);
                    app.state::<CoreState>().window_unavailable();
                    app.handle().exit(1);
                    return Ok(());
                }
                app.state::<CoreState>()
                    .forward_events(app.handle().clone());
                Ok(())
            })
            .build(tauri::generate_context!())
            .map(|app| {
                // Armed by the first close request of the main window, ended by
                // `Exit`, where the Core drains. The app leaves only when the
                // runtime tells it the last window is destroyed; if that never
                // comes, this is what ends it.
                let mut closing: Option<mpsc::Sender<()>> = None;
                app.run_return(move |app, event| match event {
                    RunEvent::WindowEvent {
                        label,
                        event: WindowEvent::CloseRequested { .. },
                        ..
                    } => {
                        let state = app.state::<CoreState>();
                        state.window_step(WindowStep::CloseRequested, Some(&label));
                        if label == MAIN_WINDOW {
                            instance::mark_closing();
                            closing.get_or_insert_with(|| {
                                let state = close_state.clone();
                                guard_window_closing(WINDOW_CLOSE_TIMEOUT, move || {
                                    eprintln!(
                                        "Cortex closed its window but the app did not exit: leaving"
                                    );
                                    state.window_close_stalled(
                                        u32::try_from(WINDOW_CLOSE_TIMEOUT.as_secs())
                                            .unwrap_or(u32::MAX),
                                    );
                                    shutdown(&state);
                                    std::process::exit(1);
                                })
                            });
                        }
                    }
                    RunEvent::WindowEvent {
                        label,
                        event: WindowEvent::Destroyed,
                        ..
                    } => {
                        let state = app.state::<CoreState>();
                        state.window_step(WindowStep::Destroyed, Some(&label));
                    }
                    RunEvent::ExitRequested { .. } => {
                        let state = app.state::<CoreState>();
                        state.window_step(WindowStep::ExitRequested, None);
                    }
                    // `Exit` is also the last event on Windows logoff/shutdown
                    // (WM_ENDSESSION); the OS ends the process right after it.
                    RunEvent::Exit => {
                        instance::mark_closing();
                        // Before the drain, which may take longer than the guard.
                        closing = None;
                        let state = app.state::<CoreState>();
                        state.release_events();
                        if !shutdown(&state) {
                            window_shutdown_failed.set(true);
                        }
                    }
                    _ => {}
                })
            })
    }));
    let window_ok = match window {
        // `exit(1)` reaches the event loop as a plain exit, with code 0.
        Ok(Ok(exit_code)) => exit_code == 0 && !window_missing.load(Ordering::SeqCst),
        Ok(Err(error)) => {
            eprintln!("Cortex could not open its window: {error}");
            false
        }
        Err(_) => {
            eprintln!("Cortex could not open its window (see the panic message above)");
            false
        }
    };

    // Idempotent: a no-op when the `Exit` event already shut the Core down.
    let shutdown_ok = shutdown(&core_state) && !shutdown_failed.get();
    let code = u8::from(!(core_state.has_core() && window_ok && shutdown_ok));
    // Never disarmed: when `main` returns the process ends, and the guard with it.
    std::mem::forget(guard_deadline("cortex-exit-guard", EXIT_TIMEOUT, move || {
        eprintln!("Cortex stopped but the process did not end: leaving");
        std::process::exit(i32::from(code));
    }));
    ExitCode::from(code)
}

/// Starts the Core, or, when another Cortex runs that data directory, brings
/// its window forward and answers `None` (QA B-08). Without such a window the
/// error stands, and the window of this start says why.
fn start_or_focus(
    options: BootOptions,
) -> Option<Result<cortex_bootstrap::RunningCore, CortexError>> {
    match cortex_bootstrap::start(options) {
        Err(error)
            if error.code() == "instance.already_running" && instance::focus_running_window() =>
        {
            None
        }
        started => Some(started),
    }
}

/// Whether the runtime really created the main window. Tauri registers a window
/// before its runtime builds it, so the registry always has it; only the
/// runtime answers a question about it when it exists.
fn window_is_open<R: Runtime, M: Manager<R>>(manager: &M) -> bool {
    manager
        .get_webview_window(MAIN_WINDOW)
        .is_some_and(|window| window.is_visible().is_ok())
}

/// Runs `on_timeout` on its own thread unless the returned sender is used (or
/// dropped) within `timeout`. The window opens inside the event loop's first
/// event, and a WebView2 that never finishes starting blocks it there with the
/// loop's own thread: nothing it is asked to do, a close included, gets past it.
fn guard_window_opening(
    timeout: Duration,
    on_timeout: impl FnOnce() + Send + 'static,
) -> mpsc::Sender<()> {
    guard_deadline("cortex-window-guard", timeout, on_timeout)
}

/// Runs `on_timeout` on its own thread unless the returned sender is used (or
/// dropped) within `timeout`. Armed when the main window is asked to close; the
/// `Exit` event drops the sender. In the failure it guards against, the loop is
/// idle (no window is left for it to wait on), so nothing inside it can end the
/// app.
fn guard_window_closing(
    timeout: Duration,
    on_timeout: impl FnOnce() + Send + 'static,
) -> mpsc::Sender<()> {
    guard_deadline("cortex-window-close-guard", timeout, on_timeout)
}

fn guard_deadline(
    name: &str,
    timeout: Duration,
    on_timeout: impl FnOnce() + Send + 'static,
) -> mpsc::Sender<()> {
    let (done, wait) = mpsc::channel();
    let spawned = thread::Builder::new().name(name.to_owned()).spawn(move || {
        if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(timeout) {
            on_timeout();
        }
    });
    if let Err(error) = spawned {
        eprintln!("Cortex could not start {name}: {error}");
    }
    done
}

fn shutdown(state: &CoreState) -> bool {
    match state.shutdown() {
        Ok(()) => true,
        Err(error) => {
            report("Cortex did not shut down cleanly", &error);
            false
        }
    }
}

fn report(context: &str, error: &CortexError) {
    eprintln!("{context}: {error}");
    if let Some(remediation) = error.remediation() {
        eprintln!("  remediation: {remediation}");
    }
    let mut cause = error.source();
    while let Some(current) = cause {
        eprintln!("  cause: {current}");
        cause = current.source();
    }
    eprintln!("  correlation_id: {}", error.correlation_id());
}

#[cfg(test)]
mod tests {
    use tauri::{WebviewUrl, WebviewWindowBuilder};

    use super::*;

    // The mock runtime answers every question about a window it has, so the
    // case of a window the real runtime failed to build (registered in Tauri,
    // unknown to the runtime) is the binary test's: tests/window_failure.rs.
    #[test]
    fn a_window_that_was_never_created_is_not_open() {
        let app = tauri::test::mock_app();
        assert!(!window_is_open(&app));
    }

    #[test]
    fn a_window_the_runtime_created_is_open() {
        let app = tauri::test::mock_app();
        WebviewWindowBuilder::new(&app, MAIN_WINDOW, WebviewUrl::default())
            .build()
            .unwrap();
        assert!(window_is_open(&app));
    }

    /// A guard armed with `arm` and a `timeout`, and a channel that hears when
    /// it fired. A guard that stays quiet drops its action, which closes the
    /// channel.
    fn armed(
        arm: impl FnOnce(Duration, Box<dyn FnOnce() + Send>) -> mpsc::Sender<()>,
        timeout: Duration,
    ) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (fired, heard) = mpsc::channel();
        let done = arm(
            timeout,
            Box::new(move || {
                let _ = fired.send(());
            }),
        );
        (done, heard)
    }

    fn guard(timeout: Duration) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        armed(guard_window_opening, timeout)
    }

    fn close_guard(timeout: Duration) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        armed(guard_window_closing, timeout)
    }

    #[test]
    fn the_guard_fires_when_the_window_never_opens() {
        let (opened, heard) = guard(Duration::from_millis(50));
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)), Ok(()));
        drop(opened);
    }

    #[test]
    fn the_guard_stays_quiet_once_the_window_opened() {
        let (opened, heard) = guard(Duration::from_millis(300));
        opened.send(()).unwrap();
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn the_guard_stays_quiet_when_the_hook_ends_without_a_word() {
        // A setup hook that is dropped (or fails) drops its sender: the
        // app is already on its way out through another path.
        let (opened, heard) = guard(Duration::from_millis(300));
        drop(opened);
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn the_close_guard_fires_when_the_app_does_not_exit_after_the_close() {
        let (closing, heard) = close_guard(Duration::from_millis(50));
        assert_eq!(heard.recv_timeout(Duration::from_secs(10)), Ok(()));
        drop(closing);
    }

    #[test]
    fn the_close_guard_stays_quiet_once_the_app_exits() {
        // `Exit` drops the sender before the drain, however long that takes.
        let (closing, heard) = close_guard(Duration::from_millis(300));
        drop(closing);
        assert_eq!(
            heard.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
    }
}
