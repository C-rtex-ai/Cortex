//! The real Obscura and Ponytail on this machine (WIT-59, ADR 0058). Ignored:
//! they download, install and reach the network, so a person runs them on
//! purpose, with the folder or the runtime named in the environment:
//!
//! - `CORTEX_OBSCURA_ROOT=<dir> cargo test -p cortex-infrastructure --test p2_real obscura -- --ignored --nocapture`
//! - `cargo test -p cortex-infrastructure --test p2_real ponytail_reads -- --ignored --nocapture`
//! - `CORTEX_PONYTAIL_RUNTIME=codex CORTEX_PONYTAIL_EXECUTABLE=<codex.exe> cargo test … ponytail_installs -- --ignored --nocapture`

use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use cortex_domain::browser::BrowserPort;
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ponytail::PonytailPort;
use cortex_domain::ports::{LogPort, LogRecord};
use cortex_domain::process::ProcessOwner;
use cortex_domain::setup::CommandPort;
use cortex_domain::testing::{RecordingEventBus, SequentialIds};
use cortex_infrastructure::clock::SystemClock;
use cortex_infrastructure::commands::SystemCommands;
use cortex_infrastructure::filesystem::LocalFilesystem;
use cortex_infrastructure::locator::SystemLocator;
use cortex_infrastructure::obscura::ObscuraBrowser;
use cortex_infrastructure::ponytail::PonytailFiles;
use cortex_infrastructure::processes::LocalProcesses;
use cortex_infrastructure::storage::FileStorage;
use serde_json::json;

struct NoLog;

impl LogPort for NoLog {
    fn log(&self, _record: LogRecord) {}
}

fn cid() -> CorrelationId {
    CorrelationId::generate(&SequentialIds::new("real"))
}

/// The names of the Obscura processes alive on this machine.
fn obscura_processes() -> Vec<String> {
    let output = Command::new("tasklist").args(["/FO", "CSV", "/NH"]).output().unwrap();
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter(|line| line.to_ascii_lowercase().contains("obscura"))
        .map(str::to_owned)
        .collect()
}

#[test]
#[ignore = "downloads Obscura and browses the web"]
fn obscura_installs_browses_and_leaves_no_process() {
    let root = PathBuf::from(std::env::var("CORTEX_OBSCURA_ROOT").expect("CORTEX_OBSCURA_ROOT names the managed folder"));
    let data = tempfile::tempdir().unwrap();
    let storage = Arc::new(FileStorage::new(data.path().to_path_buf(), Arc::new(LocalFilesystem)));
    let ids = Arc::new(SequentialIds::new("id"));
    let processes = Arc::new(LocalProcesses::new(
        Arc::new(RecordingEventBus::new()),
        ids.clone(),
        Arc::new(SystemClock),
        Arc::new(NoLog),
        storage,
    ));
    let commands: Arc<dyn CommandPort> = Arc::new(SystemCommands::new(Arc::new(SystemLocator)));
    let browser = ObscuraBrowser::new(root, processes, commands, Arc::new(SystemClock), ids);

    let started = std::time::Instant::now();
    browser
        .install(&|done, total| if done == total { println!("downloaded {done} bytes") }, &AtomicBool::new(false), &cid())
        .unwrap();
    let install = browser.installation();
    println!("installed: {install:?} in {:?}", started.elapsed());
    assert!(install.installed);
    for entry in std::fs::read_dir(&install.dir).unwrap().flatten() {
        println!("  {}", entry.file_name().to_string_lossy());
    }

    let owner = ProcessOwner {
        session_id: SessionId::from_string("ses_real"),
        agent_id: AgentId::from_string("agt_real"),
    };
    let session = browser.open(owner, &cid()).unwrap();
    println!("session {} pid {}", session.session_id, session.pid);
    let page = browser
        .call(&session.session_id, "navigate", json!({ "url": "https://example.com" }), &cid())
        .unwrap();
    println!("navigate: {}", &page[..page.len().min(400)]);
    let snapshot = browser.call(&session.session_id, "snapshot", json!({}), &cid()).unwrap();
    println!("snapshot: {}", &snapshot[..snapshot.len().min(600)]);
    assert!(snapshot.contains("Example Domain"), "the snapshot shows the page");

    let private = browser.call(&session.session_id, "navigate", json!({ "url": "http://127.0.0.1:9/" }), &cid());
    println!("private network: {private:?}");
    assert!(
        private.as_ref().is_err() || private.as_ref().is_ok_and(|text| text.to_ascii_lowercase().contains("block")),
        "a private address is refused"
    );

    let markdown = browser.fetch("https://example.com", &cid()).unwrap();
    println!("fetch: {}", &markdown[..markdown.len().min(300)]);
    // Obscura's Markdown leaves the page's <h1> out; the body is there.
    assert!(markdown.contains("documentation examples"));

    assert!(!obscura_processes().is_empty(), "the session runs");
    browser.close_all(&cid());
    assert!(browser.sessions().is_empty());
    let left = obscura_processes();
    assert!(left.is_empty(), "no Obscura process outlives its session: {left:?}");
}

#[test]
#[ignore = "reads this user's runtime files"]
fn ponytail_reads_this_machine() {
    let report = PonytailFiles::new(Arc::new(SystemLocator)).report();
    for integration in &report.integrations {
        println!("{integration:?}");
    }
    println!("active {:?} default {}", report.active_mode, report.default_mode);
    let ledger = &report.ledger;
    println!("ledger {} found {} totals {:?}", ledger.dir.display(), ledger.found, ledger.totals);
    for project in ledger.projects.iter().take(5) {
        println!("  {} {:?}", project.project, project.totals);
    }
    for problem in &ledger.problems {
        println!("  problem {problem}");
    }
    assert!(report.integrations.iter().all(|integration| integration.problem.is_none()));
}

#[test]
#[ignore = "installs Ponytail with a runtime's CLI"]
fn ponytail_installs_for_one_runtime() {
    let runtime_id = std::env::var("CORTEX_PONYTAIL_RUNTIME").expect("CORTEX_PONYTAIL_RUNTIME names the runtime");
    let executable = PathBuf::from(std::env::var("CORTEX_PONYTAIL_EXECUTABLE").expect("CORTEX_PONYTAIL_EXECUTABLE names its CLI"));
    let ponytail = PonytailFiles::new(Arc::new(SystemLocator));
    let commands = SystemCommands::new(Arc::new(SystemLocator));
    for spec in ponytail.install_commands(&runtime_id, &executable) {
        println!("> {} {}", spec.executable.display(), spec.args.join(" "));
        let outcome = commands
            .run(&spec, &mut |line| println!("  {line}"), &AtomicBool::new(false), &cid())
            .unwrap();
        println!("  exit {:?}", outcome.exit_code);
        assert!(outcome.succeeded(), "{outcome:?}");
    }
    let report = ponytail.report();
    let found = report
        .integrations
        .iter()
        .find(|integration| integration.runtime_id == runtime_id)
        .unwrap();
    println!("{found:?}");
    assert!(found.installed && found.enabled);
}
