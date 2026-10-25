//! The explicit Windows compatibility layer for batch files (ADR 0020,
//! Decisão 3). Windows runs a `.cmd` or `.bat` file only through `cmd.exe`,
//! whose parsing is not the C runtime's that `Command::args` quotes for, so
//! the Process Manager is never handed a batch file directly. This layer, and
//! only it, builds the `cmd.exe` invocation:
//!
//! - the interpreter is the system's own `cmd.exe`, by absolute path from
//!   `GetSystemDirectoryW`, never `%ComSpec%` nor a `PATH` lookup;
//! - `/d` (no AutoRun from the registry), `/v:off` (no delayed expansion) and
//!   `/s /c "…"` with the whole line in one pair of quotes;
//! - the script path quoted, and each argument quoted when it has a blank;
//! - no interpolated input: the arguments come only from the configuration,
//!   which refused at boot every character that would let `cmd.exe` expand,
//!   redirect, chain or group (`" % ! ^ & | < > ( )`). They are checked again
//!   here, so the line is safe whoever calls it.

use std::io;
use std::path::{Path, PathBuf};

use cortex_domain::verification::UNSAFE_ARGUMENT_CHARS;

/// Whether `path` names a batch file, which only `cmd.exe` runs.
pub fn is_batch_file(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        })
}

/// The line after `cmd.exe` that runs `script` with `args`, or why it cannot
/// be built safely.
pub fn command_line(script: &Path, args: &[String]) -> Result<String, String> {
    let script = script
        .to_str()
        .ok_or_else(|| "the path of the script is not valid Unicode".to_owned())?;
    if !Path::new(script).is_absolute() {
        return Err("the path of the script must be absolute".to_owned());
    }
    // Inside quotes `cmd.exe` still expands `%…%` and ends the quote at `"`.
    if script.contains(['"', '%']) || script.chars().any(char::is_control) {
        return Err(format!(
            "the path of the script, {script}, contains `\"`, `%` or a control character"
        ));
    }
    let mut line = format!("/d /v:off /s /c \"\"{script}\"");
    for (index, argument) in args.iter().enumerate() {
        if argument.is_empty()
            || argument.contains(UNSAFE_ARGUMENT_CHARS)
            || argument.chars().any(char::is_control)
        {
            return Err(format!(
                "argument {} is empty or contains a character cmd.exe would interpret",
                index + 1
            ));
        }
        line.push(' ');
        if argument.contains([' ', '\t']) {
            line.push('"');
            line.push_str(argument);
            line.push('"');
        } else {
            line.push_str(argument);
        }
    }
    line.push('"');
    Ok(line)
}

/// The system's own `cmd.exe`.
#[cfg(windows)]
pub fn system_cmd() -> io::Result<PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;

    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;

    let mut buffer = vec![0_u16; 260];
    loop {
        let capacity = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer is valid for `capacity` UTF-16 units; the call
        // writes at most that many and returns the length written, or the
        // size it needs when the buffer is too small, or 0 on failure.
        let written = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), capacity) };
        let written = usize::try_from(written).unwrap_or(usize::MAX);
        if written == 0 {
            return Err(io::Error::last_os_error());
        }
        if written < buffer.len() {
            buffer.truncate(written);
            let system = PathBuf::from(OsString::from_wide(&buffer));
            return Ok(system.join("cmd.exe"));
        }
        buffer.resize(written + 1, 0);
    }
}

#[cfg(not(windows))]
pub fn system_cmd() -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "batch files are a Windows concept",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_owned()).collect()
    }

    #[test]
    fn only_cmd_and_bat_files_are_batch_files() {
        assert!(is_batch_file(Path::new("C:\\nodejs\\npm.cmd")));
        assert!(is_batch_file(Path::new("C:\\tools\\RUN.BAT")));
        assert!(!is_batch_file(Path::new("C:\\tools\\node.exe")));
        assert!(!is_batch_file(Path::new("C:\\tools\\npm")));
        assert!(!is_batch_file(Path::new("C:\\tools\\script.ps1")));
    }

    #[test]
    fn the_line_quotes_the_script_and_each_argument_with_a_blank() {
        let line = command_line(
            Path::new("C:\\Program Files (x86)\\nodejs\\npm.cmd"),
            &args(&["run", "a test", "--grep=slug"]),
        )
        .unwrap();
        assert_eq!(
            line,
            "/d /v:off /s /c \"\"C:\\Program Files (x86)\\nodejs\\npm.cmd\" run \"a test\" --grep=slug\""
        );
        assert_eq!(
            command_line(Path::new("C:\\nodejs\\npm.cmd"), &[]).unwrap(),
            "/d /v:off /s /c \"\"C:\\nodejs\\npm.cmd\"\""
        );
    }

    #[test]
    fn anything_cmd_would_interpret_is_refused() {
        let script = Path::new("C:\\nodejs\\npm.cmd");
        for argument in [
            "%PATH%", "!x!", "a&b", "a|b", "a>b", "a<b", "a^b", "(x)", "\"x\"", "",
        ] {
            assert!(
                command_line(script, &args(&[argument])).is_err(),
                "{argument:?} must be refused"
            );
        }
        for path in [
            "C:\\100%\\npm.cmd",
            "C:\\a\"b\\npm.cmd",
            "npm.cmd",
            "relative\\npm.cmd",
        ] {
            assert!(command_line(Path::new(path), &[]).is_err(), "{path}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn the_interpreter_is_the_system_cmd() {
        let cmd = system_cmd().unwrap();
        assert!(cmd.is_absolute(), "{}", cmd.display());
        assert!(cmd.is_file(), "{}", cmd.display());
        assert!(
            cmd.to_string_lossy()
                .to_ascii_lowercase()
                .ends_with("\\system32\\cmd.exe"),
            "{}",
            cmd.display()
        );
    }
}
