//! The loopback listener of a sign-in attempt (RFC 8252 §7.3): the account service sends the browser back to
//! `http://127.0.0.1:<port>/callback/<state>`, on a port the system picks for that attempt only.
//!
//! It reads no more of a request than its head, answers only with fixed pages that run no script and repeat nothing
//! of the request, and never logs what it received: the request-target carries the authorization code.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::thread;
use std::time::{Duration, Instant};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::identity::{CallbackPage, LoopbackCallback, LoopbackPort};
use cortex_domain::ids::CorrelationId;

pub const CALLBACK_FAILED: &str = "auth.callback_failed";

/// How often a waiting attempt looks for a connection, its deadline and its cancellation.
const POLL: Duration = Duration::from_millis(50);
const READ_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_REQUEST_LINE: usize = 8 * 1024;
/// The most of a request head that is read; a longer one is dropped.
const MAX_HEAD: usize = 64 * 1024;

/// Starts one listener per attempt.
pub struct LoopbackListener;

impl LoopbackPort for LoopbackListener {
    fn listen(
        &self,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn LoopbackCallback>, CortexError> {
        let failed = |error: std::io::Error| {
            CortexError::new(
                CALLBACK_FAILED,
                ErrorCategory::Integration,
                "Cortex could not listen on this computer for the end of the sign-in",
                correlation_id,
            )
            .with_cause(error)
            .with_remediation(
                "Check that a firewall does not block Cortex on 127.0.0.1, then try again.",
            )
        };
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(failed)?;
        listener.set_nonblocking(true).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        Ok(Box::new(Listening {
            listener,
            port,
            pending: None,
        }))
    }
}

struct Listening {
    listener: TcpListener,
    port: u16,
    /// The request `next` returned, until it is answered.
    pending: Option<TcpStream>,
}

impl LoopbackCallback for Listening {
    fn redirect_base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    fn next(
        &mut self,
        deadline: Instant,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Option<String>, CortexError> {
        if self.pending.is_some() {
            self.answer(CallbackPage::NotFound);
        }
        loop {
            if cancelled() {
                return Ok(None);
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            match self.listener.accept() {
                // The whole head gets READ_TIMEOUT at most, and never past the attempt's deadline.
                Ok((mut stream, _)) => match read_request(
                    &mut stream,
                    (Instant::now() + READ_TIMEOUT).min(deadline),
                    cancelled,
                ) {
                    Some((method, target)) if method == "GET" => {
                        self.pending = Some(stream);
                        return Ok(Some(target));
                    }
                    Some(_) => respond(stream, CallbackPage::NotFound),
                    None => {}
                },
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(POLL.min(deadline - now));
                }
                // A connection that went away before it was taken is not the listener's failure.
                Err(_) => thread::sleep(POLL.min(deadline - now)),
            }
        }
    }

    fn answer(&mut self, page: CallbackPage) {
        if let Some(stream) = self.pending.take() {
            respond(stream, page);
        }
    }
}

/// The method and request-target of the request on `stream`, once its whole head is read; `None` for anything that
/// is not a well-formed HTTP/1 request head within the limits by `until`, or once `cancelled`.
fn read_request(
    stream: &mut TcpStream,
    until: Instant,
    cancelled: &dyn Fn() -> bool,
) -> Option<(String, String)> {
    // An accepted socket inherits the listener's non-blocking mode on some systems.
    stream.set_nonblocking(false).ok()?;
    stream.set_write_timeout(Some(READ_TIMEOUT)).ok()?;
    let mut head = Vec::new();
    let mut chunk = [0_u8; 2048];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let now = Instant::now();
        if head.len() > MAX_HEAD || now >= until || cancelled() {
            return None;
        }
        // Short reads, so a slow client cannot outlast `until` or a cancellation.
        stream.set_read_timeout(Some(POLL.min(until - now))).ok()?;
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(read) => head.extend_from_slice(&chunk[..read]),
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return None,
        }
    }
    let line_end = head.iter().position(|byte| *byte == b'\n')?;
    if line_end > MAX_REQUEST_LINE {
        return None;
    }
    let line = std::str::from_utf8(&head[..line_end])
        .ok()?
        .trim_end_matches('\r');
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || !version.starts_with("HTTP/1.") || target.is_empty() {
        return None;
    }
    Some((method.to_owned(), target.to_owned()))
}

/// Writes the fixed page `page` and closes the connection.
fn respond(mut stream: TcpStream, page: CallbackPage) {
    let (status, text) = match page {
        CallbackPage::Done => (
            "200 OK",
            "Done. You can close this tab and return to Cortex.",
        ),
        CallbackPage::Failed => (
            "200 OK",
            "This did not finish. You can close this tab; Cortex shows what happened.",
        ),
        CallbackPage::NotFound => ("404 Not Found", "Not found."),
    };
    let body = format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Cortex</title></head><body><p>{text}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
    let _ = stream.shutdown(Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};

    use super::*;
    use crate::ids::UuidV7Ids;

    fn listen() -> Box<dyn LoopbackCallback> {
        LoopbackListener
            .listen(&CorrelationId::generate(&UuidV7Ids))
            .unwrap()
    }

    /// Sends `request` to `base` and returns the whole answer.
    fn send(base: &str, request: &str) -> String {
        let address = base.strip_prefix("http://").unwrap();
        let mut stream = TcpStream::connect(address).unwrap();
        stream.write_all(request.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        answer
    }

    fn get(target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: text/html\r\n\r\n")
    }

    fn soon() -> Instant {
        Instant::now() + Duration::from_secs(10)
    }

    #[test]
    fn requests_reach_the_attempt_and_get_fixed_pages() {
        let mut callback = listen();
        let base = callback.redirect_base();
        assert!(base.starts_with("http://127.0.0.1:"));
        let (sender, answers) = mpsc::channel();
        let client = {
            let base = base.clone();
            thread::spawn(move || {
                let post =
                    "POST /callback/x HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 0\r\n\r\n";
                sender.send(send(&base, post)).unwrap();
                sender.send(send(&base, &get("/x"))).unwrap();
                sender
                    .send(send(&base, &get("/callback/state?code=secret-code")))
                    .unwrap();
            })
        };

        let first = callback.next(soon(), &|| false).unwrap();
        assert_eq!(first.as_deref(), Some("/x"));
        callback.answer(CallbackPage::NotFound);
        let second = callback.next(soon(), &|| false).unwrap();
        assert_eq!(second.as_deref(), Some("/callback/state?code=secret-code"));
        callback.answer(CallbackPage::Done);
        client.join().unwrap();

        let post = answers.recv().unwrap();
        assert!(post.starts_with("HTTP/1.1 404 Not Found\r\n"), "{post}");
        let not_found = answers.recv().unwrap();
        assert!(not_found.starts_with("HTTP/1.1 404 Not Found\r\n"));
        let done = answers.recv().unwrap();
        assert!(done.starts_with("HTTP/1.1 200 OK\r\n"));
        for answer in [&post, &not_found, &done] {
            assert!(answer.contains("\r\nCache-Control: no-store\r\n"));
            assert!(answer.contains("\r\nContent-Security-Policy: default-src 'none'\r\n"));
            assert!(answer.contains("\r\nReferrer-Policy: no-referrer\r\n"));
            assert!(!answer.contains("<script"));
            assert!(!answer.contains("secret-code") && !answer.contains("/callback"));
        }
    }

    #[test]
    fn waiting_ends_at_the_deadline() {
        let mut callback = listen();
        let started = Instant::now();

        let target = callback
            .next(Instant::now() + Duration::from_millis(200), &|| false)
            .unwrap();

        assert_eq!(target, None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[test]
    fn waiting_ends_soon_after_a_cancellation() {
        let mut callback = listen();
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();

        let target = callback
            .next(soon(), &|| cancelled.load(Ordering::SeqCst))
            .unwrap();

        canceller.join().unwrap();
        assert_eq!(target, None);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// A client on `base` that sends one byte every 500 ms, without ever ending its head, until `stop` is set.
    fn drip(base: &str, stop: &Arc<AtomicBool>) -> thread::JoinHandle<()> {
        let address = base.strip_prefix("http://").unwrap().to_owned();
        let mut stream = TcpStream::connect(&address).unwrap();
        let stop = Arc::clone(stop);
        thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) && stream.write_all(b"G").is_ok() {
                thread::sleep(Duration::from_millis(500));
            }
        })
    }

    #[test]
    fn a_slow_client_holds_the_listener_two_seconds_at_most() {
        let mut callback = listen();
        let base = callback.redirect_base();
        let stop = Arc::new(AtomicBool::new(false));
        let slow = drip(&base, &stop);
        let client = thread::spawn(move || send(&base, &get("/callback/s?code=c")));
        let started = Instant::now();

        let target = callback.next(soon(), &|| false).unwrap();
        let elapsed = started.elapsed();
        callback.answer(CallbackPage::Done);
        stop.store(true, Ordering::SeqCst);

        assert_eq!(target.as_deref(), Some("/callback/s?code=c"));
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        client.join().unwrap();
        slow.join().unwrap();
    }

    #[test]
    fn a_slow_client_does_not_outlast_a_cancellation_or_the_deadline() {
        let mut callback = listen();
        let base = callback.redirect_base();
        let stop = Arc::new(AtomicBool::new(false));
        let slow = drip(&base, &stop);
        let cancelled = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&cancelled);
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(300));
            flag.store(true, Ordering::SeqCst);
        });
        let started = Instant::now();

        let target = callback
            .next(soon(), &|| cancelled.load(Ordering::SeqCst))
            .unwrap();

        assert_eq!(target, None);
        assert!(started.elapsed() < Duration::from_secs(1));
        canceller.join().unwrap();

        let other = drip(&base, &stop);
        let started = Instant::now();
        let target = callback
            .next(Instant::now() + Duration::from_millis(300), &|| false)
            .unwrap();
        stop.store(true, Ordering::SeqCst);

        assert_eq!(target, None);
        assert!(started.elapsed() < Duration::from_secs(1));
        slow.join().unwrap();
        other.join().unwrap();
    }

    #[test]
    fn a_malformed_request_is_dropped_and_waiting_goes_on() {
        let mut callback = listen();
        let base = callback.redirect_base();
        let client = thread::spawn(move || {
            let address = base.strip_prefix("http://").unwrap().to_owned();
            let mut stream = TcpStream::connect(&address).unwrap();
            stream.write_all(b"NONSENSE\r\n\r\n").unwrap();
            drop(stream);
            send(&base, &get("/callback/s?code=c"))
        });

        let target = callback.next(soon(), &|| false).unwrap();
        callback.answer(CallbackPage::Failed);

        assert_eq!(target.as_deref(), Some("/callback/s?code=c"));
        assert!(client.join().unwrap().starts_with("HTTP/1.1 200 OK\r\n"));
    }
}
