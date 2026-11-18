//! The short-lived commands of runtime setup (ADR 0015): a CLI's version and
//! sign-in checks, and the official installers of the CLIs.
//!
//! Every command is launched directly, never through `cmd.exe`, with no window
//! and no input (but the lines of its `stdin`, if it has any), in a Job Object
//! of its own: a timeout, a cancel or the end
//! of Cortex ends its whole tree. Arguments are fixed by the adapters and
//! this module; nothing a person types reaches a command line. The output is
//! kept bounded and is never logged here: a sign-in check may name the
//! account.

use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::setup::{
    CommandOutcome, CommandPort, CommandSpec, ExecutableLocator, InstallMethod, KnownFolder,
    in_known_folder,
};

use crate::processes::job;

/// How often a running command is looked at for its end, a timeout or a
/// cancel.
const POLL: Duration = Duration::from_millis(100);
/// How long output may still arrive after the command exited or was ended;
/// a leftover process holding the pipes is then ended with the tree.
const DRAIN_GRACE: Duration = Duration::from_secs(2);
/// The end of each stream that is kept.
/// Sized for `codex debug models`, which prints its whole catalog (~260 KB) as one line.
const MAX_STREAM_BYTES: usize = 512 * 1024;
/// Characters of a line handed to the caller.
const MAX_LINE_CHARS: usize = 400;
/// Bytes kept of one line while it is read; the rest of a longer one is
/// dropped, so output without line ends cannot grow without bound.
const MAX_LINE_BYTES: usize = 512 * 1024;

/// Starts a detached thread named `name` that runs `work`.
type StartThread = fn(&str, Box<dyn FnOnce() + Send>) -> io::Result<()>;

/// The OS's own threads. `thread::spawn` would panic if the OS refused one.
fn os_thread(name: &str, work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(work)
        .map(drop)
}

pub struct SystemCommands {
    locator: Arc<dyn ExecutableLocator>,
    /// Starts the threads that read a command's output; tests replace it with
    /// one the OS refuses.
    start_thread: StartThread,
}

impl SystemCommands {
    /// `locator` finds the installers' tools (winget, Node.js).
    pub fn new(locator: Arc<dyn ExecutableLocator>) -> Self {
        Self {
            locator,
            start_thread: os_thread,
        }
    }

    fn find(&self, name: &str) -> Option<PathBuf> {
        self.locator
            .search_path()
            .into_iter()
            .map(|dir| dir.join(name))
            .find(|candidate| is_launchable(candidate))
    }
}

impl CommandPort for SystemCommands {
    fn run(
        &self,
        spec: &CommandSpec,
        on_line: &mut dyn FnMut(&str),
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<CommandOutcome, CortexError> {
        let mut command = Command::new(&spec.executable);
        command
            .args(&spec.args)
            .envs(spec.environment.iter().map(|(name, value)| (name, value)))
            .current_dir(env::temp_dir())
            .stdin(if spec.stdin.is_empty() {
                Stdio::null()
            } else {
                Stdio::piped()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut tree = Tree::launch(&mut command)
            .map_err(|error| launch_failed(spec, error, correlation_id))?;
        // Kept open until the command ends (see `CommandSpec::stdin`). A
        // command that already left cannot take its input: its own output
        // says why, so a failed write is not an error of its own.
        let mut input = tree.child.stdin.take();
        if let Some(pipe) = input.as_mut() {
            for line in &spec.stdin {
                if writeln!(pipe, "{line}").is_err() {
                    break;
                }
            }
            let _ = pipe.flush();
        }

        let (sender, receiver) = mpsc::channel();
        let start = self.start_thread;
        let readers = [
            tree.child
                .stdout
                .take()
                .map(|out| read_lines(out, Stream::Out, sender.clone(), start)),
            tree.child
                .stderr
                .take()
                .map(|err| read_lines(err, Stream::Err, sender.clone(), start)),
        ];
        drop(sender);
        let mut open = 0;
        for reader in readers.into_iter().flatten() {
            if let Err(error) = reader {
                // Nobody would drain the pipe, and a full one blocks the
                // command: it ends with its tree, and the readers already
                // started see their pipes close.
                tree.end();
                let _ = tree.child.wait();
                return Err(reader_failed(spec, error, correlation_id));
            }
            open += 1;
        }

        let started = Instant::now();
        let mut outcome = CommandOutcome::default();
        let mut stdout = Tail::default();
        let mut stderr = Tail::default();
        let mut ended_by_cortex = false;
        let mut finished_at: Option<Instant> = None;
        while open > 0 {
            match receiver.recv_timeout(POLL) {
                Ok(Some((stream, line))) => {
                    match stream {
                        Stream::Out => stdout.push(&line),
                        Stream::Err => stderr.push(&line),
                    }
                    if !line.trim().is_empty() {
                        on_line(&clip(line.trim()));
                    }
                }
                Ok(None) => open -= 1,
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if !ended_by_cortex {
                if cancel.load(Ordering::SeqCst) {
                    outcome.cancelled = true;
                } else if started.elapsed() >= spec.timeout {
                    outcome.timed_out = true;
                }
                if outcome.cancelled || outcome.timed_out {
                    ended_by_cortex = true;
                    tree.end();
                    finished_at.get_or_insert_with(Instant::now);
                }
            }
            if finished_at.is_none() && matches!(tree.child.try_wait(), Ok(Some(_))) {
                finished_at = Some(Instant::now());
            }
            if finished_at.is_some_and(|at| at.elapsed() >= DRAIN_GRACE) {
                break;
            }
        }
        // Whatever is left of the tree (a helper that kept the pipes open)
        // ends with it.
        tree.end();
        let status = tree.child.wait();
        outcome.exit_code = match status {
            Ok(status) if !ended_by_cortex => status.code(),
            _ => None,
        };
        outcome.stdout = stdout.text();
        outcome.stderr = stderr.text();
        Ok(outcome)
    }

    fn install_command(
        &self,
        method: &InstallMethod,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<CommandSpec, CortexError> {
        let (executable, args, environment): (PathBuf, Vec<String>, Vec<(String, String)>) =
            match method {
                InstallMethod::Winget { package_id } => {
                    let winget = self
                        .find("winget.exe")
                        .or_else(|| {
                            in_known_folder(
                                self.locator.as_ref(),
                                KnownFolder::LocalAppData,
                                &["Microsoft", "WindowsApps", "winget.exe"],
                            )
                            .filter(|candidate| is_launchable(candidate))
                        })
                        .ok_or_else(|| {
                            tool_missing(
                                "winget (Windows Package Manager) was not found",
                                "Install or update \"App Installer\" from the Microsoft Store, then try again, or install the CLI by hand.",
                                correlation_id,
                            )
                        })?;
                    let args = [
                        "install",
                        "--id",
                        package_id,
                        "--exact",
                        "--source",
                        "winget",
                        "--scope",
                        "user",
                        "--no-upgrade",
                        "--silent",
                        "--accept-package-agreements",
                        "--accept-source-agreements",
                        "--disable-interactivity",
                    ];
                    (winget, strings(&args), Vec::new())
                }
                InstallMethod::NpmGlobal { package } => {
                    let node = self.find("node.exe").ok_or_else(|| {
                        tool_missing(
                            "Node.js (node.exe) was not found",
                            "Install Node.js LTS from https://nodejs.org, then try again, or install the CLI by hand.",
                            correlation_id,
                        )
                    })?;
                    let npm_cli = node
                        .parent()
                        .map(|dir| dir.join("node_modules").join("npm").join("bin").join("npm-cli.js"))
                        .filter(|candidate| candidate.is_file())
                        .ok_or_else(|| {
                            tool_missing(
                                "npm was not found beside node.exe",
                                "Reinstall Node.js LTS from https://nodejs.org (it includes npm), then try again.",
                                correlation_id,
                            )
                        })?;
                    let mut args = vec![npm_cli.to_string_lossy().into_owned()];
                    args.extend(strings(&[
                        "install",
                        "--global",
                        package,
                        "--no-fund",
                        "--no-audit",
                    ]));
                    // The package's install scripts call `node`: with Node.js
                    // installed after Cortex started, only this PATH has it.
                    let mut dirs = node
                        .parent()
                        .map(Path::to_path_buf)
                        .into_iter()
                        .collect::<Vec<_>>();
                    dirs.extend(self.locator.search_path());
                    let environment = current_path(dirs).into_iter().collect();
                    (node, args, environment)
                }
                InstallMethod::VendorPowerShell { url, environment } => {
                    if !is_plain_https_url(url) {
                        return Err(CortexError::new(
                            "setup.invalid_installer",
                            ErrorCategory::Internal,
                            format!("The installer address {url} is not a plain https address"),
                            correlation_id,
                        ));
                    }
                    let powershell = windows_powershell().ok_or_else(|| {
                        tool_missing(
                            "Windows PowerShell was not found",
                            "Install the CLI by hand with the command shown.",
                            correlation_id,
                        )
                    })?;
                    let script =
                        format!("$ProgressPreference = 'SilentlyContinue'; irm '{url}' | iex");
                    let args = vec![
                        "-NoLogo".to_owned(),
                        "-NoProfile".to_owned(),
                        "-NonInteractive".to_owned(),
                        "-Command".to_owned(),
                        script,
                    ];
                    let mut environment: Vec<(String, String)> = environment
                        .iter()
                        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                        .collect();
                    environment.extend(current_path(self.locator.search_path()));
                    (powershell, args, environment)
                }
            };
        Ok(CommandSpec {
            executable,
            args,
            environment,
            timeout,
            stdin: Vec::new(),
        })
    }
}

/// `PATH` set to `dirs`, so an installer sees the tools the user has now;
/// `None` when they cannot be joined into one value.
fn current_path(dirs: Vec<PathBuf>) -> Option<(String, String)> {
    let joined = env::join_paths(dirs).ok()?;
    Some(("PATH".to_owned(), joined.into_string().ok()?))
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// A file Windows can launch. `is_file` is false for the app execution
/// aliases in `WindowsApps` (`winget.exe`), which only have link metadata.
fn is_launchable(path: &Path) -> bool {
    path.is_file() || fs::symlink_metadata(path).is_ok_and(|metadata| !metadata.is_dir())
}

/// Only letters, digits and `:/._-` after `https://`: nothing that could end
/// the quoted PowerShell string or start another statement.
fn is_plain_https_url(url: &str) -> bool {
    url.strip_prefix("https://").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':'))
    })
}

fn windows_powershell() -> Option<PathBuf> {
    let root = env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|root| root.is_absolute())
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    Some(
        root.join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe"),
    )
    .filter(|candidate| candidate.is_file())
}

fn clip(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_CHARS) {
        Some((at, _)) => format!("{}…", &line[..at]),
        None => line.to_owned(),
    }
}

#[derive(Debug, Clone, Copy)]
enum Stream {
    Out,
    Err,
}

/// Reads `source` into lines on a thread of its own; `None` ends the stream.
/// A carriage return ends a line as a line feed does, as soon as it arrives,
/// so progress bars come through as they are redrawn. A line keeps at most
/// `MAX_LINE_BYTES`. An error means the thread could not be started.
fn read_lines(
    mut source: impl Read + Send + 'static,
    stream: Stream,
    sender: Sender<Option<(Stream, String)>>,
    start_thread: StartThread,
) -> io::Result<()> {
    let reader = move || {
        let mut lines = LineSplitter::default();
        let mut chunk = [0u8; 4096];
        loop {
            match source.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(read) => {
                    for line in lines.push(&chunk[..read]) {
                        if sender.send(Some((stream, line))).is_err() {
                            return;
                        }
                    }
                }
            }
        }
        if let Some(line) = lines.finish()
            && sender.send(Some((stream, line))).is_err()
        {
            return;
        }
        let _ = sender.send(None);
    };
    start_thread("cortex-command-output", Box::new(reader))
}

/// Splits bytes into lines at `\n` or `\r`, keeping at most
/// `MAX_LINE_BYTES` of each.
#[derive(Default)]
struct LineSplitter {
    line: Vec<u8>,
    /// The last byte ended a line with `\r`: a `\n` right after it is the
    /// same line end.
    after_cr: bool,
}

impl LineSplitter {
    fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        let mut lines = Vec::new();
        for &byte in bytes {
            match byte {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\n' | b'\r' => {
                    lines.push(String::from_utf8_lossy(&self.line).into_owned());
                    self.line.clear();
                    self.after_cr = byte == b'\r';
                }
                _ => {
                    self.after_cr = false;
                    if self.line.len() < MAX_LINE_BYTES {
                        self.line.push(byte);
                    }
                }
            }
        }
        lines
    }

    fn finish(self) -> Option<String> {
        (!self.line.is_empty()).then(|| String::from_utf8_lossy(&self.line).into_owned())
    }
}

/// The last `MAX_STREAM_BYTES` of a stream.
#[derive(Default)]
struct Tail(String);

impl Tail {
    fn push(&mut self, line: &str) {
        self.0.push_str(line);
        self.0.push('\n');
        if self.0.len() > MAX_STREAM_BYTES {
            let mut cut = self.0.len() - MAX_STREAM_BYTES;
            while !self.0.is_char_boundary(cut) {
                cut += 1;
            }
            self.0.drain(..cut);
        }
    }

    fn text(self) -> String {
        self.0
    }
}

/// A launched command and, on Windows, the Job Object that holds its tree.
struct Tree {
    child: Child,
    #[cfg(windows)]
    job: job::Job,
}

impl Tree {
    #[cfg(windows)]
    fn launch(command: &mut Command) -> io::Result<Self> {
        // Created suspended, so no process of the tree runs outside the job.
        job::create_suspended(command);
        let mut child = command.spawn()?;
        let contained = job::Job::new().and_then(|job| {
            job.assign(&child)?;
            job::resume(&child)?;
            Ok(job)
        });
        match contained {
            Ok(job) => Ok(Self { child, job }),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(error)
            }
        }
    }

    #[cfg(not(windows))]
    fn launch(command: &mut Command) -> io::Result<Self> {
        Ok(Self {
            child: command.spawn()?,
        })
    }

    /// Ends the whole tree; ending a tree that already ended does nothing.
    fn end(&mut self) {
        #[cfg(windows)]
        {
            let _ = self.job.terminate(1);
        }
        let _ = self.child.kill();
    }
}

fn launch_failed(
    spec: &CommandSpec,
    error: io::Error,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "setup.launch_failed",
        ErrorCategory::Integration,
        format!("Could not launch {}", spec.executable.display()),
        correlation_id,
    )
    .with_remediation(
        "Check that the file exists and that your antivirus allows it, then try again.",
    )
    .with_cause(error)
}

fn reader_failed(
    spec: &CommandSpec,
    error: io::Error,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "setup.output_not_read",
        ErrorCategory::Integration,
        format!(
            "Could not read the output of {}: the system refused to create a thread",
            spec.executable.display()
        ),
        correlation_id,
    )
    .with_remediation("Close programs to free resources, then try again.")
    .with_cause(error)
}

fn tool_missing(message: &str, remediation: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "setup.tool_missing",
        ErrorCategory::Integration,
        message,
        correlation_id,
    )
    .with_remediation(remediation)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cortex_domain::testing::{FixedLocator, SequentialIds};

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    fn commands(locator: FixedLocator) -> SystemCommands {
        SystemCommands::new(Arc::new(locator))
    }

    #[test]
    fn urls_that_could_escape_the_powershell_string_are_refused() {
        assert!(is_plain_https_url("https://chatgpt.com/codex/install.ps1"));
        assert!(!is_plain_https_url("http://chatgpt.com/install.ps1"));
        assert!(!is_plain_https_url(
            "https://x.invalid/a'; Remove-Item x; '"
        ));
        assert!(!is_plain_https_url("https://x.invalid/a b"));
        assert!(!is_plain_https_url("https://"));
    }

    #[test]
    fn the_winget_install_is_for_the_user_and_unattended() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("winget.exe"), b"").unwrap();
        let spec = commands(FixedLocator::searching([dir.path()]))
            .install_command(
                &InstallMethod::Winget {
                    package_id: "Vendor.Tool",
                },
                Duration::from_secs(60),
                &cid(),
            )
            .unwrap();
        assert_eq!(spec.executable, dir.path().join("winget.exe"));
        assert_eq!(
            spec.args,
            strings(&[
                "install",
                "--id",
                "Vendor.Tool",
                "--exact",
                "--source",
                "winget",
                "--scope",
                "user",
                "--no-upgrade",
                "--silent",
                "--accept-package-agreements",
                "--accept-source-agreements",
                "--disable-interactivity",
            ])
        );
        assert!(spec.environment.is_empty());
        assert_eq!(spec.timeout, Duration::from_secs(60));
    }

    #[test]
    fn a_missing_tool_is_a_structured_error_with_a_remediation() {
        let none = commands(FixedLocator::default());
        for method in [
            InstallMethod::Winget {
                package_id: "Vendor.Tool",
            },
            InstallMethod::NpmGlobal { package: "tool" },
        ] {
            let error = none
                .install_command(&method, Duration::from_secs(1), &cid())
                .unwrap_err();
            assert_eq!(error.code(), "setup.tool_missing", "{method:?}");
            assert!(error.remediation().is_some());
        }
    }

    #[test]
    fn npm_runs_through_node_and_its_own_cli_never_a_shim() {
        let node_dir = tempfile::tempdir().unwrap();
        fs::write(node_dir.path().join("node.exe"), b"").unwrap();
        fs::write(node_dir.path().join("npm.cmd"), b"").unwrap();
        let method = InstallMethod::NpmGlobal {
            package: "opencode-ai",
        };
        let ours = commands(FixedLocator::searching([node_dir.path()]));
        let error = ours
            .install_command(&method, Duration::from_secs(1), &cid())
            .unwrap_err();
        assert!(error.message().contains("npm"), "{}", error.message());

        let bin = node_dir.path().join("node_modules").join("npm").join("bin");
        fs::create_dir_all(&bin).unwrap();
        fs::write(bin.join("npm-cli.js"), b"").unwrap();
        let spec = ours
            .install_command(&method, Duration::from_secs(1), &cid())
            .unwrap();
        assert_eq!(spec.executable, node_dir.path().join("node.exe"));
        assert_eq!(spec.args[0], bin.join("npm-cli.js").to_string_lossy());
        assert_eq!(
            &spec.args[1..],
            strings(&[
                "install",
                "--global",
                "opencode-ai",
                "--no-fund",
                "--no-audit"
            ])
        );
        // node.exe's folder leads the PATH its install scripts see.
        let (name, value) = &spec.environment[0];
        assert_eq!(name, "PATH");
        assert_eq!(
            env::split_paths(value).next(),
            Some(node_dir.path().to_path_buf())
        );
    }

    #[cfg(windows)]
    #[test]
    fn the_vendor_installer_runs_in_powershell_without_profile_or_policy_changes() {
        let spec = commands(FixedLocator::default())
            .install_command(
                &InstallMethod::VendorPowerShell {
                    url: "https://example.invalid/install.ps1",
                    environment: &[("TOOL_NON_INTERACTIVE", "1")],
                },
                Duration::from_secs(5),
                &cid(),
            )
            .unwrap();
        assert!(
            spec.executable
                .ends_with(r"WindowsPowerShell\v1.0\powershell.exe")
        );
        assert_eq!(
            &spec.args[..4],
            strings(&["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"])
        );
        assert!(spec.args[4].ends_with("irm 'https://example.invalid/install.ps1' | iex"));
        assert!(
            !spec
                .args
                .iter()
                .any(|arg| arg.to_lowercase().contains("executionpolicy"))
        );
        assert_eq!(
            spec.environment[0],
            ("TOOL_NON_INTERACTIVE".to_owned(), "1".to_owned())
        );
        assert_eq!(spec.environment[1].0, "PATH");
    }

    #[cfg(windows)]
    fn cmd(script: &str, timeout: Duration) -> CommandSpec {
        // Tests only: production never launches a shell.
        let cmd = PathBuf::from(env::var("SystemRoot").unwrap())
            .join("System32")
            .join("cmd.exe");
        CommandSpec {
            executable: cmd,
            args: strings(&["/d", "/c", script]),
            environment: vec![("CORTEX_SETUP_TEST".to_owned(), "set".to_owned())],
            timeout,
            stdin: Vec::new(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_command_whose_output_cannot_be_read_is_ended_and_reported() {
        fn refused(_name: &str, _work: Box<dyn FnOnce() + Send>) -> io::Result<()> {
            Err(io::Error::other("the OS refused to create a thread"))
        }
        let mut commands = commands(FixedLocator::default());
        commands.start_thread = refused;
        let started = Instant::now();

        let error = commands
            .run(
                &cmd("ping -n 30 127.0.0.1", Duration::from_secs(60)),
                &mut |_| {},
                &AtomicBool::new(false),
                &cid(),
            )
            .unwrap_err();

        assert_eq!(error.code(), "setup.output_not_read");
        assert!(error.remediation().is_some());
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the command was ended, not waited for: {:?}",
            started.elapsed()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_command_reports_its_exit_code_its_streams_and_each_line() {
        let mut lines = Vec::new();
        let outcome = commands(FixedLocator::default())
            .run(
                &cmd(
                    "echo one& echo %CORTEX_SETUP_TEST%& echo two 1>&2& exit /b 3",
                    Duration::from_secs(30),
                ),
                &mut |line| lines.push(line.to_owned()),
                &AtomicBool::new(false),
                &cid(),
            )
            .unwrap();
        assert_eq!(outcome.exit_code, Some(3));
        assert!(!outcome.timed_out && !outcome.cancelled);
        assert_eq!(outcome.stdout.lines().collect::<Vec<_>>(), ["one", "set"]);
        assert_eq!(outcome.stderr.trim(), "two");
        lines.sort();
        assert_eq!(lines, ["one", "set", "two"]);
    }

    #[cfg(windows)]
    #[test]
    fn the_stdin_lines_reach_the_command_and_its_input_stays_open() {
        // The script reads one line, says so, then waits for a second: with
        // its input closed it would read the end of it and go on at once.
        let cancel = AtomicBool::new(false);
        let spec = CommandSpec {
            executable: windows_powershell().unwrap(),
            args: strings(&[
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "$a = [Console]::In.ReadLine(); Write-Output \"got:$a\"; \
                 $b = [Console]::In.ReadLine(); Write-Output \"next:$b\"",
            ]),
            environment: Vec::new(),
            timeout: Duration::from_secs(60),
            stdin: vec!["hello".to_owned()],
        };
        let mut lines = Vec::new();

        let outcome = commands(FixedLocator::default())
            .run(
                &spec,
                &mut |line| {
                    lines.push(line.to_owned());
                    cancel.store(true, Ordering::SeqCst);
                },
                &cancel,
                &cid(),
            )
            .unwrap();

        assert_eq!(lines, ["got:hello"]);
        assert!(outcome.cancelled, "only the cancel ended it: {outcome:?}");
        assert!(!outcome.stdout.contains("next:"), "{outcome:?}");
    }

    #[cfg(windows)]
    #[test]
    fn a_line_longer_than_a_display_line_is_kept_whole_in_the_outcome() {
        // `on_line` gets the clipped line; the outcome keeps the whole one (a caller parses it there).
        let long = "x".repeat(MAX_LINE_CHARS * 2);
        let mut lines = Vec::new();

        let outcome = commands(FixedLocator::default())
            .run(
                &cmd(&format!("echo {long}"), Duration::from_secs(60)),
                &mut |line| lines.push(line.to_owned()),
                &AtomicBool::new(false),
                &cid(),
            )
            .unwrap();

        assert_eq!(lines, [clip(&long)]);
        assert!(outcome.stdout.lines().any(|line| line == long));
    }

    #[cfg(windows)]
    #[test]
    fn a_timeout_ends_the_whole_tree_and_has_no_exit_code() {
        let started = Instant::now();
        // cmd starts ping, a child of its own, which must end too.
        let outcome = commands(FixedLocator::default())
            .run(
                &cmd("ping -n 30 127.0.0.1", Duration::from_millis(400)),
                &mut |_| {},
                &AtomicBool::new(false),
                &cid(),
            )
            .unwrap();
        assert!(outcome.timed_out);
        assert_eq!(outcome.exit_code, None);
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "{:?}",
            started.elapsed()
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_cancel_ends_the_command() {
        let cancel = Arc::new(AtomicBool::new(false));
        let setter = {
            let cancel = Arc::clone(&cancel);
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(300));
                cancel.store(true, Ordering::SeqCst);
            })
        };
        let outcome = commands(FixedLocator::default())
            .run(
                &cmd("ping -n 30 127.0.0.1", Duration::from_secs(60)),
                &mut |_| {},
                &cancel,
                &cid(),
            )
            .unwrap();
        setter.join().unwrap();
        assert!(outcome.cancelled && !outcome.timed_out);
        assert_eq!(outcome.exit_code, None);
    }

    /// The real installers' launchers, asked only for their version: the
    /// winget app execution alias and Windows PowerShell start suspended in
    /// the job, run and report as any command does.
    #[cfg(windows)]
    #[test]
    fn the_installers_launchers_run_in_the_job() {
        let locator = SystemCommands::new(Arc::new(crate::locator::SystemLocator));
        if let Some(winget) = locator.find("winget.exe") {
            let outcome = locator
                .run(
                    &CommandSpec::new(&winget, &["--version"], Duration::from_secs(60)),
                    &mut |_| {},
                    &AtomicBool::new(false),
                    &cid(),
                )
                .unwrap();
            assert_eq!(outcome.exit_code, Some(0), "{outcome:?}");
            assert!(outcome.stdout.trim_start().starts_with('v'), "{outcome:?}");
        }
        let powershell = windows_powershell().unwrap();
        let outcome = locator
            .run(
                &CommandSpec {
                    executable: powershell,
                    args: strings(&[
                        "-NoLogo",
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        "Write-Output \"cortex $env:CORTEX_SETUP_TEST\"; exit 4",
                    ]),
                    environment: vec![("CORTEX_SETUP_TEST".to_owned(), "probe".to_owned())],
                    timeout: Duration::from_secs(60),
                    stdin: Vec::new(),
                },
                &mut |_| {},
                &AtomicBool::new(false),
                &cid(),
            )
            .unwrap();
        assert_eq!(outcome.exit_code, Some(4), "{outcome:?}");
        assert_eq!(outcome.stdout.trim(), "cortex probe");
    }

    #[cfg(windows)]
    #[test]
    fn an_app_execution_alias_counts_as_launchable() {
        // winget.exe in WindowsApps is such an alias, whose `is_file` is false.
        let Some(local) = env::var_os("LOCALAPPDATA") else {
            return;
        };
        let alias = PathBuf::from(local)
            .join("Microsoft")
            .join("WindowsApps")
            .join("winget.exe");
        if fs::symlink_metadata(&alias).is_ok() {
            assert!(is_launchable(&alias));
        }
        assert!(!is_launchable(&env::temp_dir()));
    }

    #[test]
    fn a_missing_executable_is_a_launch_error() {
        let spec = CommandSpec::new(
            Path::new("Z:/cortex/no/such/tool.exe"),
            &[],
            Duration::from_secs(1),
        );
        let error = commands(FixedLocator::default())
            .run(&spec, &mut |_| {}, &AtomicBool::new(false), &cid())
            .unwrap_err();
        assert_eq!(error.code(), "setup.launch_failed");
    }

    #[test]
    fn lines_end_at_cr_or_lf_as_they_arrive_and_stay_bounded() {
        let mut lines = LineSplitter::default();
        assert_eq!(lines.push(b"10%\r20"), ["10%"]);
        assert_eq!(lines.push(b"%\r\ndone\nnext"), ["20%", "done"]);
        assert_eq!(lines.finish().as_deref(), Some("next"));

        let mut long = LineSplitter::default();
        assert!(long.push(&vec![b'x'; MAX_LINE_BYTES * 3]).is_empty());
        let line = long.push(b"\n").pop().unwrap();
        assert_eq!(line.len(), MAX_LINE_BYTES);
        assert_eq!(LineSplitter::default().finish(), None);
    }

    #[test]
    fn only_the_end_of_a_long_stream_is_kept() {
        let mut tail = Tail::default();
        for n in 0..20_000 {
            tail.push(&format!("line {n}"));
        }
        let text = tail.text();
        assert!(text.len() <= MAX_STREAM_BYTES);
        assert!(text.ends_with("line 19999\n"));
        assert_eq!(
            clip(&"é".repeat(MAX_LINE_CHARS + 5)).chars().count(),
            MAX_LINE_CHARS + 1
        );
    }
}
