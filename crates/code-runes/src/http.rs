//! The MCP server over HTTP: the Streamable HTTP transport, stateless.
//!
//! One endpoint, `/mcp`. A client POSTs one JSON-RPC message (or an array
//! of them) and gets the response back as `application/json`; a
//! notification gets `202 Accepted` and no body. The server never opens an
//! event stream, so `GET /mcp` is `405`. `GET /` answers `200` for health
//! checks.
//!
//! A batch holds at most [`MAX_BATCH`] messages, and a response, batch or
//! not, at most [`MAX_RESPONSE`] bytes; past either, or for an empty batch,
//! the answer is JSON-RPC error `-32600`.
//!
//! The server speaks plain HTTP/1.1, one request per connection, and bounds
//! what a client can make it hold: the head ([`MAX_HEAD`]), the body
//! ([`MAX_BODY`], refused from its declared length, before any of it is
//! read), the time to send both ([`READ_TIMEOUT`]) and the connections
//! served at once ([`Options::threads`]). The token is checked before the
//! body is read. Of those connections only [`MAX_WORKING`] are answered at
//! a time, each keeping its place until its response is sent
//! ([`SEND_TIMEOUT`] in all), so unread responses do not pile up; one still
//! waiting when its read deadline passes gets `503`.
//!
//! What one request can take is bounded too: a body over [`MAX_JSON_VALUES`]
//! values is refused before it is parsed, and the tools refuse a stream over
//! [`MAX_RUNES`](crate::mcp::MAX_RUNES) lines or an argument over
//! [`MAX_ARGUMENT`](crate::mcp::MAX_ARGUMENT) bytes before building a reply.
//! Measured in a release build on x86-64 Linux, with the hosted tools: 64
//! connections sending the worst calls found, up to 1 MiB each, peaked at
//! 83 MiB, and 64 clients slowly reading 2.7 MB responses at 86 MiB, both
//! within a 512 MiB limit.
//!
//! A server that listens beyond loopback must have a token and refuses to
//! start without one. With a token ([`TOKEN_ENV`]), `/mcp` wants `Authorization: Bearer TOKEN`,
//! and `/mcp/TOKEN` is the same endpoint for clients that can only be given
//! a URL, such as a chat app's custom connector. Any other path is `404`.
//!
//! Serve the hosted profile ([`Profile::hosted`]) to anything remote: it
//! reads no files. The local profile is refused unless the server listens on
//! a loopback address, and then any request from a browser page on another
//! origin is refused too, so a web page cannot reach your files through it.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::mcp::{handle_with, Profile, MAX_ORDER};

/// Environment variable holding the token the server requires, if any.
pub const TOKEN_ENV: &str = "CODE_RUNES_HTTP_TOKEN";

/// The largest request body read, in bytes.
pub const MAX_BODY: usize = 1 << 20;

/// The most messages one batch may hold.
pub const MAX_BATCH: usize = 64;

/// The most arrays, objects and commas a body may hold. A parsed value takes
/// hundreds of bytes however few it took to send, so [`MAX_BODY`] alone lets
/// one request hold 100 MiB.
pub const MAX_JSON_VALUES: usize = 10_000;

/// The largest response sent, in bytes.
pub const MAX_RESPONSE: usize = 4 << 20;

/// The largest request line and headers read, together, in bytes.
pub const MAX_HEAD: usize = 16 << 10;

/// The most requests worked on at once, however many connections are open.
pub const MAX_WORKING: usize = 4;

/// How long a client has to send its whole request.
pub const READ_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a client has to take its whole response. The request's place
/// among the [`MAX_WORKING`] is held until then.
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// The send buffer asked of the kernel for each connection (Linux, which
/// doubles it), so that a response a client has not read stays with us.
const SEND_BUFFER: i32 = 128 << 10;

/// The stack of a connection's thread. Parsing nested input recurses, and at
/// [`MAX_BRACKETS`](crate::caison_io::MAX_BRACKETS) levels needs 1.4 MiB
/// built with optimizations and 7 MiB without (measured on x86-64 Linux).
pub(crate) const STACK: usize = if cfg!(debug_assertions) {
    10 << 20
} else {
    2 << 20
};

/// One HTTP request, as the router sees it.
#[derive(Debug, Clone, Default)]
pub struct Request {
    /// `GET`, `POST`, ...
    pub method: String,
    /// The path, without the query.
    pub path: String,
    /// The `Authorization` header, if any.
    pub authorization: Option<String>,
    /// The `Origin` header, if any.
    pub origin: Option<String>,
    /// The body, at most [`MAX_BODY`] bytes.
    pub body: Vec<u8>,
}

/// One HTTP response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// The status code.
    pub status: u16,
    /// The content type, if there is a body.
    pub content_type: Option<&'static str>,
    /// The body.
    pub body: String,
    /// The `Allow` header, for a 405.
    pub allow: Option<&'static str>,
}

impl Response {
    fn text(status: u16, body: &str) -> Self {
        Response {
            status,
            content_type: Some("text/plain; charset=utf-8"),
            body: format!("{body}\n"),
            allow: None,
        }
    }

    fn json(status: u16, v: &Value) -> Self {
        Response {
            status,
            content_type: Some("application/json"),
            body: v.to_string(),
            allow: None,
        }
    }

    fn empty(status: u16) -> Self {
        Response {
            status,
            content_type: None,
            body: String::new(),
            allow: None,
        }
    }
}

/// The token of a `Bearer` authorization header. The scheme's name is
/// case-insensitive (RFC 7235).
fn bearer(authorization: &str) -> Option<&str> {
    let (scheme, token) = authorization.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then(|| token.trim())
}

/// Whether `body`, read as JSON, has more than [`MAX_JSON_VALUES`] of `[`,
/// `{` and `,` outside strings.
fn too_many_values(body: &[u8]) -> bool {
    let (mut in_string, mut escaped, mut n) = (false, false, 0usize);
    for &b in body {
        if in_string {
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
        } else if b == b'"' {
            in_string = true;
        } else if matches!(b, b'[' | b'{' | b',') {
            n += 1;
        }
    }
    n > MAX_JSON_VALUES
}

/// A JSON-RPC "invalid request" answer to a whole batch.
fn invalid_request(message: &str) -> Response {
    Response::json(
        400,
        &json!({"jsonrpc": "2.0", "id": null,
            "error": {"code": -32600, "message": format!("invalid request: {message}")}}),
    )
}

/// Answer a batch, within [`MAX_BATCH`] and [`MAX_RESPONSE`].
fn answer_batch(profile: &Profile, batch: &[Value]) -> Response {
    if batch.is_empty() {
        return invalid_request("empty batch");
    }
    if batch.len() > MAX_BATCH {
        return invalid_request(&format!("batch of more than {MAX_BATCH} messages"));
    }
    // The single-order cap, for all the orders of a batch together.
    let orders: usize = batch
        .iter()
        .filter_map(|m| m["params"]["arguments"]["caison"].as_str())
        .map(str::len)
        .sum();
    if orders > MAX_ORDER {
        return invalid_request(&format!("orders over {MAX_ORDER} bytes in one batch"));
    }
    let mut body = String::from("[");
    for reply in batch.iter().filter_map(|m| handle_with(profile, m)) {
        if body.len() > 1 {
            body.push(',');
        }
        body.push_str(&reply.to_string());
        // Stop here, so the replies still to come are never built. One
        // byte is kept for the closing bracket.
        if body.len() >= MAX_RESPONSE {
            return invalid_request(&format!(
                "batch response over {MAX_RESPONSE} bytes: send fewer messages at once"
            ));
        }
    }
    if body.len() == 1 {
        return Response::empty(202);
    }
    body.push(']');
    Response {
        status: 200,
        content_type: Some("application/json"),
        body,
        allow: None,
    }
}

/// Whether `token` is the one the server holds. Compares every byte, so the
/// time taken does not say how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let mut diff = (a.len() != b.len()) as u8;
    for i in 0..a.len().max(b.len()) {
        diff |= a.get(i).copied().unwrap_or(0) ^ b.get(i).copied().unwrap_or(0);
    }
    diff == 0
}

/// `%XX` escapes decoded, so a token with `+`, `/` or `=` (such as a
/// base64 one) still matches when a client escaped it in the URL. A bad
/// escape is left as it is.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        match (
            b[i],
            b.get(i + 1).and_then(|&c| hex(c)),
            b.get(i + 2).and_then(|&c| hex(c)),
        ) {
            (b'%', Some(h), Some(l)) => {
                out.push((h * 16 + l) as u8);
                i += 3;
            }
            (c, _, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether `origin` is a page served from this machine.
fn local_origin(origin: &str) -> bool {
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))
        .unwrap_or("");
    let host = match rest.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or(""),
        None => rest.split([':', '/']).next().unwrap_or(""),
    };
    host == "localhost"
        || host
            .parse::<IpAddr>()
            .map(|ip| ip.is_loopback())
            .unwrap_or(false)
}

/// Everything that can be answered from the head of a request alone, so
/// that a refused client's body is never read. `None` means the request is a
/// POST this caller may make.
fn gate(profile: &Profile, token: Option<&str>, req: &Request) -> Option<Response> {
    let path = req.path.split('?').next().unwrap_or("");
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if path == "/" || path.is_empty() {
        return Some(match req.method.as_str() {
            "GET" | "HEAD" => Response::text(200, "code-runes MCP server: POST JSON-RPC to /mcp"),
            _ => Response::text(404, "not found"),
        });
    }
    let authorized = match (path, token) {
        ("/mcp", None) => true,
        ("/mcp", Some(t)) => req
            .authorization
            .as_deref()
            .and_then(bearer)
            .is_some_and(|given| same(given, t)),
        (p, Some(t)) => match p.strip_prefix("/mcp/") {
            Some(given) => same(given, t) || same(&percent_decode(given), t),
            None => return Some(Response::text(404, "not found")),
        },
        _ => return Some(Response::text(404, "not found")),
    };
    if !authorized {
        return Some(if path == "/mcp" {
            Response::text(401, "unauthorized: send Authorization: Bearer TOKEN")
        } else {
            Response::text(404, "not found")
        });
    }
    if profile.reads_files() {
        if let Some(o) = req.origin.as_deref() {
            if !local_origin(o) {
                return Some(Response::text(403, "forbidden: a page on another origin"));
            }
        }
    }
    if req.method != "POST" {
        let mut r = Response::text(405, "method not allowed: POST JSON-RPC here");
        r.allow = Some("POST");
        return Some(r);
    }
    None
}

/// Answer one request. `token` is the token the server requires, if any.
pub fn route(profile: &Profile, token: Option<&str>, req: &Request) -> Response {
    if let Some(refused) = gate(profile, token, req) {
        return refused;
    }
    if too_many_values(&req.body) {
        return invalid_request(&format!("more than {MAX_JSON_VALUES} JSON values"));
    }
    let msg: Value = match serde_json::from_slice(&req.body) {
        Ok(v) => v,
        Err(e) => {
            return Response::json(
                400,
                &json!({"jsonrpc": "2.0", "id": null,
                    "error": {"code": -32700, "message": format!("parse error: {e}")}}),
            )
        }
    };
    match msg {
        Value::Array(batch) => answer_batch(profile, &batch),
        one => match handle_with(profile, &one) {
            Some(r) => {
                let r = Response::json(200, &r);
                if r.body.len() > MAX_RESPONSE {
                    invalid_request(&format!("response over {MAX_RESPONSE} bytes"))
                } else {
                    r
                }
            }
            None => Response::empty(202),
        },
    }
}

/// How to serve.
#[derive(Debug, Clone)]
pub struct Options {
    /// Address to listen on, such as `127.0.0.1:8787` or `0.0.0.0:8080`.
    pub addr: String,
    /// The token to require; see the module docs. A blank one counts as
    /// none.
    pub token: Option<String>,
    /// Connections served at once, each on its own thread. Past this, a new
    /// connection is answered `503`.
    pub threads: usize,
}

/// Whether every address `addr` resolves to is a loopback address.
pub fn is_loopback(addr: &str) -> bool {
    match addr.to_socket_addrs() {
        Ok(mut it) => {
            let all: Vec<SocketAddr> = it.by_ref().collect();
            !all.is_empty() && all.iter().all(|a| a.ip().is_loopback())
        }
        Err(_) => false,
    }
}

/// Serve `profile` over HTTP until the process ends. Prints the endpoint
/// on stderr once listening.
pub fn serve_http(profile: Profile, opts: Options) -> Result<(), String> {
    if profile.reads_files() && !is_loopback(&opts.addr) {
        return Err(format!(
            "--files serves your files: listen on a loopback address (127.0.0.1:PORT), not {}",
            opts.addr
        ));
    }
    let token = opts.token.filter(|t| !t.trim().is_empty());
    if token.is_none() && !is_loopback(&opts.addr) {
        return Err(format!(
            "listening on {} would serve anyone who can reach it: set {TOKEN_ENV} to a long random string, or listen on a loopback address (127.0.0.1:PORT)",
            opts.addr
        ));
    }
    if let Some(t) = token.as_deref() {
        if t.ends_with('/') || t.contains('?') {
            return Err(format!(
                "{TOKEN_ENV} ends with '/' or contains '?', so /mcp/TOKEN could never match it: use another token"
            ));
        }
    }
    let listener = TcpListener::bind(&opts.addr).map_err(|e| format!("{}: {e}", opts.addr))?;
    bound_send_buffer(&listener);
    let at = listener
        .local_addr()
        .map_err(|e| format!("{}: {e}", opts.addr))?;
    eprintln!(
        "code-runes: MCP over HTTP at http://{at}/mcp ({} tools{})",
        if profile.reads_files() {
            "local"
        } else {
            "hosted"
        },
        if token.is_some() {
            ", token required"
        } else {
            ""
        }
    );
    let profile = Arc::new(profile);
    let token = Arc::new(token);
    let open = Arc::new(AtomicUsize::new(0));
    let work = Arc::new(Permits::new(MAX_WORKING));
    loop {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) => {
                eprintln!("code-runes: {e}");
                // Out of file descriptors, say: do not spin.
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let slot = Slot(open.clone());
        if open.fetch_add(1, Ordering::SeqCst) >= opts.threads.max(1) {
            // Never wait on a client here: it would hold up every other.
            if stream.set_nonblocking(true).is_ok() {
                let _ = send(&mut stream, "GET", &Response::text(503, "server busy"));
            }
            continue;
        }
        let (profile, token, work) = (profile.clone(), token.clone(), work.clone());
        let spawned = std::thread::Builder::new()
            .stack_size(STACK)
            .spawn(move || {
                let _slot = slot;
                serve_connection(&profile, token.as_deref(), &work, stream);
            });
        if let Err(e) = spawned {
            eprintln!("code-runes: {e}");
        }
    }
}

/// One connection's place in the count, given back on drop.
struct Slot(Arc<AtomicUsize>);

impl Drop for Slot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Set the send buffer of `listener`, which its connections inherit.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
fn bound_send_buffer(listener: &TcpListener) {
    use std::os::fd::AsRawFd;
    extern "C" {
        fn setsockopt(fd: i32, level: i32, name: i32, value: *const i32, len: u32) -> i32;
    }
    /// `SOL_SOCKET` and `SO_SNDBUF`, as these architectures number them.
    const SOL_SOCKET: i32 = 1;
    const SO_SNDBUF: i32 = 7;
    // SAFETY: the declaration matches the C one for an `int` option, the
    // descriptor is open, and the value outlives the call.
    let failed = unsafe {
        setsockopt(
            listener.as_raw_fd(),
            SOL_SOCKET,
            SO_SNDBUF,
            &SEND_BUFFER,
            std::mem::size_of::<i32>() as u32,
        )
    };
    if failed != 0 {
        eprintln!("code-runes: {}", io::Error::last_os_error());
    }
}

#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
fn bound_send_buffer(_: &TcpListener) {
    let _ = SEND_BUFFER;
}

/// A counting semaphore.
struct Permits {
    free: Mutex<usize>,
    returned: Condvar,
}

impl Permits {
    fn new(n: usize) -> Self {
        Permits {
            free: Mutex::new(n),
            returned: Condvar::new(),
        }
    }

    /// A permit, or `None` if there is none by `deadline`.
    fn take(&self, deadline: Instant) -> Option<Permit<'_>> {
        let mut free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        while *free == 0 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            free = self
                .returned
                .wait_timeout(free, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        *free -= 1;
        Some(Permit(self))
    }
}

/// Given back on drop.
struct Permit<'a>(&'a Permits);

impl Drop for Permit<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.returned.notify_one();
    }
}

/// The reading side of a connection, under one deadline.
struct Incoming<'a> {
    stream: &'a TcpStream,
    buf: Vec<u8>,
    deadline: Instant,
}

impl Incoming<'_> {
    /// Read more into the buffer. The end of the stream is an error: every
    /// caller still expects bytes.
    fn fill(&mut self) -> io::Result<()> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(left))?;
        let mut chunk = [0; 8192];
        match self.stream.read(&mut chunk)? {
            0 => Err(ErrorKind::UnexpectedEof.into()),
            n => {
                self.buf.extend_from_slice(&chunk[..n]);
                Ok(())
            }
        }
    }

    /// The bytes before the next `end`, which is consumed too. `None` if
    /// they are more than `max`.
    fn until(&mut self, end: &[u8], max: usize) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(i) = self.buf.windows(end.len()).position(|w| w == end) {
                if i > max {
                    return Ok(None);
                }
                let mut found: Vec<u8> = self.buf.drain(..i + end.len()).collect();
                found.truncate(i);
                return Ok(Some(found));
            }
            if self.buf.len() >= max + end.len() {
                return Ok(None);
            }
            self.fill()?;
        }
    }

    /// Append exactly `n` bytes to `out`, which grows only as they arrive.
    fn exactly(&mut self, mut n: usize, out: &mut Vec<u8>) -> io::Result<()> {
        while n > 0 {
            if self.buf.is_empty() {
                self.fill()?;
            }
            let take = n.min(self.buf.len());
            out.extend(self.buf.drain(..take));
            n -= take;
        }
        Ok(())
    }
}

/// How the body of a request is framed.
enum Framing {
    Length(usize),
    Chunked,
}

/// The head of a request.
struct Head {
    req: Request,
    framing: Framing,
    expects_continue: bool,
}

fn bad_request() -> Response {
    Response::text(400, "bad request")
}

fn too_large() -> Response {
    Response::text(413, "request body too large")
}

/// The answer to a client that stopped sending, or was too slow.
fn read_failed(e: io::Error) -> Response {
    match e.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => Response::text(408, "request timeout"),
        _ => bad_request(),
    }
}

fn parse_head(head: &[u8]) -> Result<Head, Response> {
    let head = std::str::from_utf8(head).map_err(|_| bad_request())?;
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let (method, path) = match (first.next(), first.next(), first.next(), first.next()) {
        (Some(m), Some(p), Some("HTTP/1.1" | "HTTP/1.0"), None) if !m.is_empty() => (m, p),
        _ => return Err(bad_request()),
    };
    let mut req = Request {
        method: method.to_ascii_uppercase(),
        path: path.to_string(),
        ..Default::default()
    };
    let (mut length, mut chunked, mut expects_continue) = (None, false, false);
    for line in lines {
        let (name, value) = line.split_once(':').ok_or_else(bad_request)?;
        if name.is_empty() || name.contains(|c: char| c.is_ascii_whitespace()) {
            return Err(bad_request());
        }
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-length") {
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                return Err(bad_request());
            }
            // Too long for a number is too long to read.
            let n = value.parse::<usize>().map_err(|_| too_large())?;
            if length.replace(n).is_some_and(|before| before != n) {
                return Err(bad_request());
            }
        } else if name.eq_ignore_ascii_case("transfer-encoding") {
            if chunked || !value.eq_ignore_ascii_case("chunked") {
                return Err(Response::text(501, "unsupported transfer encoding"));
            }
            chunked = true;
        } else if name.eq_ignore_ascii_case("expect") {
            if !value.eq_ignore_ascii_case("100-continue") {
                return Err(Response::text(417, "expectation failed"));
            }
            expects_continue = true;
        } else if name.eq_ignore_ascii_case("authorization") {
            req.authorization.get_or_insert_with(|| value.to_string());
        } else if name.eq_ignore_ascii_case("origin") {
            req.origin.get_or_insert_with(|| value.to_string());
        }
    }
    let framing = match (chunked, length) {
        (true, Some(_)) => return Err(bad_request()),
        (true, None) => Framing::Chunked,
        (false, n) => Framing::Length(n.unwrap_or(0)),
    };
    Ok(Head {
        req,
        framing,
        expects_continue,
    })
}

/// The body, never more than [`MAX_BODY`] bytes of it.
fn read_body(from: &mut Incoming, framing: &Framing) -> Result<Vec<u8>, Response> {
    let mut body = Vec::new();
    match *framing {
        Framing::Length(n) => from.exactly(n, &mut body).map_err(read_failed)?,
        Framing::Chunked => loop {
            let line = from
                .until(b"\r\n", 1024)
                .map_err(read_failed)?
                .ok_or_else(bad_request)?;
            let size = std::str::from_utf8(&line)
                .ok()
                .and_then(|l| l.split(';').next())
                .map(str::trim)
                .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(bad_request)?;
            let size = usize::from_str_radix(size, 16).map_err(|_| too_large())?;
            if size == 0 {
                // Trailers, up to the empty line.
                let mut left = MAX_HEAD;
                loop {
                    let line = from
                        .until(b"\r\n", left)
                        .map_err(read_failed)?
                        .ok_or_else(bad_request)?;
                    if line.is_empty() {
                        return Ok(body);
                    }
                    left = left.saturating_sub(line.len() + 2);
                }
            }
            if size > MAX_BODY - body.len() {
                return Err(too_large());
            }
            from.exactly(size, &mut body).map_err(read_failed)?;
            if from.until(b"\r\n", 0).map_err(read_failed)?.is_none() {
                return Err(bad_request());
            }
        },
    }
    Ok(body)
}

/// What to send back for one request.
struct Answer<'a> {
    method: String,
    resp: Response,
    /// Some of the request may still be unread.
    unread: bool,
    /// Held until the response is sent.
    _permit: Option<Permit<'a>>,
}

impl<'a> Answer<'a> {
    fn new(method: String, resp: Response, unread: bool) -> Option<Self> {
        Some(Answer {
            method,
            resp,
            unread,
            _permit: None,
        })
    }
}

/// Read one request and answer it. `None` if the client left before sending a
/// head.
fn answer<'a>(
    profile: &Profile,
    token: Option<&str>,
    work: &'a Permits,
    stream: &TcpStream,
) -> Option<Answer<'a>> {
    let mut from = Incoming {
        stream,
        buf: Vec::new(),
        deadline: Instant::now() + READ_TIMEOUT,
    };
    let refuse = |r| Answer::new(String::new(), r, true);
    let head = match from.until(b"\r\n\r\n", MAX_HEAD) {
        Ok(Some(head)) => head,
        Ok(None) => return refuse(Response::text(431, "request head too large")),
        Err(_) if from.buf.is_empty() => return None,
        Err(e) => return refuse(read_failed(e)),
    };
    let Head {
        mut req,
        framing,
        expects_continue,
    } = match parse_head(&head) {
        Ok(h) => h,
        Err(r) => return refuse(r),
    };
    let method = req.method.clone();
    let has_body = !matches!(framing, Framing::Length(0));
    // A length over the cap is refused on its word, whoever sent it.
    if matches!(framing, Framing::Length(n) if n > MAX_BODY) {
        return Answer::new(method, too_large(), true);
    }
    if let Some(r) = gate(profile, token, &req) {
        return Answer::new(method, r, has_body);
    }
    if expects_continue && has_body {
        let mut to = stream;
        if stream.set_write_timeout(Some(SEND_TIMEOUT)).is_err()
            || to.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_err()
        {
            return None;
        }
    }
    req.body = match read_body(&mut from, &framing) {
        Ok(body) => body,
        Err(r) => return Answer::new(method, r, true),
    };
    let Some(permit) = work.take(from.deadline) else {
        return Answer::new(method, Response::text(503, "server busy"), false);
    };
    Some(Answer {
        method,
        resp: route(profile, token, &req),
        unread: false,
        _permit: Some(permit),
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        413 => "Content Too Large",
        417 => "Expectation Failed",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        _ => "",
    }
}

fn send(stream: &mut TcpStream, method: &str, resp: &Response) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {} {}\r\nConnection: close\r\nContent-Length: {}\r\n",
        resp.status,
        reason(resp.status),
        resp.body.len()
    );
    if let Some(ct) = resp.content_type {
        head.push_str(&format!("Content-Type: {ct}\r\n"));
    }
    if let Some(allow) = resp.allow {
        head.push_str(&format!("Allow: {allow}\r\n"));
    }
    head.push_str("\r\n");
    let deadline = Instant::now() + SEND_TIMEOUT;
    write_by(stream, head.as_bytes(), deadline)?;
    if method != "HEAD" {
        write_by(stream, resp.body.as_bytes(), deadline)?;
    }
    Ok(())
}

/// `write_all` under one deadline for all of it.
fn write_by(stream: &mut TcpStream, mut bytes: &[u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        stream.set_write_timeout(Some(left))?;
        match stream.write(bytes) {
            Ok(0) => return Err(ErrorKind::WriteZero.into()),
            Ok(n) => bytes = &bytes[n..],
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn serve_connection(profile: &Profile, token: Option<&str>, work: &Permits, mut stream: TcpStream) {
    let Some(answer) = answer(profile, token, work, &stream) else {
        return;
    };
    let sent = send(&mut stream, &answer.method, &answer.resp);
    let unread = answer.unread;
    drop(answer);
    if sent.is_err() || !unread {
        return;
    }
    // Closing on unread bytes resets the connection, which can lose the
    // response: discard what is in flight, a little and briefly.
    let _ = stream.shutdown(Shutdown::Write);
    let mut from = Incoming {
        stream: &stream,
        buf: Vec::new(),
        deadline: Instant::now() + Duration::from_secs(1),
    };
    let mut left = 2 * MAX_BODY;
    while left > 0 && from.fill().is_ok() {
        left = left.saturating_sub(from.buf.len());
        from.buf.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_counted_outside_strings() {
        let commas = ",".repeat(MAX_JSON_VALUES + 1);
        assert!(!too_many_values(format!(r#""\\\"{commas}""#).as_bytes()));
        assert!(too_many_values(commas.as_bytes()));
        assert!(too_many_values(format!(r#""\\"{commas}"#).as_bytes()));
    }

    #[test]
    fn permits_run_out_and_come_back() {
        let p = Permits::new(2);
        let soon = || Instant::now() + Duration::from_millis(20);
        let (a, b) = (p.take(soon()), p.take(soon()));
        assert!(a.is_some() && b.is_some());
        assert!(p.take(soon()).is_none());
        drop(a);
        assert!(p.take(soon()).is_some());
    }

    fn post(path: &str, body: &str) -> Request {
        Request {
            method: "POST".into(),
            path: path.into(),
            body: body.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn token_by_header_or_path() {
        let p = Profile::hosted();
        let ping = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;
        assert_eq!(route(&p, None, &post("/mcp", ping)).status, 200);
        assert_eq!(route(&p, Some("s3cret"), &post("/mcp", ping)).status, 401);
        let mut with = post("/mcp", ping);
        with.authorization = Some("Bearer s3cret".into());
        assert_eq!(route(&p, Some("s3cret"), &with).status, 200);
        with.authorization = Some("Bearer s3cre".into());
        assert_eq!(route(&p, Some("s3cret"), &with).status, 401);
        assert_eq!(
            route(&p, Some("s3cret"), &post("/mcp/s3cret", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some("s3cret"), &post("/mcp/nope", ping)).status,
            404
        );
        assert_eq!(route(&p, None, &post("/mcp/s3cret", ping)).status, 404);
        // A base64 token, as Render's generateValue makes, raw or escaped.
        let b64 = "a+b/c9==";
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a+b/c9==", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a%2Bb%2Fc9%3D%3D", ping)).status,
            200
        );
        assert_eq!(
            route(&p, Some(b64), &post("/mcp/a+b/c9=", ping)).status,
            404
        );
        assert_eq!(route(&p, None, &post("/other", ping)).status, 404);
    }

    #[test]
    fn bearer_scheme_in_any_case() {
        let p = Profile::hosted();
        let mut r = post("/mcp", r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        for given in ["bearer s3cret", "BEARER s3cret", "BeArEr  s3cret"] {
            r.authorization = Some(given.into());
            assert_eq!(route(&p, Some("s3cret"), &r).status, 200, "{given}");
        }
        for given in ["Basic s3cret", "Bearers3cret", "s3cret"] {
            r.authorization = Some(given.into());
            assert_eq!(route(&p, Some("s3cret"), &r).status, 401, "{given}");
        }
    }

    fn invalid(r: &Response) -> bool {
        let v: Value = serde_json::from_str(&r.body).unwrap();
        r.status == 400 && v["error"]["code"] == -32600 && v["id"].is_null()
    }

    #[test]
    fn batches_are_capped() {
        let p = Profile::hosted();
        let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
        let batch = |m: &Value, n: usize| {
            route(
                &p,
                None,
                &post("/mcp", &Value::Array(vec![m.clone(); n]).to_string()),
            )
        };
        let full = batch(&ping, MAX_BATCH);
        assert_eq!(full.status, 200);
        let replies: Vec<Value> = serde_json::from_str(&full.body).unwrap();
        assert_eq!(replies.len(), MAX_BATCH);
        assert!(invalid(&batch(&ping, MAX_BATCH + 1)));
        assert!(invalid(&batch(&ping, 0)));
        // Few messages, each with a long id that the reply echoes.
        let long = json!({"jsonrpc":"2.0","id":"x".repeat(MAX_RESPONSE / 4),"method":"ping"});
        let under = batch(&long, 3);
        assert_eq!(under.status, 200);
        assert!(under.body.len() <= MAX_RESPONSE);
        assert!(invalid(&batch(&long, 4)));
        // Only notifications: nothing to say.
        let note = json!({"jsonrpc":"2.0","method":"notifications/initialized"});
        assert_eq!(batch(&note, 2).status, 202);
    }

    #[test]
    fn notifications_get_202_and_get_gets_405() {
        let p = Profile::hosted();
        let n = route(
            &p,
            None,
            &post(
                "/mcp",
                r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#,
            ),
        );
        assert_eq!((n.status, n.body.as_str()), (202, ""));
        let mut get = post("/mcp", "");
        get.method = "GET".into();
        let r = route(&p, None, &get);
        assert_eq!((r.status, r.allow), (405, Some("POST")));
        get.path = "/".into();
        assert_eq!(route(&p, None, &get).status, 200);
        assert_eq!(route(&p, None, &post("/mcp", "{nope")).status, 400);
    }

    #[test]
    fn local_profile_refuses_other_origins() {
        let p = Profile::local(crate::Config::new(std::path::Path::new(".")));
        let mut r = post("/mcp", r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#);
        r.origin = Some("https://evil.example".into());
        assert_eq!(route(&p, None, &r).status, 403);
        r.origin = Some("http://localhost:5173".into());
        assert_eq!(route(&p, None, &r).status, 200);
        r.origin = Some("http://[::1]:5173".into());
        assert_eq!(route(&p, None, &r).status, 200);
        // The hosted profile reads nothing, so any origin may call it.
        r.origin = Some("https://claude.ai".into());
        assert_eq!(route(&Profile::hosted(), None, &r).status, 200);
    }

    #[test]
    fn loopback_check() {
        assert!(is_loopback("127.0.0.1:8787"));
        assert!(is_loopback("[::1]:8787"));
        assert!(!is_loopback("0.0.0.0:8787"));
        assert!(!is_loopback("not an address"));
    }

    #[test]
    fn same_compares_whole_strings() {
        assert!(same("abc", "abc"));
        assert!(!same("abc", "abd"));
        assert!(!same("abc", "abcd"));
        assert!(!same("", "a"));
    }
}
