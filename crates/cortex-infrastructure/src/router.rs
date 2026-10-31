//! KEV-4B as Cortex's model router (S13.1, ADR 0030). Cortex launches
//! `kev.serve` from a checkout of `jaredpalmer/kev` (`uv run --extra serve
//! python -m kev.serve --run <run> --host 127.0.0.1 --port <port>`), in a Job
//! Object of its own inside Cortex's, and asks it over HTTP on `127.0.0.1`:
//!
//! - `POST /v1/systemone` with `{"state": "", "model": "kev-latest",
//!   "questions": <the department question>}`; the answer is
//!   `answers.department.choice`, which the Core validates;
//! - `GET /v1/models` tells it is up (the first run downloads and loads the
//!   checkpoint, which takes minutes).
//!
//! It never decides anything itself: a failure is `router.unavailable`, and
//! the Core falls back to the Default Model.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::model_routing::ROUTER_QUESTION;
use cortex_domain::ports::{ModelRouterPort, RouterStatus};
use serde_json::{Value, json};

use crate::config::RouterConfig;
use crate::processes::job::{self, Job};

const NAME: &str = "KEV-4B";
/// How long a check that the server is up may take.
const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
/// The most bytes of an answer read.
const MAX_RESPONSE_BYTES: u64 = 1024 * 1024;

pub struct KevRouter {
    config: RouterConfig,
    /// Where the server's output goes, for the Diagnostics of Settings.
    log_file: PathBuf,
    server: Mutex<Server>,
}

#[derive(Default)]
struct Server {
    child: Option<Child>,
    job: Option<Job>,
    /// It answered `/v1/models` once.
    ready: bool,
    /// Why it is not running, once it failed or ended.
    problem: Option<String>,
}

impl KevRouter {
    pub fn new(config: RouterConfig, log_file: PathBuf) -> Self {
        Self {
            config,
            log_file,
            server: Mutex::default(),
        }
    }

    /// The command line it runs, without the executable. The host is given
    /// although `kev.serve` binds loopback by default, so that a later default
    /// never puts the unauthenticated endpoint on the network (SEC-004).
    pub fn arguments(config: &RouterConfig) -> Vec<String> {
        [
            "run",
            "--extra",
            "serve",
            "python",
            "-m",
            "kev.serve",
            "--run",
            &config.run,
            "--host",
            "127.0.0.1",
            "--port",
            &config.port.to_string(),
        ]
        .map(str::to_owned)
        .to_vec()
    }

    /// Launches the server and returns at once; it loads in the background.
    /// `Err` is why it could not launch, in words the Settings screen shows
    /// as they are, also kept for [`Self::status`].
    pub fn start(&self) -> Result<(), String> {
        let mut server = lock(&self.server);
        if server.child.is_some() {
            return Ok(());
        }
        // Windows says "the directory name is invalid" for a missing working
        // folder, which points away from the cause (QUAL-003).
        let launched = if self.config.kev_dir.is_dir() {
            self.launch().map_err(|error| self.launch_problem(&error))
        } else {
            Err(format!(
                "The KEV checkout was not found at {}. Set router.kev_dir in config.json \
                 to the folder where jaredpalmer/kev is cloned.",
                self.config.kev_dir.display()
            ))
        };
        match launched {
            Ok((child, job)) => {
                server.child = Some(child);
                server.job = job;
                server.problem = None;
                Ok(())
            }
            Err(problem) => {
                server.problem = Some(problem.clone());
                Err(problem)
            }
        }
    }

    fn launch_problem(&self, error: &io::Error) -> String {
        if error.kind() == io::ErrorKind::NotFound {
            let uv = self.config.uv.clone().unwrap_or_else(|| "uv".into());
            return format!(
                "uv was not found ({}). Install uv, or set router.uv in config.json to its full path.",
                uv.display()
            );
        }
        format!("kev.serve could not be launched: {error}")
    }

    fn launch(&self) -> io::Result<(Child, Option<Job>)> {
        if let Some(folder) = self.log_file.parent() {
            fs::create_dir_all(folder)?;
        }
        let output = File::create(&self.log_file)?;
        let mut command = Command::new(self.config.uv.clone().unwrap_or_else(|| "uv".into()));
        command
            .args(Self::arguments(&self.config))
            .current_dir(&self.config.kev_dir)
            .stdin(Stdio::null())
            .stdout(output.try_clone()?)
            .stderr(output);
        if let Some(dtype) = &self.config.dtype {
            command.env("KEV_DTYPE", dtype);
        }
        // Its own job, so that `stop` ends uv and the Python it starts; the
        // job of Cortex still ends them if Cortex dies first.
        let job = Job::new().ok();
        if job.is_some() {
            job::create_suspended(&mut command);
        }
        let child = command.spawn()?;
        if let Some(job) = &job {
            let contained = job.assign(&child).and_then(|()| job::resume(&child));
            if let Err(error) = contained {
                let mut child = child;
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
        Ok((child, job))
    }

    /// `Ok` when the server is running; the reason otherwise.
    fn running(&self) -> Result<(), String> {
        let mut server = lock(&self.server);
        let exited = match server.child.as_mut() {
            None => {
                return Err(server
                    .problem
                    .clone()
                    .unwrap_or_else(|| "kev.serve is not running".to_owned()));
            }
            Some(child) => child.try_wait().ok().flatten(),
        };
        if let Some(status) = exited {
            server.child = None;
            server.job = None;
            server.ready = false;
            let problem = format!(
                "kev.serve exited ({status}); see {}",
                self.log_file.display()
            );
            server.problem = Some(problem.clone());
            return Err(problem);
        }
        Ok(())
    }

    /// Whether it answers `/v1/models` now; remembered once it did.
    fn up(&self) -> bool {
        if lock(&self.server).ready {
            return true;
        }
        let up = request(self.config.port, "GET", "/v1/models", None, PROBE_TIMEOUT)
            .is_ok_and(|(status, _)| status == 200);
        if up {
            lock(&self.server).ready = true;
        }
        up
    }
}

impl ModelRouterPort for KevRouter {
    fn route(
        &self,
        question: &Value,
        correlation_id: &CorrelationId,
    ) -> Result<String, CortexError> {
        self.running()
            .map_err(|reason| unavailable(reason, correlation_id))?;
        let body = json!({"state": "", "model": "kev-latest", "questions": question}).to_string();
        let timeout = self.timeout();
        let (status, response) = request(
            self.config.port,
            "POST",
            "/v1/systemone",
            Some(&body),
            timeout,
        )
        .map_err(|error| unavailable(format!("{NAME} did not answer: {error}"), correlation_id))?;
        if status != 200 {
            let excerpt: String = response.chars().take(200).collect();
            return Err(unavailable(
                format!("{NAME} answered HTTP {status}: {excerpt}"),
                correlation_id,
            ));
        }
        lock(&self.server).ready = true;
        choice(&response).ok_or_else(|| {
            unavailable(
                format!("{NAME}'s answer has no `answers.{ROUTER_QUESTION}.choice`"),
                correlation_id,
            )
        })
    }

    fn timeout(&self) -> Duration {
        Duration::from_millis(u64::from(self.config.timeout_ms))
    }

    fn status(&self) -> RouterStatus {
        let name = Some(NAME.to_owned());
        match self.running() {
            Err(reason) => RouterStatus {
                name,
                state: "unavailable",
                detail: Some(reason),
            },
            Ok(()) if self.up() => RouterStatus {
                name,
                state: "ready",
                detail: None,
            },
            Ok(()) => RouterStatus {
                name,
                state: "starting",
                detail: Some(format!(
                    "kev.serve is loading {} (the first run downloads it); see {}",
                    self.config.run,
                    self.log_file.display()
                )),
            },
        }
    }

    /// Launches `kev.serve` the first time Automatic Decisions needs it; a
    /// failure is kept for `status`.
    fn warm(&self) {
        let _ = self.start();
    }

    fn stop(&self) {
        let mut server = lock(&self.server);
        if let Some(job) = server.job.take() {
            let _ = job.terminate(1);
        }
        if let Some(mut child) = server.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        server.ready = false;
        server.problem = Some("kev.serve was stopped with Cortex".to_owned());
    }
}

/// The choice of the router's one question in a `/v1/systemone` answer.
fn choice(response: &str) -> Option<String> {
    let answer: Value = serde_json::from_str(response).ok()?;
    answer["answers"][ROUTER_QUESTION]["choice"]
        .as_str()
        .map(str::to_owned)
}

/// One HTTP/1.1 exchange with `127.0.0.1:port`, closed after the answer:
/// its status and body (a chunked one is joined).
fn request(
    port: u16,
    method: &str,
    path: &str,
    body: Option<&str>,
    timeout: Duration,
) -> io::Result<(u16, String)> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    let body = body.unwrap_or_default();
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    let mut raw = Vec::new();
    stream.take(MAX_RESPONSE_BYTES).read_to_end(&mut raw)?;
    parse_response(&String::from_utf8_lossy(&raw))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "not an HTTP answer"))
}

fn parse_response(raw: &str) -> Option<(u16, String)> {
    let (head, body) = raw.split_once("\r\n\r\n")?;
    let status = head.split_whitespace().nth(1)?.parse().ok()?;
    let chunked = head.lines().any(|line| {
        line.to_ascii_lowercase()
            .replace(' ', "")
            .starts_with("transfer-encoding:chunked")
    });
    if !chunked {
        return Some((status, body.to_owned()));
    }
    let mut joined = String::new();
    let mut rest = body;
    loop {
        let (size, after) = rest.split_once("\r\n")?;
        let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
        if size == 0 {
            return Some((status, joined));
        }
        joined.push_str(after.get(..size)?);
        rest = after.get(size..)?.strip_prefix("\r\n")?;
    }
}

fn unavailable(reason: String, correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "router.unavailable",
        ErrorCategory::Integration,
        reason,
        correlation_id,
    )
    .with_remediation("Check the router in Settings; Tasks use the Default Model meanwhile.")
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;
    use std::thread;

    use cortex_domain::testing::SequentialIds;

    use super::*;

    fn config(port: u16) -> RouterConfig {
        RouterConfig {
            kev_dir: std::env::temp_dir(),
            run: "jaredpalmer/kev-4b@v1.0".to_owned(),
            port,
            timeout_ms: 2_000,
            dtype: None,
            uv: None,
        }
    }

    /// A server on a free port that answers each connection with the next of
    /// `answers` and hands back what it was sent.
    fn serve(answers: Vec<String>) -> (u16, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = thread::spawn(move || {
            let mut seen = Vec::new();
            for answer in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut head = String::new();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = value.trim().parse().unwrap();
                    }
                    head.push_str(&line);
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                seen.push(format!("{head}{}", String::from_utf8(body).unwrap()));
                stream.write_all(answer.as_bytes()).unwrap();
            }
            seen
        });
        (port, handle)
    }

    fn http(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn it_runs_kev_serve_with_the_configured_checkpoint_and_port() {
        assert_eq!(
            KevRouter::arguments(&config(8008)),
            [
                "run",
                "--extra",
                "serve",
                "python",
                "-m",
                "kev.serve",
                "--run",
                "jaredpalmer/kev-4b@v1.0",
                "--host",
                "127.0.0.1",
                "--port",
                "8008"
            ]
        );
    }

    #[test]
    fn the_answer_is_the_choice_of_the_department_question_and_the_request_wraps_it() {
        let answer = r#"{"model":"kev-latest","answers":{"department":{"type":"choice","choice":"Haiku","confidence":0.9}},"latency_ms":41}"#;
        let (port, server) = serve(vec![http("200 OK", answer)]);
        let question = json!({"department": {"type": "choice", "criteria": {"Opus": null}}});

        let sent = request(
            port,
            "POST",
            "/v1/systemone",
            Some(&json!({"state": "", "model": "kev-latest", "questions": question}).to_string()),
            Duration::from_secs(2),
        )
        .unwrap();

        assert_eq!(sent.0, 200);
        assert_eq!(choice(&sent.1).as_deref(), Some("Haiku"));
        let seen = server.join().unwrap();
        assert!(seen[0].starts_with("POST /v1/systemone HTTP/1.1\r\n"));
        let body = seen[0].split("\r\n\r\n").nth(1).unwrap();
        let body: Value = serde_json::from_str(body).unwrap();
        assert_eq!(body["questions"], question);
        assert_eq!(body["state"], "");
    }

    #[test]
    fn a_chunked_answer_is_joined_and_a_broken_one_is_refused() {
        let raw = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n";
        assert_eq!(parse_response(raw), Some((200, "hello world".to_owned())));
        assert_eq!(parse_response("garbage"), None);
        assert_eq!(choice(r#"{"answers":{}}"#), None);
        assert_eq!(choice("not json"), None);
    }

    #[test]
    fn a_router_that_is_not_running_is_unavailable_and_says_why() {
        let router = KevRouter::new(config(1), std::env::temp_dir().join("kev-test.log"));
        let cid = CorrelationId::generate(&SequentialIds::new("c"));

        let error = router.route(&json!({}), &cid).unwrap_err();
        assert_eq!(error.code(), "router.unavailable");
        let status = router.status();
        assert_eq!(
            (status.name.as_deref(), status.state),
            (Some(NAME), "unavailable")
        );
        assert_eq!(router.timeout(), Duration::from_secs(2));
    }

    /// The real KEV-4B, launched by Cortex from the checkout named by
    /// `CORTEX_KEV_DIR`, answers one benchmark question (T01) with an option.
    /// Minutes of CPU on a machine without a GPU; run it by hand.
    #[test]
    #[ignore = "launches kev.serve: needs CORTEX_KEV_DIR, uv and the downloaded weights"]
    fn kev_serve_launched_by_cortex_answers_a_benchmark_question() {
        let Some(kev_dir) = std::env::var_os("CORTEX_KEV_DIR") else {
            return;
        };
        let log_file = std::env::temp_dir().join("cortex-kev-e2e.log");
        let router = KevRouter::new(
            RouterConfig {
                kev_dir: kev_dir.into(),
                timeout_ms: 120_000,
                dtype: Some("bf16".to_owned()),
                ..config(8008)
            },
            log_file.clone(),
        );
        router.start().unwrap();
        let started = std::time::Instant::now();
        while router.status().state != "ready" {
            let status = router.status();
            assert_ne!(status.state, "unavailable", "{:?}", status.detail);
            assert!(
                started.elapsed() < Duration::from_secs(900),
                "never ready: see {}",
                log_file.display()
            );
            thread::sleep(Duration::from_secs(2));
        }
        let question = json!({"department": {
            "type": "choice",
            "instructions": "A support platform receives 50,000 short tickets per day. Each ticket must be assigned one of 12 fixed categories and a priority from a documented rubric. P95 latency must stay below 300 ms. Low-confidence or out-of-schema outputs go to a human queue, and weekly audits measure accuracy. Choose one model for the primary classification pass. Optimize total cost while meeting the latency and accuracy targets.\n\nWhich model should handle this task? Choose exactly one model, balancing expected quality, latency, and total cost, including likely retries and rework.",
            "criteria": {"Opus": "Higher-cost, higher-capability choice.", "Sonnet": "Balanced capability, speed, and cost.", "Haiku": "Lowest-cost, fastest choice."},
        }});
        let asked = std::time::Instant::now();

        let answer = router.route(
            &question,
            &CorrelationId::generate(&SequentialIds::new("c")),
        );

        router.stop();
        let answer = answer.unwrap();
        eprintln!(
            "KEV-4B answered {answer} in {:.1} s",
            asked.elapsed().as_secs_f64()
        );
        assert!(
            ["Opus", "Sonnet", "Haiku"].contains(&answer.as_str()),
            "{answer}"
        );
        assert_eq!(router.status().state, "unavailable", "stopped with Cortex");
    }

    #[test]
    fn a_launch_that_fails_is_kept_as_the_reason() {
        let mut config = config(1);
        config.uv = Some(std::env::temp_dir().join("no-such-uv.exe"));
        let router = KevRouter::new(config, std::env::temp_dir().join("kev-test-2.log"));

        let error = router.start().unwrap_err();

        assert!(error.starts_with("uv was not found"), "{error}");
        assert!(error.contains("no-such-uv.exe"), "{error}");
        assert_eq!(router.status().detail.as_deref(), Some(error.as_str()));
    }

    #[test]
    fn a_missing_checkout_is_named_with_its_path_and_how_to_fix_it() {
        let mut config = config(1);
        config.kev_dir = std::env::temp_dir().join("no-such-kev-checkout");
        let router = KevRouter::new(config, std::env::temp_dir().join("kev-test-3.log"));

        let error = router.start().unwrap_err();

        assert!(
            error.starts_with("The KEV checkout was not found at "),
            "{error}"
        );
        assert!(error.contains("no-such-kev-checkout"), "{error}");
        assert!(error.contains("router.kev_dir"), "{error}");
        assert_eq!(router.status().detail.as_deref(), Some(error.as_str()));
    }
}
