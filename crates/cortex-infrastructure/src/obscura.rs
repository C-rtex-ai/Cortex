//! Obscura (WIT-59, ADR 0058): the `BrowserPort` over the headless browser
//! Cortex installs in `<data dir>/tools/obscura/<version>/`.
//!
//! The install downloads the pinned Windows archive and keeps it only when
//! its size and SHA-256 are the ones GitHub shows for the release; it takes
//! the executables and DLLs out of it, flat, and writes a marker last, so a
//! half-done install never counts.
//!
//! A session is `obscura mcp` launched by the Process Manager: in a Job
//! Object of its own (its tree ends with it, and with Cortex), recorded for
//! the orphan recovery of the next boot, and listed in Processes under the
//! Agent Session that opened it. Cortex speaks MCP to it over stdio, one JSON
//! message per line; each call has a timeout, and a session idle for
//! [`IDLE_TIMEOUT`] is closed by a reaper thread.

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::browser::{
    BrowserInstall, BrowserPort, BrowserSession, OBSCURA_ARCHIVE_BYTES, OBSCURA_ARCHIVE_SHA256,
    OBSCURA_ARCHIVE_URL, OBSCURA_VERSION, bounded,
};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{ClockPort, IdPort, ProcessHandle, ProcessObserver, ProcessPort};
use cortex_domain::process::{
    OutputStream, ProcessExit, ProcessIo, ProcessOwner, ProcessSpec, SpawnOptions,
};
use cortex_domain::setup::{CommandPort, CommandSpec};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

const EXECUTABLE: &str = "obscura.exe";
/// Written last by an install.
const MARKER: &str = "installed.json";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
/// Obscura's own navigation gives up after 30 s.
const CALL_TIMEOUT: Duration = Duration::from_secs(90);
const FETCH_TIMEOUT: Duration = Duration::from_secs(60);
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const REAP_INTERVAL: Duration = Duration::from_secs(30);
const STOP_GRACE: Duration = Duration::from_secs(2);

pub const BROWSER_NOT_INSTALLED: &str = "browser.not_installed";
pub const BROWSER_INSTALL_FAILED: &str = "browser.install_failed";
pub const BROWSER_FAILED: &str = "browser.failed";
pub const BROWSER_UNKNOWN_SESSION: &str = "browser.unknown_session";

/// The archive an install takes; tests give their own.
#[derive(Debug, Clone)]
pub struct Archive {
    pub url: String,
    pub sha256: String,
    pub bytes: u64,
}

impl Default for Archive {
    fn default() -> Self {
        Self {
            url: OBSCURA_ARCHIVE_URL.to_owned(),
            sha256: OBSCURA_ARCHIVE_SHA256.to_owned(),
            bytes: OBSCURA_ARCHIVE_BYTES,
        }
    }
}

/// Where downloads come from: the network, or a test's bytes.
pub type Download = Box<dyn Fn(&str) -> Result<Box<dyn Read>, String> + Send + Sync>;

pub struct ObscuraBrowser {
    inner: Arc<Inner>,
}

struct Inner {
    /// `<data dir>/tools/obscura`.
    root: PathBuf,
    archive: Archive,
    download: Download,
    processes: Arc<dyn ProcessPort>,
    commands: Arc<dyn CommandPort>,
    clock: Arc<dyn ClockPort>,
    ids: Arc<dyn IdPort>,
    sessions: Mutex<HashMap<String, Arc<Live>>>,
    /// Set by `close_all`: the reaper ends and no session opens any more.
    closed: AtomicBool,
}

struct Live {
    handle: Box<dyn ProcessHandle>,
    replies: Arc<Replies>,
    next_id: AtomicU64,
    info: Mutex<BrowserSession>,
}

/// The answers of one session's process, by request id.
#[derive(Default)]
struct Replies {
    state: Mutex<RepliesState>,
    arrived: Condvar,
}

#[derive(Default)]
struct RepliesState {
    waiting: HashSet<u64>,
    answers: HashMap<u64, Value>,
    exited: bool,
}

impl ProcessObserver for Replies {
    fn on_output(&self, stream: OutputStream, line: &str) {
        if stream != OutputStream::Stdout {
            return;
        }
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return;
        };
        let Some(id) = message["id"].as_u64() else {
            return;
        };
        let mut state = lock(&self.state);
        if state.waiting.contains(&id) {
            state.answers.insert(id, message);
            self.arrived.notify_all();
        }
    }

    fn on_terminal_output(&self, _bytes: &[u8]) {}

    fn on_exit(&self, _exit: &ProcessExit) {
        lock(&self.state).exited = true;
        self.arrived.notify_all();
    }
}

impl ObscuraBrowser {
    pub fn new(
        root: PathBuf,
        processes: Arc<dyn ProcessPort>,
        commands: Arc<dyn CommandPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        Self::with_download(root, Archive::default(), http_download(), processes, commands, clock, ids)
    }

    pub fn with_download(
        root: PathBuf,
        archive: Archive,
        download: Download,
        processes: Arc<dyn ProcessPort>,
        commands: Arc<dyn CommandPort>,
        clock: Arc<dyn ClockPort>,
        ids: Arc<dyn IdPort>,
    ) -> Self {
        let inner = Arc::new(Inner {
            root,
            archive,
            download,
            processes,
            commands,
            clock,
            ids,
            sessions: Mutex::default(),
            closed: AtomicBool::new(false),
        });
        let weak = Arc::downgrade(&inner);
        // The reaper holds no strong reference: it ends with the adapter.
        let _ = thread::Builder::new()
            .name("cortex-browser-reaper".into())
            .spawn(move || reap(&weak));
        Self { inner }
    }

    /// Closes the sessions idle for longer than `idle` (the reaper's work).
    pub fn close_idle(&self, idle: Duration, correlation_id: &CorrelationId) {
        self.inner.close_idle(idle, correlation_id);
    }
}

fn reap(inner: &Weak<Inner>) {
    loop {
        thread::sleep(REAP_INTERVAL);
        let Some(inner) = inner.upgrade() else {
            return;
        };
        if inner.closed.load(Ordering::SeqCst) {
            return;
        }
        inner.close_idle(IDLE_TIMEOUT, &CorrelationId::generate(inner.ids.as_ref()));
    }
}

impl Inner {
    fn dir(&self) -> PathBuf {
        self.root.join(OBSCURA_VERSION)
    }

    fn executable(&self) -> PathBuf {
        self.dir().join(EXECUTABLE)
    }

    fn installed(&self) -> bool {
        self.dir().join(MARKER).is_file() && self.executable().is_file()
    }

    fn require_installed(&self, correlation_id: &CorrelationId) -> Result<PathBuf, CortexError> {
        if self.installed() {
            Ok(self.executable())
        } else {
            Err(CortexError::new(
                BROWSER_NOT_INSTALLED,
                ErrorCategory::User,
                format!("The Obscura browser {OBSCURA_VERSION} is not installed"),
                correlation_id,
            )
            .with_remediation("Install it from Cortex's Browser page. Cortex never falls back to another browser."))
        }
    }

    fn session(&self, session_id: &str, correlation_id: &CorrelationId) -> Result<Arc<Live>, CortexError> {
        lock(&self.sessions).get(session_id).cloned().ok_or_else(|| {
            CortexError::new(
                BROWSER_UNKNOWN_SESSION,
                ErrorCategory::User,
                format!("No browser session \"{session_id}\" is open"),
                correlation_id,
            )
            .with_remediation("Open a session with browser_open; an idle session closes after 10 minutes.")
        })
    }

    fn close_idle(&self, idle: Duration, correlation_id: &CorrelationId) {
        let now = self.clock.now().as_unix_millis();
        let idle_ms = i64::try_from(idle.as_millis()).unwrap_or(i64::MAX);
        let stale: Vec<String> = lock(&self.sessions)
            .iter()
            .filter(|(_, live)| now - lock(&live.info).last_used_at.as_unix_millis() >= idle_ms)
            .map(|(id, _)| id.clone())
            .collect();
        for session_id in stale {
            self.close(&session_id, correlation_id);
        }
    }

    fn close(&self, session_id: &str, correlation_id: &CorrelationId) {
        let live = lock(&self.sessions).remove(session_id);
        if let Some(live) = live {
            let _ = live.handle.stop(STOP_GRACE, correlation_id);
        }
    }
}

impl Live {
    /// Sends one JSON-RPC request and waits for its answer.
    fn request(&self, method: &str, params: Value, timeout: Duration, correlation_id: &CorrelationId) -> Result<Value, CortexError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        lock(&self.replies.state).waiting.insert(id);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let sent = self
            .handle
            .write_stdin(format!("{line}\n").as_bytes(), correlation_id);
        let deadline = Instant::now() + timeout;
        let mut state = lock(&self.replies.state);
        let outcome = loop {
            if let Err(error) = &sent {
                break Err(failed(&format!("Obscura did not take the request: {}", error.message()), correlation_id));
            }
            if let Some(answer) = state.answers.remove(&id) {
                break Ok(answer);
            }
            if state.exited {
                break Err(failed("the Obscura process ended", correlation_id));
            }
            let now = Instant::now();
            if now >= deadline {
                break Err(CortexError::new(
                    "browser.timeout",
                    ErrorCategory::Integration,
                    format!("Obscura did not answer `{method}` within {} s", timeout.as_secs()),
                    correlation_id,
                ));
            }
            state = self
                .replies
                .arrived
                .wait_timeout(state, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        state.waiting.remove(&id);
        let answer = outcome?;
        match answer.get("error") {
            Some(error) => Err(failed(
                error["message"].as_str().unwrap_or("Obscura refused the request"),
                correlation_id,
            )),
            None => Ok(answer["result"].clone()),
        }
    }

    fn notify(&self, method: &str, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        let line = json!({ "jsonrpc": "2.0", "method": method });
        self.handle
            .write_stdin(format!("{line}\n").as_bytes(), correlation_id)
    }
}

impl BrowserPort for ObscuraBrowser {
    fn installation(&self) -> BrowserInstall {
        let installed = self.inner.installed();
        BrowserInstall {
            installed,
            version: OBSCURA_VERSION,
            sha256: OBSCURA_ARCHIVE_SHA256,
            dir: self.inner.dir(),
            executable: installed.then(|| self.inner.executable()),
        }
    }

    fn install(
        &self,
        progress: &dyn Fn(u64, u64),
        cancel: &AtomicBool,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let inner = &self.inner;
        if inner.installed() {
            return Ok(());
        }
        let failed = |message: &str| install_failed(message, correlation_id);
        let dir = inner.dir();
        let staging = inner.root.join(".download");
        fs::create_dir_all(&staging).map_err(|error| failed(&error.to_string()))?;
        let zip = staging.join("obscura-x86_64-windows.zip");
        download_checked(inner, &zip, progress, cancel, correlation_id)?;
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).map_err(|error| failed(&error.to_string()))?;
        extract_binaries(&zip, &dir).map_err(|error| failed(&error))?;
        if !dir.join(EXECUTABLE).is_file() {
            return Err(failed(&format!("the archive has no {EXECUTABLE}")));
        }
        fs::write(
            dir.join(MARKER),
            format!("{{\"version\":\"{OBSCURA_VERSION}\",\"sha256\":\"{}\"}}\n", inner.archive.sha256),
        )
        .map_err(|error| failed(&error.to_string()))?;
        let _ = fs::remove_dir_all(&staging);
        Ok(())
    }

    fn open(&self, owner: ProcessOwner, correlation_id: &CorrelationId) -> Result<BrowserSession, CortexError> {
        let inner = &self.inner;
        let executable = inner.require_installed(correlation_id)?;
        if inner.closed.load(Ordering::SeqCst) {
            return Err(failed("Cortex is shutting down", correlation_id));
        }
        let replies = Arc::new(Replies::default());
        let spec = ProcessSpec {
            executable,
            args: vec!["mcp".to_owned()],
            working_dir: inner.dir(),
            environment: Vec::new(),
            owner: owner.clone(),
            io: ProcessIo::Pipes,
            options: SpawnOptions::default(),
        };
        let handle = inner
            .processes
            .spawn(spec, Arc::clone(&replies) as Arc<dyn ProcessObserver>, correlation_id)?;
        let session_id = handle.process_id().as_str().to_owned();
        let pid = inner
            .processes
            .processes()
            .iter()
            .find(|snapshot| snapshot.process_id.as_str() == session_id)
            .map_or(0, |snapshot| snapshot.pid);
        let now = inner.clock.now();
        let live = Arc::new(Live {
            handle,
            replies,
            next_id: AtomicU64::new(1),
            info: Mutex::new(BrowserSession {
                session_id: session_id.clone(),
                agent_id: owner.agent_id.as_str().to_owned(),
                owner,
                pid,
                started_at: now,
                last_used_at: now,
                url: None,
                calls: 0,
            }),
        });
        let handshake = live
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": { "name": "cortex", "version": env!("CARGO_PKG_VERSION") },
                }),
                HANDSHAKE_TIMEOUT,
                correlation_id,
            )
            .and_then(|_| live.notify("notifications/initialized", correlation_id));
        if let Err(error) = handshake {
            let _ = live.handle.stop(STOP_GRACE, correlation_id);
            return Err(error);
        }
        let info = lock(&live.info).clone();
        lock(&inner.sessions).insert(session_id, live);
        Ok(info)
    }

    fn call(&self, session_id: &str, action: &str, arguments: Value, correlation_id: &CorrelationId) -> Result<String, CortexError> {
        let live = self.inner.session(session_id, correlation_id)?;
        {
            let mut info = lock(&live.info);
            info.last_used_at = self.inner.clock.now();
            info.calls += 1;
            if action == "navigate"
                && let Some(url) = arguments["url"].as_str()
            {
                info.url = Some(url.to_owned());
            }
        }
        let result = live.request(
            "tools/call",
            json!({ "name": format!("browser_{action}"), "arguments": arguments }),
            CALL_TIMEOUT,
            correlation_id,
        );
        lock(&live.info).last_used_at = self.inner.clock.now();
        let result = result?;
        let text = result["content"]
            .as_array()
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|part| part["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        if result["isError"] == true {
            return Err(failed(&format!("browser_{action}: {}", bounded(text)), correlation_id));
        }
        Ok(bounded(text))
    }

    fn close(&self, session_id: &str, correlation_id: &CorrelationId) {
        self.inner.close(session_id, correlation_id);
    }

    fn sessions(&self) -> Vec<BrowserSession> {
        let mut sessions: Vec<BrowserSession> = lock(&self.inner.sessions)
            .values()
            .map(|live| lock(&live.info).clone())
            .collect();
        sessions.sort_by(|a, b| a.started_at.cmp(&b.started_at).then_with(|| a.session_id.cmp(&b.session_id)));
        sessions
    }

    fn fetch(&self, url: &str, correlation_id: &CorrelationId) -> Result<String, CortexError> {
        let executable = self.inner.require_installed(correlation_id)?;
        let spec = CommandSpec::new(
            &executable,
            &["fetch", url, "--dump", "markdown", "--quiet", "--timeout", "30"],
            FETCH_TIMEOUT,
        );
        let not_cancelled = AtomicBool::new(false);
        let outcome = self
            .inner
            .commands
            .run(&spec, &mut |_| {}, &not_cancelled, correlation_id)?;
        if outcome.timed_out {
            return Err(failed(&format!("obscura fetch did not finish within {} s", FETCH_TIMEOUT.as_secs()), correlation_id));
        }
        if !outcome.succeeded() {
            let why = outcome.last_line().unwrap_or("no output").to_owned();
            return Err(failed(&format!("obscura fetch failed: {why}"), correlation_id));
        }
        // shortcut: the runner keeps the last 512 KiB of stdout; a longer
        // page would lose its start (then write it with --output instead).
        Ok(bounded(outcome.stdout))
    }

    fn close_all(&self, correlation_id: &CorrelationId) {
        self.inner.closed.store(true, Ordering::SeqCst);
        let ids: Vec<String> = lock(&self.inner.sessions).keys().cloned().collect();
        for session_id in ids {
            self.inner.close(&session_id, correlation_id);
        }
    }
}

fn http_download() -> Download {
    Box::new(|url: &str| {
        // GitHub redirects to its file host; the digest, not the host,
        // decides whether a file is kept.
        let mut builder = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(60))
            .redirects(5)
            // A proxy named in the environment first, then Windows' own.
            .try_proxy_from_env(true);
        if !PROXY_VARIABLES
            .iter()
            .any(|name| std::env::var(name).is_ok_and(|value| !value.trim().is_empty()))
            && let Some(proxy) = windows_proxy().and_then(|proxy| ureq::Proxy::new(proxy).ok())
        {
            builder = builder.proxy(proxy);
        }
        if let Ok(tls) = native_tls::TlsConnector::new() {
            builder = builder.tls_connector(Arc::new(tls));
        }
        let response = builder.build().get(url).call().map_err(|error| match error {
            ureq::Error::Status(status, _) => format!("the server answered {status}"),
            ureq::Error::Transport(transport) => transport.to_string(),
        })?;
        Ok(Box::new(response.into_reader()) as Box<dyn Read>)
    })
}

/// The variables ureq reads a proxy from, in its order.
const PROXY_VARIABLES: [&str; 6] = ["ALL_PROXY", "all_proxy", "HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"];

/// The proxy of the user's Windows settings (Internet Options), when it is on
/// and names a server.
// shortcut: a proxy script (PAC, `AutoConfigURL`) or automatic detection is
// not read; such a network sets HTTPS_PROXY for Cortex.
fn windows_proxy() -> Option<String> {
    #[cfg(windows)]
    {
        let (enabled, server) = internet_settings::proxy()?;
        proxy_server(enabled, &server)
    }
    #[cfg(not(windows))]
    None
}

/// The proxy for an https download from Windows' `ProxyEnable` and
/// `ProxyServer` (`host:port`, or `http=…;https=…` per protocol).
fn proxy_server(enabled: bool, server: &str) -> Option<String> {
    if !enabled {
        return None;
    }
    let entries: Vec<&str> = server.split(';').map(str::trim).filter(|entry| !entry.is_empty()).collect();
    let chosen = if entries.iter().any(|entry| entry.contains('=')) {
        let named = |scheme: &str| {
            entries
                .iter()
                .find_map(|entry| entry.strip_prefix(scheme).and_then(|rest| rest.strip_prefix('=')))
        };
        named("https").or_else(|| named("http"))?
    } else {
        entries.first().copied()?
    };
    Some(if chosen.contains("://") { chosen.to_owned() } else { format!("http://{chosen}") })
}

#[cfg(windows)]
mod internet_settings {
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW};

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain([0]).collect()
    }

    /// `ProxyEnable` and `ProxyServer` of the current user.
    pub(super) fn proxy() -> Option<(bool, String)> {
        let key = wide(KEY);
        let mut enabled: u32 = 0;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: valid null-terminated strings; `enabled` holds `size` bytes.
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), wide("ProxyEnable").as_ptr(), RRF_RT_REG_DWORD, ptr::null_mut(), (&raw mut enabled).cast(), &mut size)
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let name = wide("ProxyServer");
        let mut buffer = vec![0u16; 1024];
        let mut bytes = (buffer.len() * 2) as u32;
        // SAFETY: `buffer` holds `bytes` bytes, as the call is told.
        let status = unsafe {
            RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ, ptr::null_mut(), buffer.as_mut_ptr().cast(), &mut bytes)
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        buffer.truncate((bytes as usize) / 2);
        while buffer.last() == Some(&0) {
            buffer.pop();
        }
        Some((enabled != 0, String::from_utf16_lossy(&buffer)))
    }
}

/// Downloads the archive to `to`, keeping it only when its size and SHA-256
/// are the pinned ones.
fn download_checked(
    inner: &Inner,
    to: &Path,
    progress: &dyn Fn(u64, u64),
    cancel: &AtomicBool,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let archive = &inner.archive;
    let failed = |message: &str| install_failed(message, correlation_id);
    let mut reader = (inner.download)(&archive.url).map_err(|error| failed(&format!("download failed: {error}")))?;
    let partial = to.with_extension("part");
    let mut out = File::create(&partial).map_err(|error| failed(&error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut done: u64 = 0;
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        if cancel.load(Ordering::SeqCst) {
            drop(out);
            let _ = fs::remove_file(&partial);
            return Err(CortexError::new("browser.install_cancelled", ErrorCategory::User, "The install was cancelled", correlation_id));
        }
        let read = reader.read(&mut buffer).map_err(|error| failed(&format!("download failed: {error}")))?;
        if read == 0 {
            break;
        }
        done += read as u64;
        if done > archive.bytes {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read]).map_err(|error| failed(&error.to_string()))?;
        progress(done, archive.bytes);
    }
    drop(out);
    let digest: String = hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
    if done != archive.bytes || digest != archive.sha256 {
        let _ = fs::remove_file(&partial);
        return Err(failed("the download is not the archive Cortex expects (size or SHA-256 differ); nothing was installed"));
    }
    fs::rename(&partial, to).map_err(|error| failed(&error.to_string()))
}

/// Copies the executables and DLLs of the archive into `dir`, flat; nothing
/// else is taken, and no entry may name a path outside it.
fn extract_binaries(zip: &Path, dir: &Path) -> Result<(), String> {
    let file = File::open(zip).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let Some(name) = entry
            .enclosed_name()
            .and_then(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()))
        else {
            continue;
        };
        let lower = name.to_ascii_lowercase();
        if entry.is_dir() || !(lower.ends_with(".exe") || lower.ends_with(".dll")) {
            continue;
        }
        let mut out = File::create(dir.join(&name)).map_err(|error| error.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn install_failed(message: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        BROWSER_INSTALL_FAILED,
        ErrorCategory::Integration,
        format!("Obscura could not be installed: {message}"),
        correlation_id,
    )
    .with_remediation(
        "Check the connection and try again from the Browser page. Behind a proxy that needs a script or a password, start Cortex with HTTPS_PROXY set.",
    )
}

fn failed(message: &str, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(BROWSER_FAILED, ErrorCategory::Integration, message.to_owned(), correlation_id)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
