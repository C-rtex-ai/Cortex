// Release builds are GUI applications without a console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod dto;
mod events;
mod state;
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
use cortex_bootstrap::BootOptions;
use tauri::{Manager, RunEvent, Runtime};

use crate::state::CoreState;

/// The label Tauri gives the window of the configuration.
const MAIN_WINDOW: &str = "main";

/// How long WebView2 may take to open the window. A healthy start takes about
/// a second; a cold one (first profile, antivirus, runtime update) a few
/// seconds more, so this only ever ends a start that is stuck.
const WINDOW_OPEN_TIMEOUT: Duration = Duration::from_secs(60);

/// Desktop entrypoint: starts the Core through the composition root, runs the
/// window until it is closed, then shuts down the Core that runs then (a
/// workspace switch may have replaced the first one, ADR 0017). When the Core
/// cannot start the window still opens, so the UI can show why, and the exit
/// code reports the failure. When the window cannot open the app leaves, also
/// through the shutdown: a Cortex without a window has nothing left to close.
fn main() -> ExitCode {
    let core_state = match cortex_bootstrap::start(BootOptions::default()) {
        Ok(core) => CoreState::running(Arc::new(core), cortex_bootstrap::user_workspace_history()),
        Err(error) => {
            report("Cortex could not start", &error);
            CoreState::unavailable(&error)
        }
    };

    let shutdown_failed = Rc::new(Cell::new(false));
    let (window_state, window_shutdown_failed) = (core_state.clone(), Rc::clone(&shutdown_failed));
    let window_missing = Arc::new(AtomicBool::new(false));
    let setup_window_missing = Arc::clone(&window_missing);
    let guard_state = core_state.clone();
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
            .manage(window_state)
            .invoke_handler(tauri::generate_handler![
                commands::core_status,
                commands::list_workspaces,
                commands::switch_workspace,
                commands::list_projects,
                commands::create_project,
                commands::list_runtimes,
                commands::list_agents,
                commands::get_agent,
                commands::create_agent,
                commands::update_agent_config,
                commands::start_agent,
                commands::stop_agent,
                commands::restart_agent,
                commands::remove_agent,
                commands::list_runtime_models,
                commands::list_processes,
                commands::list_objectives,
                commands::create_objective,
                commands::cancel_task,
                commands::approve_task,
                commands::retry_task,
                commands::cancel_objective,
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
                commands::list_skills,
                commands::set_skill_enabled,
                commands::list_hooks,
                commands::list_behaviors,
                commands::runtime_setup,
                commands::check_runtime_setup,
                commands::install_runtimes,
                commands::cancel_runtime_install,
                commands::finish_runtime_setup,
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
                app.run_return(move |app, event| {
                    // `Exit` is also the last event on Windows logoff/shutdown
                    // (WM_ENDSESSION); the OS ends the process right after it.
                    if let RunEvent::Exit = event {
                        let state = app.state::<CoreState>();
                        state.release_events();
                        if !shutdown(&state) {
                            window_shutdown_failed.set(true);
                        }
                    }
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
    if core_state.has_core() && window_ok && shutdown_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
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
    let (opened, wait) = mpsc::channel();
    let spawned = thread::Builder::new()
        .name("cortex-window-guard".to_owned())
        .spawn(move || {
            if let Err(mpsc::RecvTimeoutError::Timeout) = wait.recv_timeout(timeout) {
                on_timeout();
            }
        });
    if let Err(error) = spawned {
        eprintln!("Cortex could not start its window guard: {error}");
    }
    opened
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

    /// The guard with a `timeout`, and a channel that hears when it fired. A
    /// guard that stays quiet drops its action, which closes the channel.
    fn guard(timeout: Duration) -> (mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (fired, heard) = mpsc::channel();
        let opened = guard_window_opening(timeout, move || {
            let _ = fired.send(());
        });
        (opened, heard)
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
}
