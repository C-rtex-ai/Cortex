//! The HTTP/1.1 subset the MCP endpoint and its OAuth routes need, over
//! `std::net` (ADR 0008, ADR 0010): one request per connection, a body only by
//! `Content-Length`, and every response with `Content-Length` and
//! `Connection: close`. Nothing here panics on
//! arbitrary bytes: whatever a peer sends is either a request head or a
//! refusal.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::{Duration, Instant};

use serde_json::Value;

/// Request line and headers, terminator included.
pub(crate) const MAX_HEAD_BYTES: usize = 16 * 1024;
/// Body of a request.
pub(crate) const MAX_BODY_BYTES: usize = 1024 * 1024;
/// How long reading a whole request, or writing a response, may take.
pub(crate) const IO_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest a single read or write blocks before the connection checks whether
/// the server was stopped. Closing a socket from another thread does not wake
/// a thread blocked on it on every platform (on Windows `shutdown` does not),
/// so a thread that waits for a peer does so in slices.
const SLICE: Duration = Duration::from_millis(100);
/// How long a refused peer may keep the connection to send what is left of
/// its request, so closing it does not reset the connection under the
/// refusal it has not read yet.
const DISCARD_WINDOW: Duration = Duration::from_secs(1);

/// How long an operation on a connection may take, and whether the server
/// was stopped in the meantime.
#[derive(Clone, Copy)]
pub(crate) struct Wait<'a> {
    deadline: Instant,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> Wait<'a> {
    pub(crate) fn new(timeout: Duration, cancelled: &'a dyn Fn() -> bool) -> Self {
        Self {
            deadline: Instant::now() + timeout,
            cancelled,
        }
    }

    /// The time to block for the next read or write, or the reason to stop.
    fn next_slice(&self) -> io::Result<Duration> {
        if (self.cancelled)() {
            return Err(ErrorKind::ConnectionAborted.into());
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(remaining.min(SLICE))
    }
}

/// An error that only says a slice passed without the peer doing anything.
fn is_slice_over(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Interrupted | ErrorKind::TimedOut | ErrorKind::WouldBlock
    )
}

/// A request line and its headers.
#[derive(Debug)]
pub(crate) struct Head {
    pub(crate) method: String,
    pub(crate) target: String,
    headers: Vec<(String, String)>,
}

impl Head {
    /// Every value of the header `name`, in order; the name is case-insensitive.
    pub(crate) fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a str> {
        self.headers
            .iter()
            .filter(move |(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// The first value of the header `name`.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Why a head could not be read.
#[derive(Debug)]
pub(crate) enum HeadError {
    /// The peer went away or timed out: there is nobody to answer.
    Gone,
    TooLarge,
    Malformed(&'static str),
}

/// Reads the head and returns it with the bytes read past it (the start of the
/// body). Gives up when `wait` says so.
pub(crate) fn read_head(
    stream: &mut TcpStream,
    wait: Wait<'_>,
) -> Result<(Head, Vec<u8>), HeadError> {
    let mut buffer = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 2048];
    loop {
        if let Some(end) = find_terminator(&buffer) {
            if end + 4 > MAX_HEAD_BYTES {
                return Err(HeadError::TooLarge);
            }
            let head = parse_head(&buffer[..end]).map_err(HeadError::Malformed)?;
            return Ok((head, buffer.split_off(end + 4)));
        }
        if buffer.len() >= MAX_HEAD_BYTES {
            return Err(HeadError::TooLarge);
        }
        match read_some(stream, &mut chunk, wait) {
            Ok(0) | Err(_) => return Err(HeadError::Gone),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
        }
    }
}

fn find_terminator(buffer: &[u8]) -> Option<usize> {
    buffer.windows(4).position(|window| window == b"\r\n\r\n")
}

/// Parses a head without its final blank line.
pub(crate) fn parse_head(bytes: &[u8]) -> Result<Head, &'static str> {
    let text = std::str::from_utf8(bytes).map_err(|_| "The request head is not valid UTF-8")?;
    let mut lines = text.split("\r\n");
    let request_line = lines.next().unwrap_or_default();
    let mut parts = request_line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("The request line is malformed");
    };
    if method.is_empty() || !method.bytes().all(is_token_byte) {
        return Err("The request method is malformed");
    }
    if target.is_empty() || target.bytes().any(|byte| byte.is_ascii_control()) {
        return Err("The request target is malformed");
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err("Only HTTP/1.1 and HTTP/1.0 are supported");
    }
    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err("A header line has no colon");
        };
        if name.is_empty() || !name.bytes().all(is_token_byte) {
            return Err("A header name is malformed");
        }
        let value = value.trim_matches([' ', '\t']);
        if value
            .bytes()
            .any(|byte| byte.is_ascii_control() && byte != b'\t')
        {
            return Err("A header value has a control character");
        }
        headers.push((name.to_owned(), value.to_owned()));
    }
    Ok(Head {
        method: method.to_owned(),
        target: target.to_owned(),
        headers,
    })
}

/// `tchar` of RFC 9110.
fn is_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Completes the body that `start` began, up to exactly `length` bytes.
pub(crate) fn read_body(
    stream: &mut TcpStream,
    mut start: Vec<u8>,
    length: usize,
    wait: Wait<'_>,
) -> io::Result<Vec<u8>> {
    start.truncate(length);
    let mut chunk = [0_u8; 8192];
    while start.len() < length {
        let wanted = chunk.len().min(length - start.len());
        match read_some(stream, &mut chunk[..wanted], wait)? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            read => start.extend_from_slice(&chunk[..read]),
        }
    }
    Ok(start)
}

/// One read that gives up when `wait` says so.
fn read_some(stream: &mut TcpStream, buffer: &mut [u8], wait: Wait<'_>) -> io::Result<usize> {
    loop {
        stream.set_read_timeout(Some(wait.next_slice()?))?;
        match stream.read(buffer) {
            Err(error) if is_slice_over(&error) => {}
            result => return result,
        }
    }
}

/// An HTTP response.
#[derive(Debug)]
pub(crate) struct Response {
    pub(crate) status: u16,
    headers: Vec<(&'static str, String)>,
    body: Vec<u8>,
}

impl Response {
    pub(crate) fn json(status: u16, body: &Value) -> Self {
        Self {
            status,
            headers: vec![("Content-Type", "application/json".to_owned())],
            body: body.to_string().into_bytes(),
        }
    }

    /// A page of the OAuth routes (ADR 0010): it runs no script, loads nothing,
    /// cannot be framed and sends no referrer, and it is never cached, because
    /// it shows a code.
    pub(crate) fn html(status: u16, page: String) -> Self {
        Self {
            status,
            headers: vec![
                ("Content-Type", "text/html; charset=utf-8".to_owned()),
                (
                    "Content-Security-Policy",
                    "default-src 'none'; style-src 'unsafe-inline'".to_owned(),
                ),
                ("X-Frame-Options", "DENY".to_owned()),
                ("Referrer-Policy", "no-referrer".to_owned()),
                ("X-Content-Type-Options", "nosniff".to_owned()),
                ("Cache-Control", "no-store".to_owned()),
            ],
            body: page.into_bytes(),
        }
    }

    /// `302 Found` to `location`, which carries a code or leads to a page that
    /// does: no referrer, no cache.
    pub(crate) fn redirect(location: &str) -> Self {
        Self::empty(302)
            .with_header("Location", location)
            .with_header("Referrer-Policy", "no-referrer")
            .with_header("Cache-Control", "no-store")
    }

    pub(crate) fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    /// Adds a header. A value cannot end its line early: a CR or LF in it,
    /// which would start another header or the body, is dropped.
    pub(crate) fn with_header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        let mut value = value.into();
        value.retain(|character| character != '\r' && character != '\n');
        self.headers.push((name, value));
        self
    }

    #[cfg(test)]
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    #[cfg(test)]
    pub(crate) fn body_text(&self) -> &str {
        std::str::from_utf8(&self.body).expect("the body is text")
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut bytes =
            format!("HTTP/1.1 {} {}\r\n", self.status, reason(self.status)).into_bytes();
        for (name, value) in &self.headers {
            bytes.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
        }
        bytes.extend_from_slice(
            format!(
                "Content-Length: {}\r\nConnection: close\r\n\r\n",
                self.body.len()
            )
            .as_bytes(),
        );
        bytes.extend_from_slice(&self.body);
        bytes
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        _ => "Error",
    }
}

/// Writes the response, giving up when `wait` says so.
pub(crate) fn write_response(
    stream: &mut TcpStream,
    response: &Response,
    wait: Wait<'_>,
) -> io::Result<()> {
    let bytes = response.to_bytes();
    let mut written = 0;
    while written < bytes.len() {
        stream.set_write_timeout(Some(wait.next_slice()?))?;
        match stream.write(&bytes[written..]) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(count) => written += count,
            Err(error) if is_slice_over(&error) => {}
            Err(error) => return Err(error),
        }
    }
    stream.flush()
}

/// After a refusal that left part of the request unread: half-closes the
/// connection, so the peer sees the end of the response, and lets it finish
/// sending (bounded in time and size). Closing a socket that still has unread
/// data resets the connection, and a reset can erase the response the peer
/// has not read yet.
pub(crate) fn discard_unread(stream: &mut TcpStream, cancelled: &dyn Fn() -> bool) {
    let _ = stream.shutdown(Shutdown::Write);
    let wait = Wait::new(DISCARD_WINDOW, cancelled);
    let mut sink = [0_u8; 4096];
    let mut total = 0;
    while total < MAX_HEAD_BYTES + MAX_BODY_BYTES {
        match read_some(stream, &mut sink, wait) {
            Ok(0) | Err(_) => break,
            Ok(read) => total += read,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn head(text: &str) -> Result<Head, &'static str> {
        parse_head(text.as_bytes())
    }

    #[test]
    fn parses_the_request_line_and_headers_case_insensitively() {
        let head = head(
            "POST /mcp?x=1 HTTP/1.1\r\nHost: 127.0.0.1:1\r\nCONTENT-length:  12 \r\nX-Dup: a\r\nx-dup: b",
        )
        .unwrap();

        assert_eq!(head.method, "POST");
        assert_eq!(head.target, "/mcp?x=1");
        assert_eq!(head.header("content-LENGTH"), Some("12"));
        assert_eq!(head.all("X-DUP").collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(head.header("origin"), None);
    }

    #[test]
    fn refuses_a_malformed_head_instead_of_panicking() {
        let malformed = [
            "",
            "POST",
            "POST /mcp",
            "POST /mcp HTTP/1.1 extra",
            "POST  /mcp HTTP/1.1",
            "PO ST /mcp HTTP/1.1",
            "POST /mcp HTTP/2.0",
            "POST /mcp HTTP/1.1\r\nno colon here",
            "POST /mcp HTTP/1.1\r\n: empty-name",
            "POST /mcp HTTP/1.1\r\nBad Name: x",
            "POST /mcp HTTP/1.1\r\nName: va\u{1}lue",
            "POST /mcp HTTP/1.1\r\nName: va\nlue",
            "POST /mc\u{0}p HTTP/1.1",
        ];
        for text in malformed {
            assert!(head(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn invalid_utf8_and_arbitrary_bytes_are_refused_without_panicking() {
        assert!(parse_head(b"POST /mcp HTTP/1.1\r\nHost: \xFF\xFE").is_err());
        // Pseudo-random bytes, alone and after a valid request line.
        let mut state = 0x2545_F491_u32;
        for round in 0..2_000 {
            let mut bytes = if round % 2 == 0 {
                b"POST /mcp HTTP/1.1\r\nHost: x\r\n".to_vec()
            } else {
                Vec::new()
            };
            for _ in 0..(round % 97) {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                bytes.push((state >> 24) as u8);
            }
            let _ = parse_head(&bytes);
        }
    }

    #[test]
    fn finds_the_end_of_the_head() {
        assert_eq!(find_terminator(b"GET / HTTP/1.1\r\n\r\nbody"), Some(14));
        assert_eq!(find_terminator(b"GET / HTTP/1.1\r\n"), None);
        assert_eq!(find_terminator(b""), None);
    }

    #[test]
    fn a_response_always_carries_its_length_and_closes() {
        let bytes = Response::json(200, &serde_json::json!({"a": 1})).to_bytes();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(text.contains("Content-Type: application/json\r\n"));
        assert!(text.contains("Content-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}"));

        let empty = String::from_utf8(Response::empty(202).to_bytes()).unwrap();
        assert!(empty.starts_with("HTTP/1.1 202 Accepted\r\n"));
        assert!(empty.ends_with("Content-Length: 0\r\nConnection: close\r\n\r\n"));
    }
}
