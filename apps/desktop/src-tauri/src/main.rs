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
use std::sync::Arc;

use cortex_application::CortexError;
use cortex_bootstrap::BootOptions;
use tauri::{Manager, RunEvent};

use crate::state::CoreState;

/// Desktop entrypoint: starts the Core through the composition root, runs the
/// window until it is closed, then shuts down the Core that runs then (a
/// workspace switch may have replaced the first one, ADR 0017). When the Core
/// cannot start the window still opens, so the UI can show why, and the exit
/// code reports the failure.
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
    // Tauri reports a window that cannot be created by panicking inside its
    // event loop; catching the unwind lets the Core still drain and stop.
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
            .setup(|app| {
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
        Ok(Ok(exit_code)) => exit_code == 0,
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
