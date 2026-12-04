//! What one desktop process says to the next one, apart from the data
//! directory lock of the Core: that it is closing (QA B-02), and where its
//! window is (QA B-08).

use std::time::Duration;

/// How long a start waits for a Cortex that is closing to exit. A close takes
/// well under a second; the drain of running Agents can take a few more.
pub const CLOSING_WAIT: Duration = Duration::from_secs(20);

/// Says, until this process ends, that it is closing. A start that opened its
/// window while the previous process still had its WebView2 got none, and left
/// without a word (QA B-02). Idempotent.
pub fn mark_closing() {
    #[cfg(windows)]
    windows::mark_closing();
}

/// Waits up to `timeout` for a Cortex that is closing to exit; returns at once
/// when none is.
pub fn wait_for_closing(timeout: Duration) {
    #[cfg(windows)]
    windows::wait_for_closing(timeout);
    #[cfg(not(windows))]
    let _ = timeout;
}

/// Brings the window of the Cortex that runs already to the front; `false`
/// when there is none to show (QA B-08: a second start opened a window that
/// only said Cortex was running).
pub fn focus_running_window() -> bool {
    #[cfg(windows)]
    return windows::focus_running_window();
    #[cfg(not(windows))]
    false
}

#[cfg(windows)]
mod windows {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::path::PathBuf;
    use std::ptr;
    use std::sync::Once;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::{
        CloseHandle, FALSE, HWND, LPARAM, TRUE, WAIT_ABANDONED, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{
        CreateMutexW, OpenMutexW, OpenProcess, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW, ReleaseMutex,
        SYNCHRONIZATION_SYNCHRONIZE, WaitForSingleObject,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    /// Per Windows session, like the WebView2 profile it guards.
    const CLOSING_MUTEX: &str = "Local\\Cortex.Desktop.Closing";
    /// The title of the main window (`tauri.conf.json`).
    const WINDOW_TITLE: &str = "Cortex";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    pub(super) fn mark_closing() {
        static MARKED: Once = Once::new();
        MARKED.call_once(|| {
            let name = wide(CLOSING_MUTEX);
            // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
            // The handle is never closed: the mutex is owned until the process ends.
            let _handle = unsafe { CreateMutexW(ptr::null(), TRUE, name.as_ptr()) };
        });
    }

    pub(super) fn wait_for_closing(timeout: Duration) {
        let name = wide(CLOSING_MUTEX);
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call.
        let handle = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, FALSE, name.as_ptr()) };
        if handle.is_null() {
            return;
        }
        let millis = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX);
        // SAFETY: `handle` is the open mutex above, closed once below.
        unsafe {
            let waited = WaitForSingleObject(handle, millis);
            // Abandoned is the usual case: the closing process ended holding it.
            if waited == WAIT_OBJECT_0 || waited == WAIT_ABANDONED {
                ReleaseMutex(handle);
            }
            CloseHandle(handle);
        }
    }

    /// What the search of the windows looks for, and what it found.
    struct Search {
        exe_name: OsString,
        own_pid: u32,
        found: HWND,
    }

    pub(super) fn focus_running_window() -> bool {
        let Some(exe_name) = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.file_name().map(|name| name.to_ascii_lowercase()))
        else {
            return false;
        };
        let mut search = Search {
            exe_name,
            own_pid: std::process::id(),
            found: ptr::null_mut(),
        };
        // SAFETY: `search` outlives the enumeration, which calls `visit` with it.
        unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
        if search.found.is_null() {
            return false;
        }
        // SAFETY: a window handle from the enumeration; a stale one only fails.
        unsafe {
            ShowWindow(
                search.found,
                if IsIconic(search.found) != 0 { SW_RESTORE } else { SW_SHOW },
            );
            SetForegroundWindow(search.found) != 0
        }
    }

    /// Stops at a top-level window titled `WINDOW_TITLE` of another process of
    /// this executable.
    unsafe extern "system" fn visit(window: HWND, search: LPARAM) -> i32 {
        // SAFETY: `search` is the `Search` that `focus_running_window` passed.
        let search = unsafe { &mut *(search as *mut Search) };
        let mut pid = 0;
        // SAFETY: plain queries of a window handle the enumeration gave.
        let candidate = unsafe {
            IsWindowVisible(window) != 0 || IsIconic(window) != 0
        } && title(window).as_deref() == Some(WINDOW_TITLE)
            && unsafe { GetWindowThreadProcessId(window, &mut pid) } != 0
            && pid != search.own_pid
            && image_name(pid).is_some_and(|name| name == search.exe_name);
        if candidate {
            search.found = window;
            return FALSE;
        }
        TRUE
    }

    fn title(window: HWND) -> Option<String> {
        let mut buffer = [0u16; 64];
        // SAFETY: the buffer and its length match.
        let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
        (length > 0).then(|| String::from_utf16_lossy(&buffer[..length as usize]))
    }

    /// The lowercase file name of the executable of `pid`.
    fn image_name(pid: u32) -> Option<OsString> {
        // SAFETY: the handle is checked, and closed once below.
        let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
        if process.is_null() {
            return None;
        }
        let mut buffer = vec![0u16; 1024];
        let mut length = buffer.len() as u32;
        // SAFETY: `length` is the buffer's size on the way in, the path's on the way out.
        let read = unsafe {
            let read = QueryFullProcessImageNameW(
                process,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &mut length,
            );
            CloseHandle(process);
            read
        };
        if read == 0 {
            return None;
        }
        let path = PathBuf::from(OsString::from_wide(&buffer[..length as usize]));
        path.file_name().map(|name| name.to_ascii_lowercase())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_start_waits_for_a_closing_cortex_only_while_it_runs() {
        // No Cortex closes: the start does not wait.
        let started = std::time::Instant::now();
        wait_for_closing(Duration::from_secs(5));
        assert!(started.elapsed() < Duration::from_secs(1));

        // One closes on another thread, which ends 300 ms later: the start waits for that.
        let closing = std::thread::spawn(|| {
            mark_closing();
            std::thread::sleep(Duration::from_millis(300));
        });
        std::thread::sleep(Duration::from_millis(100));
        let started = std::time::Instant::now();
        wait_for_closing(Duration::from_secs(5));
        let waited = started.elapsed();
        closing.join().unwrap();
        assert!(waited >= Duration::from_millis(100), "{waited:?}");
        assert!(waited < Duration::from_secs(4), "{waited:?}");
    }
}
