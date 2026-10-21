//! The Windows pseudoconsole (ConPTY) under the Process Manager (ADR 0006): the
//! pseudoconsole itself with the two pipes that feed it, and the process
//! created inside it. Only the Process Manager uses it, and it owns the
//! policy (job, record, threads, events); this module wraps the OS calls.
//!
//! The child gets the pseudoconsole and nothing else of Cortex: it is created
//! without handle inheritance and with its standard handles explicitly
//! invalid, so that a Cortex whose own standard handles are redirected (a test
//! runner, a service) never leaks them into the CLI.

/// The handle of a process, borrowed for one call: whoever passes it keeps the
/// process open meanwhile, which the type states instead of a raw handle's
/// convention. It cannot outlive the `Process` it came from.
#[cfg(windows)]
pub(crate) type Handle<'a> = std::os::windows::io::BorrowedHandle<'a>;

/// There is no process handle outside Windows (no `Process` exists there).
#[cfg(not(windows))]
pub(crate) type Handle<'a> = std::marker::PhantomData<&'a ()>;

#[cfg(windows)]
pub(crate) use os::{Console, Process};

#[cfg(not(windows))]
pub(crate) use stub::{Console, Process};

#[cfg(windows)]
mod os {
    use std::ffi::{OsStr, OsString, c_void};
    use std::fs::File;
    use std::io;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsHandle, AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use std::ptr;
    use std::sync::{Mutex, MutexGuard, PoisonError};

    use cortex_domain::terminal::TerminalSize;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Console::{
        COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
    };
    use windows_sys::Win32::System::Pipes::CreatePipe;
    use windows_sys::Win32::System::Threading::{
        CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW,
        DeleteProcThreadAttributeList, EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, INFINITE,
        InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
        PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, PROCESS_INFORMATION, ResumeThread,
        STARTF_USESTDHANDLES, STARTUPINFOEXW, STARTUPINFOW, TerminateProcess,
        UpdateProcThreadAttribute, WaitForSingleObject,
    };

    use super::Handle;

    /// Buffer of each pipe of a pseudoconsole.
    const PIPE_BUFFER_BYTES: u32 = 64 * 1024;
    /// Exit code of a process that never ran.
    const DISCARDED_EXIT_CODE: u32 = 1;

    /// A pseudoconsole. Closing it is the cooperative end of its process: the
    /// console host tells the process that its console is closing. Closed once,
    /// by whoever gets there first, or when dropped.
    pub(crate) struct Console {
        /// `None` once closed. Held while the console is resized or used to
        /// create a process, so a close never frees what is in use.
        handle: Mutex<Option<HPCON>>,
    }

    impl Console {
        /// Creates a pseudoconsole of `size`. Returns it with the pipe its
        /// input is written to and the pipe its output is read from; the ends
        /// the console host uses are closed here, so the output ends when the
        /// console is closed.
        pub(crate) fn create(size: TerminalSize) -> io::Result<(Self, File, File)> {
            let (input_read, input_write) = pipe()?;
            let (output_read, output_write) = pipe()?;
            let mut console: HPCON = 0;
            // SAFETY: both handles are valid pipe ends; the console host
            // duplicates them, so closing ours afterwards is what the API
            // documents.
            let created = unsafe {
                CreatePseudoConsole(
                    coord(size),
                    input_read.as_raw_handle(),
                    output_write.as_raw_handle(),
                    0,
                    &mut console,
                )
            };
            if created < 0 {
                return Err(io::Error::other(format!(
                    "CreatePseudoConsole failed with HRESULT {created:#010x}"
                )));
            }
            Ok((
                Self {
                    handle: Mutex::new(Some(console)),
                },
                File::from(input_write),
                File::from(output_read),
            ))
        }

        /// Creates `executable` with `args` in the console and in
        /// `working_dir`, suspended; it inherits Cortex's environment, with
        /// `environment` added (names and values the caller validated), and
        /// none of its handles. The command line is quoted for the MSVC
        /// runtime.
        pub(crate) fn spawn_suspended(
            &self,
            executable: &Path,
            args: &[String],
            working_dir: &Path,
            environment: &[(&str, &str)],
        ) -> io::Result<Process> {
            let guard = lock(&self.handle);
            let console = guard
                .as_ref()
                .copied()
                .ok_or_else(|| io::Error::other("the pseudoconsole is closed"))?;
            let application = wide(executable.as_os_str())?;
            let directory = wide(working_dir.as_os_str())?;
            let mut command = command_line(executable, args)?;
            let block = environment_block(std::env::vars_os().collect(), environment);
            let mut attributes = AttributeList::new(console)?;
            let startup = STARTUPINFOEXW {
                StartupInfo: STARTUPINFOW {
                    cb: size_of::<STARTUPINFOEXW>() as u32,
                    dwFlags: STARTF_USESTDHANDLES,
                    hStdInput: INVALID_HANDLE_VALUE,
                    hStdOutput: INVALID_HANDLE_VALUE,
                    hStdError: INVALID_HANDLE_VALUE,
                    ..Default::default()
                },
                lpAttributeList: attributes.as_ptr(),
            };
            let mut created = PROCESS_INFORMATION::default();
            // SAFETY: every pointer is valid for the call; the strings and the
            // environment block are NUL-terminated as the call requires; the
            // attribute list holds the console, which the lock keeps open;
            // handles are not inherited. The standard handles are
            // `INVALID_HANDLE_VALUE` with `STARTF_USESTDHANDLES` and no
            // inheritance on purpose (module docs): the child gets the
            // pseudoconsole and none of Cortex's handles.
            let ok = unsafe {
                CreateProcessW(
                    application.as_ptr(),
                    command.as_mut_ptr(),
                    ptr::null(),
                    ptr::null(),
                    0,
                    EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
                    block
                        .as_ref()
                        .map_or(ptr::null(), |block| block.as_ptr().cast::<c_void>()),
                    directory.as_ptr(),
                    ptr::from_ref(&startup).cast(),
                    &mut created,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the call returned two new handles nobody else owns.
            let (process, thread) = unsafe {
                (
                    OwnedHandle::from_raw_handle(created.hProcess),
                    OwnedHandle::from_raw_handle(created.hThread),
                )
            };
            Ok(Process {
                process,
                thread,
                pid: created.dwProcessId,
            })
        }

        /// Gives the console a new size; the process is told by the console
        /// host. An error once the console is closed.
        pub(crate) fn resize(&self, size: TerminalSize) -> io::Result<()> {
            let guard = lock(&self.handle);
            let console = guard
                .as_ref()
                .copied()
                .ok_or_else(|| io::Error::other("the pseudoconsole is closed"))?;
            // SAFETY: `console` is open: closing needs the lock held here.
            let resized = unsafe { ResizePseudoConsole(console, coord(size)) };
            if resized < 0 {
                return Err(io::Error::other(format!(
                    "ResizePseudoConsole failed with HRESULT {resized:#010x}"
                )));
            }
            Ok(())
        }

        /// Closes the console. It may block until the output pipe is drained,
        /// so the caller is never the thread that reads it. A console that is
        /// closed or being closed returns at once.
        pub(crate) fn close(&self) {
            let console = lock(&self.handle).take();
            if let Some(console) = console {
                // SAFETY: taken out of the lock, so this is the only close.
                unsafe { ClosePseudoConsole(console) };
            }
        }
    }

    impl Drop for Console {
        fn drop(&mut self) {
            self.close();
        }
    }

    /// The main process of a console, created suspended.
    pub(crate) struct Process {
        process: OwnedHandle,
        thread: OwnedHandle,
        pid: u32,
    }

    impl Process {
        pub(crate) fn pid(&self) -> u32 {
            self.pid
        }

        pub(crate) fn handle(&self) -> Handle<'_> {
            self.process.as_handle()
        }

        /// Lets the suspended process run.
        pub(crate) fn resume(&self) -> io::Result<()> {
            // SAFETY: the thread handle is valid and has resume access.
            if unsafe { ResumeThread(self.thread.as_raw_handle()) } == u32::MAX {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        /// Blocks until the process ends; its exit code.
        pub(crate) fn wait(&self) -> Option<i32> {
            // SAFETY: the process handle is valid and has synchronize access.
            if unsafe { WaitForSingleObject(self.process.as_raw_handle(), INFINITE) } != 0 {
                return None;
            }
            let mut code = 0;
            // SAFETY: the handle has query access and `code` is valid.
            let queried = unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) };
            (queried != 0).then_some(code as i32)
        }

        /// Ends a process that never became a managed one, and waits for it.
        pub(crate) fn discard(&self) {
            // SAFETY: the process handle is valid and has terminate access (it
            // is the handle `CreateProcessW` returned). The result is not read:
            // a failure means the process is already ending, which is what
            // `wait` below waits for.
            unsafe { TerminateProcess(self.process.as_raw_handle(), DISCARDED_EXIT_CODE) };
            self.wait();
        }
    }

    /// The attribute list that gives a new process its console, freed on drop.
    struct AttributeList {
        /// Aligned storage of the list, which the OS lays out.
        storage: Vec<usize>,
    }

    impl AttributeList {
        fn new(console: HPCON) -> io::Result<Self> {
            let mut bytes = 0;
            // SAFETY: asking for the size with a null list is how the API
            // works; it reports ERROR_INSUFFICIENT_BUFFER and sets `bytes`.
            unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut bytes) };
            if bytes == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut list = Self {
                storage: vec![0; bytes.div_ceil(size_of::<usize>())],
            };
            // SAFETY: the storage is at least `bytes` long and pointer-aligned.
            if unsafe { InitializeProcThreadAttributeList(list.as_ptr(), 1, 0, &mut bytes) } == 0 {
                // Not initialized: there is nothing to delete.
                list.storage.clear();
                return Err(io::Error::last_os_error());
            }
            // SAFETY: the list is initialized; the console handle is itself the
            // attribute value, as the pseudoconsole attribute requires.
            let set = unsafe {
                UpdateProcThreadAttribute(
                    list.as_ptr(),
                    0,
                    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
                    console as *const c_void,
                    size_of::<HPCON>(),
                    ptr::null_mut(),
                    ptr::null(),
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(list)
        }

        fn as_ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
            self.storage.as_mut_ptr().cast()
        }
    }

    impl Drop for AttributeList {
        fn drop(&mut self) {
            if !self.storage.is_empty() {
                // SAFETY: the list was initialized and is deleted once.
                unsafe { DeleteProcThreadAttributeList(self.as_ptr()) };
            }
        }
    }

    // The console takes 16-bit coordinates. This keeps the bounds of
    // `TerminalSize` inside them, so `coord` below cannot fail: raising a bound
    // past `i16::MAX` stops the build instead of a console.
    const _: () = assert!(
        TerminalSize::MAX_COLS <= i16::MAX.unsigned_abs()
            && TerminalSize::MAX_ROWS <= i16::MAX.unsigned_abs()
    );

    fn coord(size: TerminalSize) -> COORD {
        // INVARIANT: `TerminalSize::parse` and `Default` are the only ways to
        // build a size (its fields are private) and both stay within
        // `MAX_COLS` x `MAX_ROWS` (400 x 200), which the assertion above fits
        // in `i16`. Neither conversion can fail; a size never comes from the
        // OS or a file without passing through `parse`.
        COORD {
            X: i16::try_from(size.cols()).expect("a terminal is at most 400 columns wide"),
            Y: i16::try_from(size.rows()).expect("a terminal is at most 200 rows high"),
        }
    }

    /// An anonymous pipe, neither end inheritable: `(read, write)`.
    fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
        let (mut read, mut write): (HANDLE, HANDLE) = (ptr::null_mut(), ptr::null_mut());
        // SAFETY: both out-pointers are valid; no security attributes means
        // the handles are not inheritable.
        if unsafe { CreatePipe(&mut read, &mut write, ptr::null(), PIPE_BUFFER_BYTES) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the call returned two new handles nobody else owns.
        Ok(unsafe {
            (
                OwnedHandle::from_raw_handle(read),
                OwnedHandle::from_raw_handle(write),
            )
        })
    }

    /// `text` as a NUL-terminated UTF-16 string; a NUL inside is invalid.
    fn wide(text: &OsStr) -> io::Result<Vec<u16>> {
        let mut units: Vec<u16> = text.encode_wide().collect();
        if units.contains(&0) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a process argument contains a NUL",
            ));
        }
        units.push(0);
        Ok(units)
    }

    /// The UTF-16 environment block of a child: `inherited` with `extra`
    /// added, an inherited variable of the same name (compared without regard
    /// to ASCII case, like Windows) replaced and a later `extra` replacing an
    /// earlier one; sorted by name without regard to case, as Windows expects;
    /// each `NAME=VALUE` NUL-terminated and the block ended by one more NUL.
    /// `None` without `extra`: the child inherits Cortex's block untouched.
    fn environment_block(
        inherited: Vec<(OsString, OsString)>,
        extra: &[(&str, &str)],
    ) -> Option<Vec<u16>> {
        if extra.is_empty() {
            return None;
        }
        let added = extra.iter().rev().map(|(name, value)| {
            (
                name.encode_utf16().collect::<Vec<u16>>(),
                value.encode_utf16().collect::<Vec<u16>>(),
            )
        });
        let kept = inherited.into_iter().map(|(name, value)| {
            (
                name.encode_wide().collect::<Vec<u16>>(),
                value.encode_wide().collect::<Vec<u16>>(),
            )
        });
        // The last `extra` first, so whatever comes later with the same name
        // (an earlier `extra`, an inherited variable) is skipped.
        let mut variables: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
        for (name, value) in added.chain(kept) {
            if !variables.iter().any(|(known, _)| same_name(known, &name)) {
                variables.push((name, value));
            }
        }
        variables.sort_by_cached_key(|(name, _)| uppercase(name));
        let mut block = Vec::new();
        for (name, value) in variables {
            block.extend(name);
            block.push(u16::from(b'='));
            block.extend(value);
            block.push(0);
        }
        block.push(0);
        Some(block)
    }

    fn uppercase(name: &[u16]) -> Vec<u16> {
        name.iter()
            .map(|&unit| match u8::try_from(unit) {
                Ok(byte) => u16::from(byte.to_ascii_uppercase()),
                Err(_) => unit,
            })
            .collect()
    }

    fn same_name(a: &[u16], b: &[u16]) -> bool {
        uppercase(a) == uppercase(b)
    }

    /// The NUL-terminated command line of `executable` and `args`. A batch
    /// file is refused: `CreateProcessW` would run it through `cmd.exe`, whose
    /// metacharacters the MSVC quoting below does not neutralize (Plan §47.5).
    fn command_line(executable: &Path, args: &[String]) -> io::Result<Vec<u16>> {
        let batch = executable.extension().is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        });
        if batch {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "a batch file cannot run in a pseudoconsole: configure the runtime's .exe",
            ));
        }
        let mut line = Vec::new();
        for (index, arg) in std::iter::once(executable.as_os_str())
            .chain(args.iter().map(OsStr::new))
            .enumerate()
        {
            if index > 0 {
                line.push(u16::from(b' '));
            }
            let arg = wide(arg)?;
            append_quoted(&mut line, &arg[..arg.len() - 1]);
        }
        line.push(0);
        Ok(line)
    }

    /// Appends `arg` quoted so that the MSVC runtime (and `CommandLineToArgvW`)
    /// reads it back as that one argument: wrapped in quotes when it is empty
    /// or has a space or a tab, a quote preceded by backslashes gets them
    /// doubled and itself escaped, and backslashes before the closing quote
    /// are doubled; any other backslash is literal.
    fn append_quoted(line: &mut Vec<u16>, arg: &[u16]) {
        const QUOTE: u16 = b'"' as u16;
        const BACKSLASH: u16 = b'\\' as u16;
        let quoted = arg.is_empty() || arg.iter().any(|&unit| unit == 0x20 || unit == 0x09);
        if quoted {
            line.push(QUOTE);
        }
        let mut backslashes = 0;
        for &unit in arg {
            if unit == BACKSLASH {
                backslashes += 1;
            } else {
                if unit == QUOTE {
                    line.extend((0..=backslashes).map(|_| BACKSLASH));
                }
                backslashes = 0;
            }
            line.push(unit);
        }
        if quoted {
            line.extend((0..backslashes).map(|_| BACKSLASH));
            line.push(QUOTE);
        }
    }

    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().unwrap_or_else(PoisonError::into_inner)
    }

    #[cfg(test)]
    mod tests {
        use cortex_domain::ids::CorrelationId;
        use cortex_domain::ports::IdPort;

        use super::*;

        struct FixedId;

        impl IdPort for FixedId {
            fn new_id(&self) -> String {
                "corr-pty".to_owned()
            }
        }

        #[test]
        fn the_console_takes_every_size_a_terminal_can_have() {
            let correlation_id = CorrelationId::generate(&FixedId);
            let smallest = TerminalSize::parse(
                TerminalSize::MIN_COLS,
                TerminalSize::MIN_ROWS,
                &correlation_id,
            )
            .unwrap();
            let largest = TerminalSize::parse(
                TerminalSize::MAX_COLS,
                TerminalSize::MAX_ROWS,
                &correlation_id,
            )
            .unwrap();

            for size in [smallest, largest, TerminalSize::default()] {
                let coord = coord(size);
                assert_eq!(i32::from(coord.X), i32::from(size.cols()));
                assert_eq!(i32::from(coord.Y), i32::from(size.rows()));
            }
        }

        fn variables(block: &[u16]) -> Vec<String> {
            assert_eq!(&block[block.len() - 2..], [0, 0], "double-NUL terminated");
            String::from_utf16(&block[..block.len() - 2])
                .unwrap()
                .split('\0')
                .map(str::to_owned)
                .collect()
        }

        fn inherited(pairs: &[(&str, &str)]) -> Vec<(OsString, OsString)> {
            pairs
                .iter()
                .map(|(name, value)| (OsString::from(name), OsString::from(value)))
                .collect()
        }

        #[test]
        fn without_extra_variables_the_child_inherits_the_block_untouched() {
            assert_eq!(
                environment_block(inherited(&[("PATH", "C:\\bin")]), &[]),
                None
            );
        }

        #[test]
        fn extra_variables_replace_inherited_ones_whatever_the_case_and_the_block_is_sorted() {
            let block = environment_block(
                inherited(&[
                    ("Path", "C:\\bin"),
                    ("cortex_mcp_token", "inherited"),
                    ("=C:", "C:\\work"),
                    ("ZED", "z"),
                ]),
                &[
                    ("CORTEX_MCP_URL", "http://127.0.0.1:1/mcp"),
                    ("CORTEX_MCP_TOKEN", "first"),
                    ("CORTEX_MCP_TOKEN", "second"),
                ],
            )
            .unwrap();

            assert_eq!(
                variables(&block),
                [
                    "=C:=C:\\work",
                    "CORTEX_MCP_TOKEN=second",
                    "CORTEX_MCP_URL=http://127.0.0.1:1/mcp",
                    "Path=C:\\bin",
                    "ZED=z",
                ]
            );
        }

        fn quoted(executable: &str, args: &[&str]) -> String {
            let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
            let line = command_line(Path::new(executable), &args).unwrap();
            assert_eq!(line.last(), Some(&0), "NUL-terminated");
            String::from_utf16(&line[..line.len() - 1]).unwrap()
        }

        #[test]
        fn plain_arguments_are_left_alone_and_empty_ones_are_kept() {
            assert_eq!(
                quoted(r"C:\bin\claude.exe", &["--model", "haiku", ""]),
                r#"C:\bin\claude.exe --model haiku """#
            );
        }

        #[test]
        fn spaces_and_tabs_get_quotes_around_the_executable_and_the_arguments() {
            assert_eq!(
                quoted(
                    r"C:\Program Files\Claude Code\claude.exe",
                    &["a b", "tab\there"]
                ),
                "\"C:\\Program Files\\Claude Code\\claude.exe\" \"a b\" \"tab\there\""
            );
        }

        #[test]
        fn quotes_are_escaped_and_the_backslashes_before_them_are_doubled() {
            assert_eq!(
                quoted("x.exe", &[r#"say "hi""#, r#"a\"b"#, r#"c\\"d"#]),
                r#"x.exe "say \"hi\"" a\\\"b c\\\\\"d"#
            );
        }

        #[test]
        fn backslashes_are_literal_except_before_a_quote_and_before_the_closing_one() {
            assert_eq!(
                quoted("x.exe", &[r"C:\dir\file", r"C:\my dir\", r"C:\a b\\"]),
                r#"x.exe C:\dir\file "C:\my dir\\" "C:\a b\\\\""#
            );
        }

        #[test]
        fn a_batch_file_is_refused_whatever_the_case_of_its_extension() {
            for executable in [r"C:\npm\claude.cmd", r"C:\tools\run.BAT"] {
                let error =
                    command_line(Path::new(executable), &["--model".to_owned()]).unwrap_err();
                assert_eq!(error.kind(), io::ErrorKind::InvalidInput, "{executable}");
            }
        }

        #[test]
        fn an_argument_with_a_nul_is_refused() {
            let error = command_line(Path::new("x.exe"), &["a\0b".to_owned()]).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        }
    }
}

#[cfg(not(windows))]
mod stub {
    //! Pseudoconsoles only exist on Windows for now (ADR 0006): nothing here
    //! can be created, so the Process Manager refuses the launch.
    //!
    //! INVARIANT: no `Console` or `Process` exists here. `Console::create`
    //! always fails (the only place a `Console` is built), and a `Process` is
    //! only returned by `Console::spawn_suspended`, so the `unreachable!` in
    //! the other methods can never run.

    use std::fs::File;
    use std::io;
    use std::path::Path;

    use cortex_domain::terminal::TerminalSize;

    use super::Handle;

    pub(crate) struct Console;

    impl Console {
        pub(crate) fn create(_size: TerminalSize) -> io::Result<(Self, File, File)> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "pseudoconsoles are only available on Windows",
            ))
        }

        pub(crate) fn spawn_suspended(
            &self,
            _executable: &Path,
            _args: &[String],
            _working_dir: &Path,
            _environment: &[(&str, &str)],
        ) -> io::Result<Process> {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn resize(&self, _size: TerminalSize) -> io::Result<()> {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn close(&self) {
            unreachable!("no console exists outside Windows")
        }
    }

    pub(crate) struct Process;

    impl Process {
        pub(crate) fn pid(&self) -> u32 {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn handle(&self) -> Handle<'_> {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn resume(&self) -> io::Result<()> {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn wait(&self) -> Option<i32> {
            unreachable!("no console exists outside Windows")
        }

        pub(crate) fn discard(&self) {
            unreachable!("no console exists outside Windows")
        }
    }
}
