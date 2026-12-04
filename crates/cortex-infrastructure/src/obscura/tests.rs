use std::io::Cursor;

use cortex_domain::ids::{AgentId, ProcessId, SessionId};
use cortex_domain::process::{OrphanReconciliation, ProcessSnapshot, ProcessState};
use cortex_domain::terminal::TerminalSize;
use cortex_domain::testing::{FakeClock, FakeCommands, SequentialIds};
use cortex_domain::setup::CommandOutcome;

use super::*;

/// A process port whose processes answer MCP like Obscura: the handshake,
/// then `tools/call` echoes the tool and its url, and a tool named
/// `browser_click` fails the way Obscura reports a tool error.
#[derive(Default)]
struct FakeObscura {
    launched: Mutex<Vec<ProcessSpec>>,
    stopped: Arc<Mutex<Vec<String>>>,
}

struct FakeSession {
    process_id: ProcessId,
    observer: Arc<dyn ProcessObserver>,
    stopped: Arc<Mutex<Vec<String>>>,
}

impl ProcessHandle for FakeSession {
    fn process_id(&self) -> &ProcessId {
        &self.process_id
    }

    fn write_stdin(&self, data: &[u8], _: &CorrelationId) -> Result<(), CortexError> {
        let request: Value = serde_json::from_slice(data).unwrap();
        let Some(id) = request["id"].as_u64() else {
            return Ok(()); // a notification
        };
        let result = match request["method"].as_str().unwrap() {
            "initialize" => json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} } }),
            "tools/call" => {
                let name = request["params"]["name"].as_str().unwrap();
                let url = request["params"]["arguments"]["url"].as_str().unwrap_or("-");
                json!({
                    "content": [{ "type": "text", "text": format!("{name} {url}") }],
                    "isError": name == "browser_click",
                })
            }
            other => panic!("unexpected {other}"),
        };
        let reply = json!({ "jsonrpc": "2.0", "id": id, "result": result });
        self.observer.on_output(OutputStream::Stderr, "a log line");
        self.observer.on_output(OutputStream::Stdout, &reply.to_string());
        Ok(())
    }

    fn resize_terminal(&self, _: TerminalSize, _: &CorrelationId) -> Result<(), CortexError> {
        unreachable!()
    }

    fn stop(&self, _: Duration, _: &CorrelationId) -> Result<ProcessExit, CortexError> {
        lock(&self.stopped).push(self.process_id.as_str().to_owned());
        let exit = ProcessExit {
            state: ProcessState::Killed,
            exit_code: Some(1),
        };
        self.observer.on_exit(&exit);
        Ok(exit)
    }
}

impl ProcessPort for FakeObscura {
    fn spawn(
        &self,
        spec: ProcessSpec,
        observer: Arc<dyn ProcessObserver>,
        _: &CorrelationId,
    ) -> Result<Box<dyn ProcessHandle>, CortexError> {
        let number = {
            let mut launched = lock(&self.launched);
            launched.push(spec);
            launched.len()
        };
        Ok(Box::new(FakeSession {
            process_id: ProcessId::from_string(format!("process-{number}")),
            observer,
            stopped: Arc::clone(&self.stopped),
        }))
    }

    fn processes(&self) -> Vec<ProcessSnapshot> {
        Vec::new()
    }

    fn reconcile_orphans(&self, _: &CorrelationId) -> Result<OrphanReconciliation, CortexError> {
        Ok(OrphanReconciliation::default())
    }
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn archive_of(bytes: &[u8]) -> Archive {
    Archive {
        url: "https://example.test/obscura.zip".into(),
        sha256: Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect(),
        bytes: bytes.len() as u64,
    }
}

struct Setup {
    browser: ObscuraBrowser,
    processes: Arc<FakeObscura>,
    commands: Arc<FakeCommands>,
    clock: Arc<FakeClock>,
    _dir: tempfile::TempDir,
}

fn setup(archive: Archive, served: Vec<u8>) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let processes = Arc::new(FakeObscura::default());
    let commands = Arc::new(FakeCommands::default());
    let clock = Arc::new(FakeClock::new(1_000));
    let browser = ObscuraBrowser::with_download(
        dir.path().join("tools/obscura"),
        archive,
        Box::new(move |_| Ok(Box::new(Cursor::new(served.clone())) as Box<dyn Read>)),
        Arc::clone(&processes) as Arc<dyn ProcessPort>,
        Arc::clone(&commands) as Arc<dyn CommandPort>,
        Arc::clone(&clock) as Arc<dyn ClockPort>,
        Arc::new(SequentialIds::new("cid")),
    );
    Setup {
        browser,
        processes,
        commands,
        clock,
        _dir: dir,
    }
}

fn installed() -> Setup {
    let zip = zip_of(&[
        ("obscura-x86_64-windows/obscura.exe", b"exe"),
        ("obscura-x86_64-windows/obscura-worker.exe", b"worker"),
        ("obscura-x86_64-windows/v8.dll", b"dll"),
        ("obscura-x86_64-windows/README.md", b"skip"),
        ("../evil.exe", b"evil"),
    ]);
    let setup = setup(archive_of(&zip), zip);
    setup
        .browser
        .install(&|_, _| {}, &AtomicBool::new(false), &cid())
        .unwrap();
    setup
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("c"))
}

fn owner() -> ProcessOwner {
    ProcessOwner {
        session_id: SessionId::from_string("ses_1"),
        agent_id: AgentId::from_string("agt_orch"),
    }
}

#[test]
fn install_keeps_only_the_pinned_archive_and_its_binaries() {
    let setup = installed();
    let install = setup.browser.installation();
    assert!(install.installed);
    assert_eq!(install.version, OBSCURA_VERSION);
    let dir = install.dir;
    for file in ["obscura.exe", "obscura-worker.exe", "v8.dll", "installed.json"] {
        assert!(dir.join(file).is_file(), "{file}");
    }
    assert!(!dir.join("README.md").exists());
    assert!(!dir.parent().unwrap().join("evil.exe").exists());
    assert!(!dir.parent().unwrap().join(".download").exists());
}

#[test]
fn a_download_with_another_digest_installs_nothing() {
    let zip = zip_of(&[("obscura.exe", b"exe")]);
    let mut archive = archive_of(&zip);
    archive.sha256 = "0".repeat(64);
    let setup = setup(archive, zip);
    let error = setup
        .browser
        .install(&|_, _| {}, &AtomicBool::new(false), &cid())
        .unwrap_err();
    assert_eq!(error.code(), BROWSER_INSTALL_FAILED);
    assert!(error.message().contains("SHA-256"));
    assert!(!setup.browser.installation().installed);
}

#[test]
fn a_cancelled_install_installs_nothing() {
    let zip = zip_of(&[("obscura.exe", b"exe")]);
    let setup = setup(archive_of(&zip), zip);
    let error = setup
        .browser
        .install(&|_, _| {}, &AtomicBool::new(true), &cid())
        .unwrap_err();
    assert_eq!(error.code(), "browser.install_cancelled");
    assert!(!setup.browser.installation().installed);
}

#[test]
fn without_obscura_a_session_is_refused_never_replaced() {
    let setup = setup(Archive::default(), Vec::new());
    let error = setup.browser.open(owner(), &cid()).unwrap_err();
    assert_eq!(error.code(), BROWSER_NOT_INSTALLED);
    assert!(error.remediation().unwrap().contains("never falls back"));
    assert_eq!(setup.browser.fetch("https://example.com", &cid()).unwrap_err().code(), BROWSER_NOT_INSTALLED);
    assert!(lock(&setup.processes.launched).is_empty());
}

#[test]
fn a_session_speaks_mcp_to_obscura_mcp_and_records_where_it_is() {
    let setup = installed();
    let session = setup.browser.open(owner(), &cid()).unwrap();
    let spec = lock(&setup.processes.launched)[0].clone();
    assert_eq!(spec.args, ["mcp"]);
    assert!(spec.executable.ends_with("0.2.8/obscura.exe"));
    assert_eq!(spec.io, ProcessIo::Pipes);
    assert_eq!(spec.owner, owner());
    assert_eq!(session.agent_id, "agt_orch");

    let text = setup
        .browser
        .call(&session.session_id, "navigate", json!({ "url": "https://example.com" }), &cid())
        .unwrap();
    assert_eq!(text, "browser_navigate https://example.com");
    let error = setup
        .browser
        .call(&session.session_id, "click", json!({ "selector": "a" }), &cid())
        .unwrap_err();
    assert_eq!(error.code(), BROWSER_FAILED);
    assert!(error.message().contains("browser_click"));

    let listed = setup.browser.sessions();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].url.as_deref(), Some("https://example.com"));
    assert_eq!(listed[0].calls, 2);

    setup.browser.close(&session.session_id, &cid());
    assert!(setup.browser.sessions().is_empty());
    assert_eq!(*lock(&setup.processes.stopped), [session.session_id.clone()]);
    let gone = setup
        .browser
        .call(&session.session_id, "snapshot", json!({}), &cid())
        .unwrap_err();
    assert_eq!(gone.code(), BROWSER_UNKNOWN_SESSION);
}

#[test]
fn idle_sessions_close_and_close_all_ends_the_rest() {
    let setup = installed();
    let old = setup.browser.open(owner(), &cid()).unwrap();
    setup.clock.advance(IDLE_TIMEOUT.as_millis() as i64 - 1_000);
    let fresh = setup.browser.open(owner(), &cid()).unwrap();
    setup.clock.advance(2_000);
    setup.browser.close_idle(IDLE_TIMEOUT, &cid());
    let left: Vec<String> = setup.browser.sessions().into_iter().map(|s| s.session_id).collect();
    assert_eq!(left, [fresh.session_id.clone()]);

    setup.browser.close_all(&cid());
    assert!(setup.browser.sessions().is_empty());
    assert_eq!(*lock(&setup.processes.stopped), [old.session_id, fresh.session_id]);
    assert!(setup.browser.open(owner(), &cid()).is_err(), "no session after close_all");
}

#[test]
fn fetch_runs_obscura_fetch_as_markdown_without_private_networks() {
    let setup = installed();
    setup.commands.respond(|_| {
        (
            Vec::new(),
            Ok(CommandOutcome {
                exit_code: Some(0),
                stdout: "# Example".into(),
                ..CommandOutcome::default()
            }),
        )
    });
    let page = setup.browser.fetch("https://example.com", &cid()).unwrap();
    assert_eq!(page, "# Example");
    let run = &setup.commands.runs()[0];
    assert_eq!(run.args[..4], ["fetch", "https://example.com", "--dump", "markdown"]);
    assert!(!run.args.iter().any(|arg| arg.contains("private") || arg.contains("stealth")));
}

#[test]
fn the_windows_proxy_setting_gives_the_https_proxy() {
    assert_eq!(proxy_server(false, "proxy:8080"), None);
    assert_eq!(proxy_server(true, ""), None);
    assert_eq!(proxy_server(true, "proxy.corp:8080").as_deref(), Some("http://proxy.corp:8080"));
    assert_eq!(
        proxy_server(true, "http=web:80;https=secure:443;ftp=f:21").as_deref(),
        Some("http://secure:443")
    );
    assert_eq!(proxy_server(true, "http=web:80").as_deref(), Some("http://web:80"));
    assert_eq!(proxy_server(true, "ftp=f:21"), None);
    assert_eq!(proxy_server(true, "socks5://s:1080").as_deref(), Some("socks5://s:1080"));
}
