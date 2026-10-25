//! The listener, the accept loop and one thread per connection (ADR 0008).
//! Each connection carries exactly one request. The only lock is the
//! registry's: it is held to count and to register connections, never across
//! I/O or a call into the Core.

use std::collections::HashMap;
use std::io::{self, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cortex_application::{CortexApi, CortexError, Origin};
use serde_json::{Value, json};

use crate::errors;
use crate::http::{self, Head, HeadError, IO_TIMEOUT, MAX_BODY_BYTES, Response, Wait};
use crate::oauth::{self, Endpoint};
use crate::protocol::{self, Reply};
use crate::tools;

/// Path of the only resource.
const PATH: &str = "/mcp";
/// Connections served at once; the next ones are answered `503`.
const MAX_CONNECTIONS: usize = 32;
/// Connections over the limit that are still told why, each on its own short
/// thread; beyond this they are just closed.
const MAX_REFUSALS: usize = 32;
/// How long the wake-up connection of `stop_accepting` may take to connect.
const WAKE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a peer may take to send the request line and headers. A
/// connection that has not authenticated yet also gives its slot up to a
/// newcomer when the server is full, so idle sockets, which need no
/// credential, cannot keep the clients that have one out.
const HEAD_TIMEOUT: Duration = Duration::from_secs(5);

/// The socket of the MCP server, bound but not yet served. The composition
/// root binds it before the Core starts, so that a port in use is known (and
/// logged) without stopping the Core, and the Core knows the endpoint it
/// hands to the Agents it starts.
pub struct McpListener {
    listener: TcpListener,
    port: u16,
}

impl McpListener {
    /// Binds `127.0.0.1:port`; `0` lets the system choose a free port. Only the
    /// loopback interface is ever bound.
    pub fn bind(port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, port))?;
        let port = listener.local_addr()?.port();
        Ok(Self { listener, port })
    }

    /// The port actually bound, also when `0` was asked for.
    pub fn port(&self) -> u16 {
        self.port
    }

    /// `http://127.0.0.1:<port>/mcp`.
    pub fn endpoint(&self) -> String {
        endpoint(self.port)
    }
}

fn endpoint(port: u16) -> String {
    format!("http://127.0.0.1:{port}{PATH}")
}

/// A running MCP server: the accept thread and the connections it spawned.
/// Dropping it stops accepting and closes every open connection, without
/// waiting for the threads.
pub struct McpServer {
    shared: Arc<Shared>,
    endpoint: String,
    accept: Mutex<Option<JoinHandle<()>>>,
}

impl McpServer {
    /// Serves `listener` on a new thread, over the use cases of `api`.
    /// `public_url` (ADR 0010) is the validated HTTPS origin that reaches this
    /// server from outside, through a tunnel: its host is accepted besides the
    /// local ones and it is the base of the OAuth endpoints.
    pub fn start(
        listener: McpListener,
        api: Arc<CortexApi>,
        public_url: Option<String>,
    ) -> io::Result<Self> {
        let McpListener { listener, port } = listener;
        let shared = Arc::new(Shared {
            api,
            port,
            public_url,
            stopped: AtomicBool::new(false),
            registry: Mutex::new(Registry {
                accepting: true,
                ..Registry::default()
            }),
            changed: Condvar::new(),
        });
        let accept = thread::Builder::new()
            .name("cortex-mcp-accept".to_owned())
            .spawn({
                let shared = Arc::clone(&shared);
                move || accept_loop(&shared, listener)
            })?;
        Ok(Self {
            shared,
            endpoint: endpoint(port),
            accept: Mutex::new(Some(accept)),
        })
    }

    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// The public HTTPS origin of the server, when there is one.
    pub fn public_url(&self) -> Option<&str> {
        self.shared.public_url.as_deref()
    }

    /// Stops accepting connections and closes the ones open. The threads
    /// waiting for their peers notice within a fraction of a second and end;
    /// a call already running in the Core still finishes, and its thread then
    /// finds the connection closed and ends without writing. Does not wait:
    /// see [`McpServer::join`]. Idempotent.
    pub fn stop_accepting(&self) {
        let first = {
            let mut registry = self.shared.registry();
            let first = !registry.stopping;
            registry.stopping = true;
            self.shared.stopped.store(true, Ordering::SeqCst);
            // `shutdown` only marks the socket; it never blocks. Doing it under
            // the lock means a connection is either in the registry now, and
            // closed here, or it is refused by the accept loop.
            for open in registry.open.values() {
                let _ = open.stream.shutdown(Shutdown::Both);
            }
            first
        };
        if first {
            // `accept` only returns for a connection: make one, so the loop
            // sees the flag and drops the listener.
            let wake = SocketAddr::from((Ipv4Addr::LOCALHOST, self.shared.port));
            let _ = TcpStream::connect_timeout(&wake, WAKE_TIMEOUT);
        }
    }

    /// Waits until the accept thread and every connection thread have ended,
    /// up to `timeout`; `false` when some are still running. Meant for after
    /// [`McpServer::stop_accepting`].
    pub fn join(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut registry = self.shared.registry();
        while registry.accepting || !registry.open.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return false;
            }
            registry = self
                .shared
                .changed
                .wait_timeout(registry, remaining)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        let connections = std::mem::take(&mut registry.handles);
        drop(registry);
        // Every thread has already left the registry, which is the last thing
        // it does: these joins only collect them.
        let accept = self
            .accept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        for handle in accept.into_iter().chain(connections) {
            let _ = handle.join();
        }
        true
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop_accepting();
    }
}

struct Shared {
    api: Arc<CortexApi>,
    port: u16,
    public_url: Option<String>,
    /// Set by `stop_accepting`; the connection threads, which wait for their
    /// peers in short slices, see it and end.
    stopped: AtomicBool,
    registry: Mutex<Registry>,
    /// Notified whenever the accept thread or a connection thread ends.
    changed: Condvar,
}

impl Shared {
    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Default)]
struct Registry {
    stopping: bool,
    /// The accept thread has not ended.
    accepting: bool,
    next_id: u64,
    /// Every connection thread running, with a handle on its socket to close
    /// it from outside the thread.
    open: HashMap<u64, Open>,
    /// Connections being served, not just refused.
    served: usize,
    /// Threads that may not have ended; the ones that did are dropped.
    handles: Vec<JoinHandle<()>>,
}

struct Open {
    // Shared, never `try_clone`d: on Windows the duplicate handle is
    // inheritable, and every process Cortex starts would hold the connection
    // open until it exits (and reset it then).
    stream: Arc<TcpStream>,
    served: bool,
    flags: Arc<Flags>,
}

/// What the registry and a connection thread tell each other.
#[derive(Default)]
struct Flags {
    /// The request was authenticated: the connection keeps its slot.
    trusted: AtomicBool,
    /// The connection gave its slot up to a newcomer and ends.
    evicted: AtomicBool,
}

/// Runs until the server is told to stop, then closes the listener (so a new
/// connection is refused from here on) and only then says it has ended.
fn accept_loop(shared: &Arc<Shared>, listener: TcpListener) {
    accept_until_stopped(shared, &listener);
    drop(listener);
    shared.registry().accepting = false;
    shared.changed.notify_all();
}

fn accept_until_stopped(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        let stream = match listener.accept() {
            Ok((stream, _)) => Arc::new(stream),
            Err(_) if shared.registry().stopping => return,
            // A connection that failed before it was accepted; or, if the
            // listener itself is broken, do not spin.
            Err(error) => {
                if !matches!(
                    error.kind(),
                    io::ErrorKind::ConnectionAborted
                        | io::ErrorKind::ConnectionReset
                        | io::ErrorKind::Interrupted
                ) {
                    thread::sleep(Duration::from_millis(50));
                }
                continue;
            }
        };
        let Some(connection) = register(shared, &stream) else {
            // Stopping (this may be the wake-up connection), or no room even
            // to refuse: drop the socket.
            if shared.registry().stopping {
                return;
            }
            continue;
        };
        let spawned = thread::Builder::new()
            .name("cortex-mcp-connection".to_owned())
            .spawn({
                let shared = Arc::clone(shared);
                move || {
                    serve(&shared, &stream, &connection);
                    // The registry entry holds the last share: the socket is
                    // closed before the registry says this thread is done.
                    drop(stream);
                    drop(connection);
                }
            });
        if let Ok(thread) = spawned {
            let mut registry = shared.registry();
            registry.handles.retain(|other| !other.is_finished());
            registry.handles.push(thread);
        }
    }
}

/// Enters a new connection in the registry, or `None` when the server is
/// stopping or full. The caller learns from the entry whether it is served or
/// only refused. When every slot is taken, the oldest served connection that
/// has not authenticated gives its slot up, unless as many are already on
/// their way out (which bounds the threads a flood of connections can leave).
fn register(shared: &Arc<Shared>, stream: &Arc<TcpStream>) -> Option<Connection> {
    let handle = Arc::clone(stream);
    let mut registry = shared.registry();
    if registry.stopping {
        return None;
    }
    let mut served = registry.served < MAX_CONNECTIONS;
    if !served {
        let leaving = registry
            .open
            .values()
            .filter(|open| open.flags.evicted.load(Ordering::SeqCst))
            .count();
        let oldest_untrusted = registry
            .open
            .iter()
            .filter(|(_, open)| {
                open.served
                    && !open.flags.trusted.load(Ordering::SeqCst)
                    && !open.flags.evicted.load(Ordering::SeqCst)
            })
            .min_by_key(|(id, _)| **id)
            .map(|(_, open)| open);
        if let Some(open) = oldest_untrusted.filter(|_| leaving < MAX_CONNECTIONS) {
            open.flags.evicted.store(true, Ordering::SeqCst);
            let _ = open.stream.shutdown(Shutdown::Both);
            served = true;
        }
    }
    if !served && registry.open.len() >= MAX_CONNECTIONS + MAX_REFUSALS {
        return None;
    }
    let id = registry.next_id;
    registry.next_id += 1;
    let flags = Arc::new(Flags::default());
    registry.open.insert(
        id,
        Open {
            stream: handle,
            served,
            flags: Arc::clone(&flags),
        },
    );
    if served {
        registry.served += 1;
    }
    Some(Connection {
        shared: Arc::clone(shared),
        id,
        served,
        flags,
    })
}

/// A connection's entry in the registry, removed when it is dropped.
struct Connection {
    shared: Arc<Shared>,
    id: u64,
    served: bool,
    flags: Arc<Flags>,
}

impl Connection {
    /// The server stopped, or this connection gave its slot up.
    fn cancelled(&self) -> bool {
        self.shared.stopped.load(Ordering::SeqCst) || self.flags.evicted.load(Ordering::SeqCst)
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        let mut registry = self.shared.registry();
        registry.open.remove(&self.id);
        if self.served {
            registry.served -= 1;
        }
        drop(registry);
        self.shared.changed.notify_all();
    }
}

/// The whole life of one connection: one request, one response.
fn serve(shared: &Shared, stream: &TcpStream, connection: &Connection) {
    let cancelled = || connection.cancelled();
    let outcome = if connection.served {
        respond(shared, stream, connection)
    } else {
        Some((too_many_connections(), false))
    };
    let Some((response, complete)) = outcome else {
        return;
    };
    let wait = Wait::new(IO_TIMEOUT, &cancelled);
    if http::write_response(stream, &response, wait).is_ok() && !complete {
        http::discard_unread(stream, &cancelled);
    }
}

/// Reads the request and decides the response, in the order of the ADR; the
/// flag says whether the request was read to its end. `None` when the peer is
/// gone.
fn respond(
    shared: &Shared,
    stream: &TcpStream,
    connection: &Connection,
) -> Option<(Response, bool)> {
    let cancelled = || connection.cancelled();
    let wait = Wait::new(IO_TIMEOUT, &cancelled);
    let (head, start) = match http::read_head(stream, Wait::new(HEAD_TIMEOUT, &cancelled)) {
        Ok(read) => read,
        Err(HeadError::Gone) => return None,
        Err(HeadError::TooLarge) => {
            return Some((
                Rejection::new(
                    431,
                    "mcp.head_too_large",
                    "The request line and headers are over 16 KiB",
                )
                .into_response(),
                false,
            ));
        }
        Err(HeadError::Malformed(reason)) => {
            return Some((
                Rejection::new(400, "mcp.bad_request", reason).into_response(),
                false,
            ));
        }
    };
    let route = match route(&head, shared.port, shared.public_url.as_deref()) {
        Ok(route) => route,
        Err(rejection) => return Some((rejection.into_response(), false)),
    };
    let length = match route {
        Route::Mcp { length } => length,
        Route::OAuth(endpoint) => {
            // OAuth routes are anonymous: the connection stays one that can
            // give its slot up.
            let body = match endpoint.body_type() {
                Some(media_type) => {
                    let length = match check_content_type(&head, media_type)
                        .and_then(|()| check_length(&head))
                    {
                        Ok(length) => length,
                        Err(rejection) => return Some((rejection.into_response(), false)),
                    };
                    match read_request_body(stream, &head, start, length, wait) {
                        Ok(body) => body,
                        Err(answer) => return answer,
                    }
                }
                None => Vec::new(),
            };
            let base = base_for(&head, shared);
            let response = oauth::respond(&shared.api, &base, endpoint, &head, &body);
            return Some((response, true));
        }
    };
    let context = match shared.api.authenticate(Origin::Mcp, bearer(&head)) {
        Ok(context) => context,
        Err(error) => {
            let base = base_for(&head, shared);
            let presented = bearer(&head).is_some();
            return Some((unauthenticated(&error, &base, presented), false));
        }
    };
    connection.flags.trusted.store(true, Ordering::SeqCst);
    let body = match read_request_body(stream, &head, start, length, wait) {
        Ok(body) => body,
        Err(answer) => return answer,
    };
    let reply = protocol::handle(&body, &|name, arguments| {
        tools::call(&shared.api, &context, name, arguments)
    });
    let response = match reply {
        Reply::Json(message) => Response::json(200, &message),
        Reply::Accepted => Response::empty(202),
    };
    Some((response, true))
}

/// The body of an accepted request; on failure, what to answer (or `None`
/// when there is nobody to answer). A client that waits for the go-ahead
/// before its body (curl does, for a large one) gets it here.
fn read_request_body(
    mut stream: &TcpStream,
    head: &Head,
    start: Vec<u8>,
    length: usize,
    wait: Wait<'_>,
) -> Result<Vec<u8>, Option<(Response, bool)>> {
    let expects_continue = head
        .header("expect")
        .is_some_and(|expect| expect.eq_ignore_ascii_case("100-continue"));
    if expects_continue && start.len() < length {
        stream
            .write_all(b"HTTP/1.1 100 Continue\r\n\r\n")
            .map_err(|_| None)?;
    }
    http::read_body(stream, start, length, wait).map_err(|error| match error.kind() {
        // The peer stopped sending before the end of its body but may still
        // read: tell it.
        io::ErrorKind::UnexpectedEof => Some((
            Rejection::new(
                400,
                "mcp.incomplete_body",
                "The body ended before Content-Length bytes",
            )
            .into_response(),
            false,
        )),
        io::ErrorKind::TimedOut => Some((
            Rejection::new(
                408,
                "mcp.request_timeout",
                "The body did not arrive in time",
            )
            .into_response(),
            false,
        )),
        // Stopped, or the peer is gone.
        _ => None,
    })
}

/// `B` of ADR 0010 for this request: the public URL when the request came
/// through its host, else the local origin of the server, so a client reads
/// the metadata of the URL it connected to.
fn base_for(head: &Head, shared: &Shared) -> String {
    let through_public = shared.public_url.as_deref().is_some_and(|public_url| {
        head.header("host")
            .is_some_and(|host| is_public_host(&host.to_ascii_lowercase(), public_url))
    });
    match &shared.public_url {
        Some(public_url) if through_public => public_url.clone(),
        _ => format!("http://127.0.0.1:{}", shared.port),
    }
}

/// The refusal of a request, before it is authenticated.
#[derive(Debug, PartialEq, Eq)]
struct Rejection {
    status: u16,
    code: &'static str,
    message: &'static str,
    /// The method the resource answers, for a `405`.
    allow: &'static str,
}

impl Rejection {
    fn new(status: u16, code: &'static str, message: &'static str) -> Self {
        Self {
            status,
            code,
            message,
            allow: "POST",
        }
    }

    fn into_response(self) -> Response {
        let body = json!({ "error": { "code": self.code, "message": self.message } });
        let response = Response::json(self.status, &body);
        if self.status == 405 {
            response.with_header("Allow", self.allow)
        } else {
            response
        }
    }
}

/// What a request asks for, once it passed the checks every route shares.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    /// `POST /mcp`, with the length of its body.
    Mcp {
        length: usize,
    },
    OAuth(Endpoint),
}

/// The checks of ADR 0008 (and 0009), in order: path, method, `Host`; then,
/// for `/mcp`, `Origin` (only while the server is local-only),
/// `Content-Type` and the length of the body.
fn route(head: &Head, port: u16, public_url: Option<&str>) -> Result<Route, Rejection> {
    let path = head
        .target
        .split_once('?')
        .map_or(head.target.as_str(), |(path, _)| path);
    if let Some(endpoint) = Endpoint::of(path) {
        if head.method != endpoint.method() {
            return Err(Rejection {
                allow: endpoint.method(),
                ..Rejection::new(
                    405,
                    "mcp.method_not_allowed",
                    "This resource does not answer that method",
                )
            });
        }
        check_host(head, port, public_url)?;
        return Ok(Route::OAuth(endpoint));
    }
    if path != PATH {
        return Err(Rejection::new(
            404,
            "mcp.not_found",
            "There is no such resource: MCP is POST /mcp",
        ));
    }
    if head.method != "POST" {
        return Err(Rejection::new(
            405,
            "mcp.method_not_allowed",
            "The server answers POST only: it has no event stream to GET",
        ));
    }
    check_host(head, port, public_url)?;
    // With a public URL every call carries a bearer, which a page of another
    // origin cannot send without a preflight this server never answers; the
    // Host check is what stops DNS rebinding (ADR 0010).
    if public_url.is_none() {
        check_origin(head)?;
    }
    check_content_type(head, "application/json")?;
    check_length(head).map(|length| Route::Mcp { length })
}

/// Against DNS rebinding: a page that reaches `127.0.0.1` under another name
/// sends that name as `Host`. The host of the public URL is accepted too.
fn check_host(head: &Head, port: u16, public_url: Option<&str>) -> Result<(), Rejection> {
    let mut hosts = head.all("host");
    let allowed = match (hosts.next(), hosts.next()) {
        (Some(host), None) => {
            let host = host.to_ascii_lowercase();
            host == format!("127.0.0.1:{port}")
                || host == format!("localhost:{port}")
                || public_url.is_some_and(|public_url| is_public_host(&host, public_url))
        }
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        Err(Rejection::new(
            403,
            "mcp.host_not_allowed",
            "The Host header must be 127.0.0.1 or localhost with the port of the server, or the \
             host of mcp.public_url",
        ))
    }
}

/// `host` (lowercase) is the authority of `public_url` (`https://host[:port]`,
/// validated by the configuration), the default port 443 written or not.
fn is_public_host(host: &str, public_url: &str) -> bool {
    let Some(authority) = public_url.strip_prefix("https://") else {
        return false;
    };
    let authority = authority.to_ascii_lowercase();
    let bare = authority.strip_suffix(":443").unwrap_or(&authority);
    host == authority || host == bare || host == format!("{bare}:443")
}

fn check_origin(head: &Head) -> Result<(), Rejection> {
    if head.all("origin").all(is_local_origin) {
        Ok(())
    } else {
        Err(Rejection::new(
            403,
            "mcp.origin_not_allowed",
            "The Origin header must be a page served from 127.0.0.1 or localhost",
        ))
    }
}

/// `http(s)://127.0.0.1` or `http(s)://localhost`, with or without a port.
fn is_local_origin(origin: &str) -> bool {
    let origin = origin.to_ascii_lowercase();
    let Some(authority) = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
    else {
        return false;
    };
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    matches!(host, "127.0.0.1" | "localhost")
        && port.is_none_or(|port| {
            !port.is_empty() && port.len() <= 5 && port.bytes().all(|byte| byte.is_ascii_digit())
        })
}

/// The body is of `media_type` (`application/json` for `/mcp` and
/// `/register`, a form for `/token`), parameters such as `charset` aside.
fn check_content_type(head: &Head, media_type: &'static str) -> Result<(), Rejection> {
    let matches = head.header("content-type").is_some_and(|value| {
        let value = value.to_ascii_lowercase();
        value.strip_prefix(media_type).is_some_and(|rest| {
            rest.is_empty() || rest.starts_with(';') || rest.starts_with([' ', '\t'])
        })
    });
    if matches {
        Ok(())
    } else {
        Err(Rejection::new(
            415,
            "mcp.unsupported_media_type",
            if media_type == "application/json" {
                "The Content-Type must be application/json"
            } else {
                "The Content-Type must be application/x-www-form-urlencoded"
            },
        ))
    }
}

/// The body is always delimited by `Content-Length`; a chunked body is not
/// supported.
fn check_length(head: &Head) -> Result<usize, Rejection> {
    let length_required = || {
        Rejection::new(
            411,
            "mcp.length_required",
            "The request must carry a Content-Length and no Transfer-Encoding",
        )
    };
    if head.header("transfer-encoding").is_some() {
        return Err(length_required());
    }
    let mut lengths = head.all("content-length");
    let Some(length) = lengths.next() else {
        return Err(length_required());
    };
    let malformed = || {
        Rejection::new(
            400,
            "mcp.bad_request",
            "The Content-Length must be a single number",
        )
    };
    if lengths.next().is_some() || length.is_empty() || !length.bytes().all(|b| b.is_ascii_digit())
    {
        return Err(malformed());
    }
    match length.parse::<u64>() {
        Ok(length) if length <= MAX_BODY_BYTES as u64 => {
            usize::try_from(length).map_err(|_| malformed())
        }
        // Too many digits for a `u64` is too large all the same.
        _ => Err(Rejection::new(
            413,
            "mcp.body_too_large",
            "The request body is over 1 MiB",
        )),
    }
}

/// The credential of `Authorization: Bearer <credential>`; anything else is
/// no credential.
fn bearer(head: &Head) -> Option<&str> {
    let (scheme, credential) = head.header("authorization")?.split_once([' ', '\t'])?;
    let credential = credential.trim_matches([' ', '\t']);
    (scheme.eq_ignore_ascii_case("bearer") && !credential.is_empty()).then_some(credential)
}

/// A request the Core could not identify. The refusals of `auth.*` are `401`
/// with the challenge; the Core being stopped is not the client's credential,
/// so it is `503`.
/// The `401` names where the client learns how to get a token (RFC 9728);
/// when a token was presented and refused, it also says so (RFC 6750), which
/// is what a client waits for to refresh.
fn unauthenticated(error: &CortexError, base: &str, presented: bool) -> Response {
    let body = json!({ "error": errors::error_object(error, None) });
    if errors::kind(error) == errors::AUTHORIZATION_ERROR {
        let mut challenge = oauth::challenge(base);
        if presented {
            challenge.push_str(", error=\"invalid_token\"");
        }
        Response::json(401, &body).with_header("WWW-Authenticate", challenge)
    } else {
        Response::json(503, &body)
    }
}

fn too_many_connections() -> Response {
    let body: Value = json!({ "error": {
        "code": "mcp.too_many_connections",
        "message": "The server is serving 32 connections already; try again shortly",
    } });
    Response::json(503, &body).with_header("Retry-After", "1")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::parse_head;

    const PORT: u16 = 47821;

    fn head(method: &str, target: &str, headers: &[(&str, &str)]) -> Head {
        let mut text = format!("{method} {target} HTTP/1.1");
        for (name, value) in headers {
            text.push_str(&format!("\r\n{name}: {value}"));
        }
        parse_head(text.as_bytes()).unwrap()
    }

    fn valid_headers<'a>() -> Vec<(&'a str, &'a str)> {
        vec![
            ("Host", "127.0.0.1:47821"),
            ("Content-Type", "application/json"),
            ("Content-Length", "2"),
        ]
    }

    fn status(head: &Head) -> Result<usize, u16> {
        match route(head, PORT, None) {
            Ok(Route::Mcp { length }) => Ok(length),
            Ok(other) => panic!("not /mcp: {other:?}"),
            Err(rejection) => Err(rejection.status),
        }
    }

    const PUBLIC: &str = "https://abc123-47821.brs.devtunnels.ms";

    fn public_route(headers: &[(&str, &str)]) -> Result<Route, u16> {
        route(&head("POST", "/mcp", headers), PORT, Some(PUBLIC))
            .map_err(|rejection| rejection.status)
    }

    #[test]
    fn with_a_public_url_its_host_is_accepted_and_the_origin_is_not_checked() {
        let with = |host: &'static str, origin: Option<&'static str>| {
            let mut headers = vec![
                ("Host", host),
                ("Content-Type", "application/json"),
                ("Content-Length", "2"),
            ];
            if let Some(origin) = origin {
                headers.push(("Origin", origin));
            }
            public_route(&headers)
        };

        for host in [
            "abc123-47821.brs.devtunnels.ms",
            "ABC123-47821.brs.devtunnels.ms",
            "abc123-47821.brs.devtunnels.ms:443",
            "127.0.0.1:47821",
        ] {
            assert_eq!(with(host, None), Ok(Route::Mcp { length: 2 }), "{host}");
        }
        for host in [
            "abc123-47821.brs.devtunnels.ms.evil.example",
            "evil-abc123-47821.brs.devtunnels.ms",
            "abc123-47821.brs.devtunnels.ms:8443",
            "devtunnels.ms",
        ] {
            assert_eq!(with(host, None), Err(403), "{host}");
        }
        assert_eq!(
            with(
                "abc123-47821.brs.devtunnels.ms",
                Some("https://chatgpt.com")
            ),
            Ok(Route::Mcp { length: 2 })
        );
        // Without a public URL nothing changes.
        let local_only = route(
            &head(
                "POST",
                "/mcp",
                &[
                    ("Host", "127.0.0.1:47821"),
                    ("Origin", "https://chatgpt.com"),
                    ("Content-Type", "application/json"),
                    ("Content-Length", "2"),
                ],
            ),
            PORT,
            None,
        );
        assert_eq!(local_only.map_err(|rejection| rejection.status), Err(403));
        assert_eq!(
            route(
                &head(
                    "GET",
                    "/authorize",
                    &[("Host", "abc123-47821.brs.devtunnels.ms")]
                ),
                PORT,
                None
            )
            .map_err(|rejection| rejection.status),
            Err(403),
            "the public host means nothing without a public URL"
        );
    }

    #[test]
    fn the_oauth_routes_check_their_method_and_the_host() {
        let local = [("Host", "127.0.0.1:47821")];
        assert_eq!(
            route(&head("GET", "/authorize?client_id=x", &local), PORT, None),
            Ok(Route::OAuth(Endpoint::Authorize))
        );
        assert_eq!(
            route(&head("POST", "/token", &local), PORT, None),
            Ok(Route::OAuth(Endpoint::Token))
        );
        let wrong = route(&head("POST", "/authorize", &local), PORT, None).unwrap_err();
        assert_eq!(wrong.status, 405);
        assert_eq!(wrong.into_response().header("allow"), Some("GET"));
        let wrong = route(&head("GET", "/token", &local), PORT, None).unwrap_err();
        assert_eq!(wrong.into_response().header("allow"), Some("POST"));
        assert_eq!(
            route(
                &head(
                    "GET",
                    "/.well-known/oauth-authorization-server",
                    &[("Host", "x.example")]
                ),
                PORT,
                None
            )
            .map_err(|rejection| rejection.status),
            Err(403)
        );
    }

    #[test]
    fn accepts_a_well_formed_post_and_returns_the_body_length() {
        assert_eq!(status(&head("POST", "/mcp", &valid_headers())), Ok(2));
        assert_eq!(
            status(&head("POST", "/mcp?session=1", &valid_headers())),
            Ok(2)
        );
    }

    #[test]
    fn the_checks_run_in_the_order_of_the_adr() {
        // Everything is wrong at once; each fix reveals the next refusal.
        let mut headers = vec![
            ("Host", "evil.example"),
            ("Origin", "http://evil.example"),
            ("Content-Type", "text/plain"),
            ("Transfer-Encoding", "chunked"),
        ];
        assert_eq!(status(&head("GET", "/other", &headers)), Err(404));
        assert_eq!(status(&head("GET", "/mcp", &headers)), Err(405));
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(403));
        headers[0] = ("Host", "127.0.0.1:47821");
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(403));
        headers[1] = ("Origin", "http://localhost:3000");
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(415));
        headers[2] = ("Content-Type", "application/json");
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(411));
    }

    #[test]
    fn a_get_is_told_what_is_allowed() {
        let rejection = route(&head("GET", "/mcp", &valid_headers()), PORT, None).unwrap_err();
        assert_eq!(rejection.status, 405);
        assert_eq!(rejection.into_response().header("Allow"), Some("POST"));
        assert_eq!(status(&head("DELETE", "/mcp", &valid_headers())), Err(405));
    }

    #[test]
    fn only_this_server_is_an_allowed_host() {
        let with_host = |host: &str| {
            let mut headers = valid_headers();
            headers[0] = ("Host", host);
            status(&head("POST", "/mcp", &headers))
        };
        assert_eq!(with_host("127.0.0.1:47821"), Ok(2));
        assert_eq!(with_host("localhost:47821"), Ok(2));
        assert_eq!(with_host("LOCALHOST:47821"), Ok(2));
        assert_eq!(with_host("127.0.0.1:47822"), Err(403));
        assert_eq!(with_host("127.0.0.1"), Err(403));
        assert_eq!(with_host("localhost.evil.example:47821"), Err(403));
        assert_eq!(with_host("evil.example"), Err(403));
        // No Host at all, and two of them.
        let mut headers = valid_headers();
        headers.remove(0);
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(403));
        let mut headers = valid_headers();
        headers.push(("Host", "127.0.0.1:47821"));
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(403));
    }

    #[test]
    fn an_origin_must_be_a_local_page() {
        for allowed in [
            "http://127.0.0.1",
            "http://127.0.0.1:5173",
            "https://localhost",
            "http://LocalHost:1420",
        ] {
            assert!(is_local_origin(allowed), "{allowed}");
        }
        for refused in [
            "null",
            "",
            "http://evil.example",
            "http://localhost.evil.example",
            "http://localhost:",
            "http://localhost:80evil",
            "http://localhost:123456",
            "http://127.0.0.1.evil.example:80",
            "ftp://localhost",
            "localhost",
            "http://user@localhost",
        ] {
            assert!(!is_local_origin(refused), "{refused}");
        }
    }

    #[test]
    fn the_content_type_must_be_json() {
        let with_type = |value: &str| {
            let mut headers = valid_headers();
            headers[1] = ("Content-Type", value);
            status(&head("POST", "/mcp", &headers))
        };
        assert_eq!(with_type("application/json"), Ok(2));
        assert_eq!(with_type("Application/JSON; charset=utf-8"), Ok(2));
        assert_eq!(with_type("text/plain"), Err(415));
        assert_eq!(with_type("application/jsonx"), Err(415));
        assert_eq!(with_type("application/json-seq"), Err(415));
        let mut headers = valid_headers();
        headers.remove(1);
        assert_eq!(status(&head("POST", "/mcp", &headers)), Err(415));
    }

    #[test]
    fn the_length_rules_are_411_413_and_400() {
        let with_length = |headers: &[(&str, &str)]| {
            let mut all = valid_headers();
            all.truncate(2);
            all.extend_from_slice(headers);
            status(&head("POST", "/mcp", &all))
        };
        assert_eq!(with_length(&[]), Err(411));
        assert_eq!(with_length(&[("Transfer-Encoding", "chunked")]), Err(411));
        assert_eq!(
            with_length(&[("Content-Length", "2"), ("Transfer-Encoding", "identity")]),
            Err(411)
        );
        assert_eq!(with_length(&[("Content-Length", "0")]), Ok(0));
        assert_eq!(with_length(&[("Content-Length", "1048576")]), Ok(1_048_576));
        assert_eq!(with_length(&[("Content-Length", "1048577")]), Err(413));
        assert_eq!(
            with_length(&[("Content-Length", "99999999999999999999999")]),
            Err(413)
        );
        assert_eq!(with_length(&[("Content-Length", "abc")]), Err(400));
        assert_eq!(with_length(&[("Content-Length", "-1")]), Err(400));
        assert_eq!(with_length(&[("Content-Length", "")]), Err(400));
        assert_eq!(
            with_length(&[("Content-Length", "2"), ("Content-Length", "2")]),
            Err(400)
        );
    }

    #[test]
    fn only_a_bearer_header_carries_a_credential() {
        let bearer_of = |value: Option<&str>| {
            let headers: Vec<(&str, &str)> = value
                .map(|value| ("Authorization", value))
                .into_iter()
                .collect();
            bearer(&head("POST", "/mcp", &headers)).map(str::to_owned)
        };
        assert_eq!(bearer_of(None), None);
        assert_eq!(bearer_of(Some("Bearer abc")), Some("abc".to_owned()));
        assert_eq!(bearer_of(Some("bearer  abc ")), Some("abc".to_owned()));
        assert_eq!(bearer_of(Some("Bearer")), None);
        assert_eq!(bearer_of(Some("Bearer ")), None);
        assert_eq!(bearer_of(Some("Basic abc")), None);
        assert_eq!(bearer_of(Some("abc")), None);
    }
}
