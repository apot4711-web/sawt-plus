//! Local HTTP/WebSocket API server (legacy Go parity):
//! token exchange (303 + HttpOnly cookie), Bearer/cookie `/api/*` auth,
//! same-origin enforcement, JSON content-type requirement for mutating
//! requests, 1 MiB body cap, all daemon endpoints, SSE events, and the
//! PCM WebSocket stream.

use crate::autostart;
use crate::cancel::Cancel;
use crate::config;
use crate::crypto::{base64_encode, constant_time_eq, sha1};
use crate::daemon::{Daemon, Event};
use crate::json::{self, Value, J};
use crate::sys;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
#[cfg(unix)]
use std::os::unix::net::UnixStream;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(unix)]
type WakeReader = UnixStream;
#[cfg(unix)]
type WakeWriter = UnixStream;
#[cfg(windows)]
type WakeReader = TcpStream;
#[cfg(windows)]
type WakeWriter = TcpStream;

#[cfg(unix)]
fn listener_socket_fd(listener: &TcpListener) -> sys::SocketFd {
    use std::os::unix::io::AsRawFd;
    listener.as_raw_fd() as sys::SocketFd
}

#[cfg(windows)]
fn listener_socket_fd(listener: &TcpListener) -> sys::SocketFd {
    use std::os::windows::io::AsRawSocket;
    listener.as_raw_socket() as sys::SocketFd
}

#[cfg(unix)]
fn stream_socket_fd(stream: &TcpStream) -> sys::SocketFd {
    use std::os::unix::io::AsRawFd;
    stream.as_raw_fd() as sys::SocketFd
}

#[cfg(windows)]
fn stream_socket_fd(stream: &TcpStream) -> sys::SocketFd {
    use std::os::windows::io::AsRawSocket;
    stream.as_raw_socket() as sys::SocketFd
}

/// Unix self-pipe wake pair (keeps the original Linux behavior; no TCP port).
#[cfg(unix)]
fn make_wake_pair() -> io::Result<(WakeReader, WakeWriter)> {
    let (reader, writer) = UnixStream::pair()?;
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    Ok((reader, writer))
}

/// Windows wakeup pair: there is no UnixStream, so use a loopback TCP pair
/// polled alongside the accept listener so Stop is immediate.
#[cfg(windows)]
fn make_wake_pair() -> io::Result<(WakeReader, WakeWriter)> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    let writer = TcpStream::connect(addr)?;
    let (reader, _) = listener.accept()?;
    drop(listener);
    reader.set_nonblocking(true)?;
    writer.set_nonblocking(true)?;
    Ok((reader, writer))
}

#[cfg(unix)]
fn wake_reader_fd(reader: &WakeReader) -> sys::SocketFd {
    use std::os::unix::io::AsRawFd;
    reader.as_raw_fd() as sys::SocketFd
}

#[cfg(windows)]
fn wake_reader_fd(reader: &WakeReader) -> sys::SocketFd {
    use std::os::windows::io::AsRawSocket;
    reader.as_raw_socket() as sys::SocketFd
}

pub const AUTH_COOKIE: &str = "sawt_api";
pub const AUTH_PREFIX: &str = "Bearer ";
pub const MAX_REQUEST_BODY: usize = 1 << 20; // 1 MiB
/// Embedded browser UI bytes from the repository `web/` directory.
pub static INDEX_HTML: &[u8] = include_bytes!("../../web/index.html");
pub static FAVICON_SVG: &[u8] = include_bytes!("../../web/favicon.svg");
const STATIC_CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self'; \
connect-src 'self' ws:";
const MAX_HEADER_BYTES: usize = 64 * 1024;
const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
const BODY_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONCURRENT_CONNECTIONS: usize = 64;
const ACCEPT_POLL_MS: i32 = 500;

type ShutdownFn = Arc<dyn Fn() + Send + Sync>;

struct Inner {
    daemon: Daemon,
    token: String,
    stop: AtomicBool,
    shutdown: Mutex<Option<ShutdownFn>>,
    conns: Mutex<Vec<JoinHandle<()>>>,
    active: AtomicUsize,
    wake: Mutex<Option<WakeWriter>>,
}

struct ActiveGuard {
    inner: Arc<Inner>,
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        self.inner.active.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Server {
    inner: Arc<Inner>,
}

impl Server {
    pub fn new(daemon: Daemon, token: impl Into<String>) -> Self {
        Self {
            inner: Arc::new(Inner {
                daemon,
                token: token.into(),
                stop: AtomicBool::new(false),
                shutdown: Mutex::new(None),
                conns: Mutex::new(Vec::new()),
                active: AtomicUsize::new(0),
                wake: Mutex::new(None),
            }),
        }
    }

    pub fn set_shutdown<F>(&self, f: F)
    where
        F: Fn() + Send + Sync + 'static,
    {
        *self
            .inner
            .shutdown
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(f));
    }

    /// Binds `addr` synchronously and starts the accept loop in a thread.
    pub fn start(&self, addr: &str) -> Result<ServerHandle, String> {
        let listener = TcpListener::bind(addr).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (wake_reader, wake_writer) = make_wake_pair().map_err(|e| e.to_string())?;
        *self.inner.wake.lock().unwrap_or_else(|e| e.into_inner()) = Some(wake_writer);
        let inner = Arc::clone(&self.inner);
        let accept = thread::spawn(move || accept_loop(listener, inner, wake_reader));
        Ok(ServerHandle {
            inner: Arc::clone(&self.inner),
            accept: Some(accept),
        })
    }
}

pub struct ServerHandle {
    inner: Arc<Inner>,
    accept: Option<JoinHandle<()>>,
}

impl ServerHandle {
    pub fn active_connections(&self) -> usize {
        self.inner.active.load(Ordering::SeqCst)
    }

    pub fn stop(mut self) {
        stop_inner(&self.inner);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

fn stop_inner(inner: &Inner) {
    inner.stop.store(true, Ordering::SeqCst);
    let mut wake = inner.wake.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(stream) = wake.as_mut() {
        let _ = stream.write(&[1u8]);
    }
}

impl Drop for ServerHandle {
    fn drop(&mut self) {
        stop_inner(&self.inner);
        if let Some(handle) = self.accept.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(listener: TcpListener, inner: Arc<Inner>, wake_reader: WakeReader) {
    let mut fds = [
        sys::PollFd {
            fd: listener_socket_fd(&listener),
            events: sys::POLLIN,
            revents: 0,
        },
        sys::PollFd {
            fd: wake_reader_fd(&wake_reader),
            events: sys::POLLIN,
            revents: 0,
        },
    ];
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        fds[0].revents = 0;
        fds[1].revents = 0;
        match sys::poll_fds(&mut fds, ACCEPT_POLL_MS) {
            Ok(_) => {}
            Err(_) => break,
        }
        if inner.stop.load(Ordering::SeqCst) || fds[1].revents != 0 {
            break;
        }
        if fds[0].revents & sys::POLLIN == 0 {
            continue;
        }
        loop {
            match listener.accept() {
                Ok((stream, _peer)) => {
                    if inner.stop.load(Ordering::SeqCst) {
                        break;
                    }
                    if inner.active.fetch_add(1, Ordering::SeqCst) >= MAX_CONCURRENT_CONNECTIONS {
                        inner.active.fetch_sub(1, Ordering::SeqCst);
                        drop(stream);
                        continue;
                    }
                    let inner2 = Arc::clone(&inner);
                    let handle = thread::spawn(move || {
                        let _guard = ActiveGuard {
                            inner: Arc::clone(&inner2),
                        };
                        handle_connection(inner2, stream);
                    });
                    let mut conns = inner.conns.lock().unwrap_or_else(|e| e.into_inner());
                    let mut still = Vec::with_capacity(conns.len() + 1);
                    for h in conns.drain(..) {
                        if h.is_finished() {
                            let _ = h.join();
                        } else {
                            still.push(h);
                        }
                    }
                    still.push(handle);
                    *conns = still;
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            }
        }
    }
    let conns: Vec<JoinHandle<()>> = {
        let mut guard = inner.conns.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::take(&mut *guard)
    };
    for h in conns {
        let _ = h.join();
    }
}

struct Request {
    method: String,
    path: String,
    query: Vec<(String, String)>,
    headers: Vec<(String, String)>,
    host: String,
    body: Vec<u8>,
    body_too_large: bool,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    fn query_get(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn new(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn with_header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_string(), value.into()));
        self
    }

    fn body(mut self, bytes: Vec<u8>) -> Self {
        self.body = bytes;
        self
    }
}

fn reason(status: u16) -> &'static str {
    match status {
        101 => "Switching Protocols",
        200 => "OK",
        202 => "Accepted",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        415 => "Unsupported Media Type",
        426 => "Upgrade Required",
        500 => "Internal Server Error",
        _ => "OK",
    }
}

fn json_response(status: u16, body: String) -> Response {
    Response::new(status)
        .with_header("Content-Type", "application/json; charset=utf-8")
        .body(format!("{body}\n").into_bytes())
}

fn json_error(status: u16, message: &str) -> Response {
    json_response(
        status,
        J::Obj(vec![("error".to_string(), J::str(message))]).compact(),
    )
}

fn text_error(status: u16, message: &str) -> Response {
    Response::new(status)
        .with_header("Content-Type", "text/plain; charset=utf-8")
        .with_header("X-Content-Type-Options", "nosniff")
        .body(format!("{message}\n").into_bytes())
}

fn write_response(stream: &mut TcpStream, mut resp: Response, head_only: bool) -> io::Result<()> {
    let mut out = String::new();
    out.push_str(&format!(
        "HTTP/1.1 {} {}\r\n",
        resp.status,
        reason(resp.status)
    ));
    if !resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("Content-Length"))
    {
        resp.headers
            .push(("Content-Length".to_string(), resp.body.len().to_string()));
    }
    if !resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("Connection"))
    {
        resp.headers
            .push(("Connection".to_string(), "close".to_string()));
    }
    for (k, v) in &resp.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    if !head_only {
        bytes.extend_from_slice(&resp.body);
    }
    stream.write_all(&bytes)?;
    stream.flush()
}

fn read_request(stream: &mut TcpStream, stop: &AtomicBool) -> Option<Request> {
    read_request_with_timeouts(stream, stop, HEADER_TIMEOUT, BODY_TIMEOUT)
}

fn read_request_with_timeouts(
    stream: &mut TcpStream,
    stop: &AtomicBool,
    header_timeout: Duration,
    body_timeout: Duration,
) -> Option<Request> {
    let header_deadline = Instant::now() + header_timeout;
    let mut buf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        if stop.load(Ordering::SeqCst) || Instant::now() >= header_deadline {
            return None;
        }
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return None;
        }
        match stream.read(&mut tmp) {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&tmp[..n]),
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let mut lines = head.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let _version = parts.next().unwrap_or("HTTP/1.1");
    let (raw_path, raw_query) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target.as_str(), None),
    };
    let path = percent_decode(raw_path, false);
    let mut query = Vec::new();
    if let Some(q) = raw_query {
        for pair in q.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (k, v) = match pair.split_once('=') {
                Some((k, v)) => (k, v),
                None => (pair, ""),
            };
            query.push((percent_decode(k, true), percent_decode(v, true)));
        }
    }
    let mut headers = Vec::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    let host = headers
        .iter()
        .find(|(k, _)| k == "host")
        .map(|(_, v)| v.clone())
        .unwrap_or_default();
    let content_length: usize = headers
        .iter()
        .find(|(k, _)| k == "content-length")
        .and_then(|(_, v)| v.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let body_deadline = Instant::now() + body_timeout;
    let mut body = buf[header_end..].to_vec();
    let mut body_too_large = content_length > MAX_REQUEST_BODY;
    let cap = MAX_REQUEST_BODY + 1;
    while body.len() < content_length.min(cap) {
        if stop.load(Ordering::SeqCst) || Instant::now() >= body_deadline {
            return None;
        }
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => body.extend_from_slice(&tmp[..n]),
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    if body.len() > MAX_REQUEST_BODY || content_length > MAX_REQUEST_BODY {
        body_too_large = true;
    }
    if body.len() > MAX_REQUEST_BODY {
        body.truncate(MAX_REQUEST_BODY);
    }
    Some(Request {
        method,
        path,
        query,
        headers,
        host,
        body,
        body_too_large,
    })
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn percent_decode(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_digit(bytes[i + 1]), hex_digit(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        if plus_as_space && bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Go `url.QueryEscape`-compatible encoding (space as `+`, unreserved and
/// `-_.~` literal, UTF-8 bytes percent-encoded).
pub fn query_escape(input: &str) -> String {
    let mut out = String::new();
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn request_authorized(req: &Request, token: &str) -> bool {
    if token.is_empty() {
        return false;
    }
    let mut supplied = String::new();
    if let Some(header) = req.header("authorization") {
        if let Some(rest) = header.strip_prefix(AUTH_PREFIX) {
            supplied = rest.trim().to_string();
        }
    }
    if supplied.is_empty() {
        if let Some(cookie_header) = req.header("cookie") {
            for part in cookie_header.split(';') {
                if let Some((name, value)) = part.trim().split_once('=') {
                    if name.trim() == AUTH_COOKIE {
                        supplied = value.trim().to_string();
                        break;
                    }
                }
            }
        }
    }
    tokens_equal(&supplied, token)
}

fn tokens_equal(got: &str, want: &str) -> bool {
    if got.is_empty() || want.is_empty() {
        return false;
    }
    constant_time_eq(got.as_bytes(), want.as_bytes())
}

fn origin_host(origin: &str) -> Option<&str> {
    let (_, rest) = origin.split_once("://")?;
    if rest.is_empty() {
        return None;
    }
    let end = rest.find('/').unwrap_or(rest.len());
    let host = &rest[..end];
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

fn same_origin(origin: &str, host: &str) -> bool {
    match origin_host(origin) {
        Some(h) => h.eq_ignore_ascii_case(host),
        None => false,
    }
}

fn decode_body(req: &Request) -> Result<Value, String> {
    if req.body_too_large {
        return Err("http: request body too large".to_string());
    }
    if req.body.is_empty() {
        return Err("EOF".to_string());
    }
    json::parse(&String::from_utf8_lossy(&req.body))
}

fn body_object(value: &Value) -> Result<Option<&Value>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Object(_) => Ok(Some(value)),
        _ => Err("json: cannot unmarshal value into Go value of type struct".to_string()),
    }
}

fn body_str(value: &Value, key: &str) -> Result<String, String> {
    let Some(obj) = body_object(value)? else {
        return Ok(String::new());
    };
    match obj.get(key) {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(s)) => Ok(s.clone()),
        Some(_) => Err(format!(
            "json: cannot unmarshal value into Go struct field .{key} of type string"
        )),
    }
}

fn body_bool(value: &Value, key: &str) -> Result<bool, String> {
    let Some(obj) = body_object(value)? else {
        return Ok(false);
    };
    match obj.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!(
            "json: cannot unmarshal value into Go struct field .{key} of type bool"
        )),
    }
}

fn body_f64(value: &Value, key: &str) -> Result<f64, String> {
    let Some(obj) = body_object(value)? else {
        return Ok(0.0);
    };
    match obj.get(key) {
        None | Some(Value::Null) => Ok(0.0),
        Some(v @ Value::Number(_)) => v.as_f64().ok_or_else(|| {
            format!("json: cannot unmarshal number into Go struct field .{key} of type float64")
        }),
        Some(_) => Err(format!(
            "json: cannot unmarshal value into Go struct field .{key} of type float64"
        )),
    }
}

fn handle_connection(inner: Arc<Inner>, mut stream: TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(50)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let req = match read_request(&mut stream, &inner.stop) {
        Some(req) => req,
        None => return,
    };
    let head_only = req.method.eq_ignore_ascii_case("HEAD");

    // 1. Root token exchange (`sawt web`). Go performs this before origin and
    // content-type middleware checks.
    if req.path == "/" {
        if let Some(supplied) = req.query_get("token") {
            if !supplied.is_empty() {
                if !tokens_equal(supplied, &inner.token) {
                    let resp = text_error(401, "invalid API token; run: sawt web");
                    let _ = write_response(&mut stream, resp, head_only);
                    return;
                }
                let mut target = "/".to_string();
                if let Some(lang) = req.query_get("lang") {
                    if !lang.is_empty() {
                        target.push_str("?lang=");
                        target.push_str(&query_escape(lang));
                    }
                }
                let cookie = format!(
                    "{AUTH_COOKIE}={}; Path=/; HttpOnly; SameSite=Strict",
                    inner.token
                );
                let resp = Response::new(303)
                    .with_header("Set-Cookie", cookie)
                    .with_header("Location", target)
                    .with_header("Content-Type", "text/html; charset=utf-8")
                    .body(b"<a href=\"/\">See Other</a>.\n".to_vec());
                let _ = write_response(&mut stream, resp, head_only);
                return;
            }
        }
    }

    // 2. /api/* auth + no-store (Go only sets no-store after auth succeeds).
    let mut no_store = false;
    if req.path.starts_with("/api/") {
        if !request_authorized(&req, &inner.token) {
            let resp = json_error(401, "unauthorized; open the UI with: sawt web");
            let _ = write_response(&mut stream, resp, head_only);
            return;
        }
        no_store = true;
    }
    let with_no_store = |mut resp: Response| -> Response {
        if no_store {
            resp.headers
                .push(("Cache-Control".to_string(), "no-store".to_string()));
        }
        resp
    };

    // 3. Same-origin check when Origin is present.
    if let Some(origin) = req.header("origin") {
        if !origin.is_empty() && !same_origin(origin, &req.host) {
            let resp = with_no_store(text_error(403, "cross-origin requests are not allowed"));
            let _ = write_response(&mut stream, resp, head_only);
            return;
        }
    }

    // 4. Mutating requests require JSON.
    if matches!(req.method.as_str(), "POST" | "PUT" | "PATCH") {
        let ct = req.header("content-type").unwrap_or("");
        if !ct.starts_with("application/json") {
            let resp = with_no_store(text_error(415, "expected application/json"));
            let _ = write_response(&mut stream, resp, head_only);
            return;
        }
    }

    // 5. Streaming endpoints take over the socket.
    if req.path == "/api/events" {
        handle_events(inner, stream);
        return;
    }
    if req.path == "/api/stream" {
        handle_stream(inner, stream, &req, no_store);
        return;
    }

    let resp = with_no_store(route(inner, &req, &req.path, &stream));
    let _ = write_response(&mut stream, resp, head_only);
}

/// Ties a `Cancel` to the request lifetime: cancels when the client socket
/// disconnects (POLLRDHUP/HUP/ERR) or the server stops, like Go's r.Context().
fn with_request_cancel<F, R>(inner: &Arc<Inner>, stream: &TcpStream, cancel: &Cancel, f: F) -> R
where
    F: FnOnce() -> R,
{
    let done = Arc::new(AtomicBool::new(false));
    let watcher = match stream.try_clone() {
        Ok(sock) => {
            let done2 = Arc::clone(&done);
            let cancel2 = cancel.clone();
            let inner2 = Arc::clone(inner);
            Some(thread::spawn(move || {
                let fd = stream_socket_fd(&sock);
                while !done2.load(Ordering::SeqCst) {
                    if inner2.stop.load(Ordering::SeqCst) {
                        cancel2.cancel();
                        break;
                    }
                    match sys::wait_peer_closed(fd, &sock, 20) {
                        Ok(true) => {
                            cancel2.cancel();
                            break;
                        }
                        Ok(false) => {}
                        Err(_) => {
                            cancel2.cancel();
                            break;
                        }
                    }
                }
            }))
        }
        Err(_) => None,
    };
    let result = f();
    done.store(true, Ordering::SeqCst);
    if let Some(h) = watcher {
        let _ = h.join();
    }
    result
}

fn route(inner: Arc<Inner>, req: &Request, path: &str, stream: &TcpStream) -> Response {
    let d = &inner.daemon;
    match path {
        "/api/status" => json_response(200, d.status().to_json()),
        "/api/host" => {
            if req.method != "GET" {
                Response::new(405)
            } else {
                json_response(200, crate::host::host_json())
            }
        }
        "/api/logs" => {
            let logs = d.logs();
            json_response(200, crate::daemon::logs_to_j(&logs).compact())
        }
        "/api/saved" => {
            let devices = d.saved_devices();
            json_response(
                200,
                J::Obj(vec![(
                    "devices".to_string(),
                    J::Arr(devices.iter().map(|s| s.to_j()).collect()),
                )])
                .compact(),
            )
        }
        "/api/devices" => {
            let mut timeout = Duration::from_millis(3000);
            if let Some(v) = req.query_get("timeout") {
                if let Some(parsed) = crate::timefmt::parse_go_duration(v) {
                    timeout = parsed;
                }
            }
            let cancel = Cancel::new();
            with_request_cancel(&inner, stream, &cancel, || {
                match d.discover_with_cancel(timeout, &cancel) {
                    Ok(devices) => json_response(
                        200,
                        J::Obj(vec![(
                            "devices".to_string(),
                            J::Arr(devices.iter().map(|dev| dev.to_j()).collect()),
                        )])
                        .compact(),
                    ),
                    Err(err) => json_response(
                        200,
                        J::Obj(vec![
                            ("devices".to_string(), J::Arr(Vec::new())),
                            ("error".to_string(), J::str(err)),
                        ])
                        .compact(),
                    ),
                }
            })
        }
        "/api/connect" => match decode_body(req) {
            Err(e) => json_error(400, &e),
            Ok(v) => match body_str(&v, "target") {
                Err(e) => json_error(400, &e),
                Ok(target) => match d.start_stream(&target) {
                    Ok(()) => json_response(
                        202,
                        J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
                    ),
                    Err(e) => json_error(400, &e),
                },
            },
        },
        "/api/disconnect" => {
            d.disconnect_user();
            json_response(
                200,
                J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
            )
        }
        "/api/pair" => match decode_body(req) {
            Err(e) => json_error(400, &e),
            Ok(v) => match (body_str(&v, "target"), body_str(&v, "code")) {
                (Err(e), _) | (_, Err(e)) => json_error(400, &e),
                (Ok(target), Ok(code)) => {
                    let cancel = Cancel::new();
                    with_request_cancel(&inner, stream, &cancel, || {
                        match d.pair(&target, &code, &cancel) {
                            Ok(entry) => json_response(200, entry.to_json(false)),
                            Err(e) => json_error(400, &e),
                        }
                    })
                }
            },
        },
        "/api/unpair" => match decode_body(req) {
            Err(e) => json_error(400, &e),
            Ok(v) => match body_str(&v, "target") {
                Err(e) => json_error(400, &e),
                Ok(target) => {
                    if target.trim().is_empty() {
                        return json_error(400, "target is required");
                    }
                    match d.unpair(&target) {
                        Ok(()) => json_response(
                            200,
                            J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
                        ),
                        Err(e) => json_error(400, &e),
                    }
                }
            },
        },
        "/api/gain" => match decode_body(req) {
            Err(e) => json_error(400, &e),
            Ok(v) => match body_f64(&v, "gain") {
                Err(e) => json_error(400, &e),
                Ok(gain) => {
                    d.set_gain(gain);
                    json_response(
                        200,
                        J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
                    )
                }
            },
        },
        "/api/mute" => match decode_body(req) {
            Err(e) => json_error(400, &e),
            Ok(v) => match body_bool(&v, "mute") {
                Err(e) => json_error(400, &e),
                Ok(mute) => {
                    d.set_mute(mute);
                    json_response(
                        200,
                        J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
                    )
                }
            },
        },
        "/api/config" => match req.method.as_str() {
            "GET" => json_response(200, config::config_to_json(&d.config(), true)),
            "PUT" => match decode_body(req) {
                Err(e) => json_error(400, &e),
                Ok(v) => match config::config_from_json_value(&v) {
                    Err(e) => json_error(400, &e),
                    Ok(incoming) => match d.update_config(incoming) {
                        Ok(()) => json_response(200, config::config_to_json(&d.config(), true)),
                        Err(e) => json_error(500, &e),
                    },
                },
            },
            _ => Response::new(405),
        },
        "/api/autostart" => match req.method.as_str() {
            "GET" => match autostart::status() {
                Ok(st) => json_response(200, st.to_json()),
                Err(e) => json_error(500, &e),
            },
            "PUT" => match decode_body(req) {
                Err(e) => json_error(400, &e),
                Ok(v) => match body_bool(&v, "enabled") {
                    Err(e) => json_error(400, &e),
                    Ok(enabled) => {
                        let res = if enabled {
                            autostart::enable().map(|_| ())
                        } else {
                            autostart::disable()
                        };
                        if let Err(e) = res {
                            return json_error(500, &e);
                        }
                        match autostart::status() {
                            Ok(st) => json_response(200, st.to_json()),
                            Err(e) => json_error(500, &e),
                        }
                    }
                },
            },
            _ => Response::new(405),
        },
        "/api/shutdown" => {
            if req.method != "POST" {
                return Response::new(405);
            }
            let shutdown = inner
                .shutdown
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            if let Some(cb) = shutdown {
                thread::spawn(move || {
                    thread::sleep(Duration::from_millis(100));
                    cb();
                });
            }
            json_response(
                200,
                J::Obj(vec![("ok".to_string(), J::Bool(true))]).compact(),
            )
        }
        _ => static_response(path),
    }
}

/// Mirrors Go `handleStatic`: security headers + exact embedded bytes,
/// `index.html`/`favicon.svg` services, and SPA fallback to `index.html`.
fn static_response(path: &str) -> Response {
    let mut resp = Response::new(200)
        .with_header("X-Content-Type-Options", "nosniff")
        .with_header("Referrer-Policy", "no-referrer")
        .with_header("Content-Security-Policy", STATIC_CSP);
    // Go ServeFileFS rejects `..` path elements before serving.
    if path.split(['/', '\\']).any(|segment| segment == "..") {
        return Response::new(400)
            .with_header("X-Content-Type-Options", "nosniff")
            .with_header("Referrer-Policy", "no-referrer")
            .with_header("Content-Security-Policy", STATIC_CSP)
            .with_header("Content-Type", "text/plain; charset=utf-8")
            .body(b"invalid URL path\n".to_vec());
    }
    let name = path.strip_prefix('/').unwrap_or(path);
    if name == "favicon.svg" {
        return resp
            .with_header("Content-Type", "image/svg+xml")
            .with_header("Accept-Ranges", "bytes")
            .body(FAVICON_SVG.to_vec());
    }
    resp = resp
        .with_header("Content-Type", "text/html; charset=utf-8")
        .with_header("Accept-Ranges", "bytes")
        .body(INDEX_HTML.to_vec());
    resp
}

fn write_chunk(stream: &mut TcpStream, data: &[u8]) -> io::Result<()> {
    if data.is_empty() {
        return Ok(());
    }
    let header = format!("{:x}\r\n", data.len());
    stream.write_all(header.as_bytes())?;
    stream.write_all(data)?;
    stream.write_all(b"\r\n")?;
    stream.flush()
}

fn handle_events(inner: Arc<Inner>, mut stream: TcpStream) {
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nTransfer-Encoding: chunked\r\n\r\n";
    if stream.write_all(head.as_bytes()).is_err() || stream.flush().is_err() {
        return;
    }
    let receiver = inner.daemon.subscribe();
    let initial = Event {
        kind: "status".to_string(),
        status: inner.daemon.status(),
        log: None,
        devices: None,
    };
    let line = format!("data: {}\n\n", initial.to_json());
    if write_chunk(&mut stream, line.as_bytes()).is_err() {
        return;
    }
    let mut last_ping = Instant::now();
    let mut write_failed = false;
    loop {
        if inner.stop.load(Ordering::SeqCst) {
            break;
        }
        // Detect client disconnect promptly (raw HTTP/SSE client closed).
        if sys::peer_closed(stream_socket_fd(&stream), &stream) {
            break;
        }
        match receiver.recv_timeout(Duration::from_millis(50)) {
            Ok(ev) => {
                let line = format!("data: {}\n\n", ev.to_json());
                if write_chunk(&mut stream, line.as_bytes()).is_err() {
                    write_failed = true;
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if last_ping.elapsed() >= Duration::from_secs(15) {
            if write_chunk(&mut stream, b": ping\n\n").is_err() {
                write_failed = true;
                break;
            }
            last_ping = Instant::now();
        }
    }
    if !write_failed {
        let _ = stream.write_all(b"0\r\n\r\n");
        let _ = stream.flush();
    }
}

fn header_has_token(value: Option<&str>, token: &str) -> bool {
    let Some(value) = value else {
        return false;
    };
    value.split(',').any(|part| {
        part.trim().eq_ignore_ascii_case(token) || {
            part.trim()
                .split(';')
                .next()
                .map(|v| v.trim().eq_ignore_ascii_case(token))
                .unwrap_or(false)
        }
    })
}

fn handle_stream(inner: Arc<Inner>, mut stream: TcpStream, req: &Request, no_store: bool) {
    if !header_has_token(req.header("connection"), "upgrade")
        || !header_has_token(req.header("upgrade"), "websocket")
    {
        let resp = text_error(
            400,
            "websocket: the client is not using the WebSocket protocol",
        );
        let _ = write_response(&mut stream, resp, false);
        return;
    }
    if req.method != "GET" {
        let resp = text_error(
            405,
            "websocket: the client is not using the WebSocket protocol",
        );
        let _ = write_response(&mut stream, resp, false);
        return;
    }
    let version = req.header("sec-websocket-version").unwrap_or("");
    if version != "13" {
        let resp = Response::new(426)
            .with_header("Sec-WebSocket-Version", "13")
            .body(
                b"websocket: unsupported version: 13 not found in 'Sec-Websocket-Version' header"
                    .to_vec(),
            );
        let _ = write_response(&mut stream, resp, false);
        return;
    }
    let Some(key) = req.header("sec-websocket-key").filter(|k| !k.is_empty()) else {
        let resp = text_error(
            400,
            "websocket: not a websocket handshake: 'Sec-WebSocket-Key' header is missing or blank",
        );
        let _ = write_response(&mut stream, resp, false);
        return;
    };
    if let Some(origin) = req.header("origin") {
        if !origin.is_empty() && !same_origin(origin, &req.host) {
            let resp = text_error(
                403,
                "websocket: request origin not allowed by Upgrader.CheckOrigin",
            );
            let _ = write_response(&mut stream, resp, false);
            return;
        }
    }
    let mut input = Vec::from(key.as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    let accept = base64_encode(&sha1(&input));
    let mut head = String::new();
    head.push_str("HTTP/1.1 101 Switching Protocols\r\n");
    head.push_str("Upgrade: websocket\r\n");
    head.push_str("Connection: Upgrade\r\n");
    head.push_str(&format!("Sec-WebSocket-Accept: {accept}\r\n"));
    if no_store {
        head.push_str("Cache-Control: no-store\r\n");
    }
    head.push_str("\r\n");
    if stream.write_all(head.as_bytes()).is_err() {
        return;
    }
    let _ = stream.flush();

    let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let feed = inner.daemon.feed();
    let mut inbuf: Vec<u8> = Vec::new();
    let mut tmp = [0u8; 4096];
    let mut fragment_open = false;
    'outer: loop {
        if inner.stop.load(Ordering::SeqCst) {
            let _ = write_ws_frame(&mut stream, 0x8, &[]);
            break;
        }
        loop {
            match feed.try_recv() {
                Ok(frame) => {
                    if write_ws_frame(&mut stream, 0x2, &frame).is_err() {
                        break 'outer;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'outer,
            }
        }
        match stream.read(&mut tmp) {
            Ok(0) => break,
            Ok(n) => inbuf.extend_from_slice(&tmp[..n]),
            Err(e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
        loop {
            match parse_ws_client_frame(&mut inbuf) {
                Ok(None) => break,
                Ok(Some(frame)) => match frame.opcode {
                    0x8 => {
                        if frame.payload.len() == 1 {
                            let _ = write_ws_close_code(&mut stream, 1002);
                            break 'outer;
                        }
                        let _ = write_ws_frame(
                            &mut stream,
                            0x8,
                            &frame.payload[..frame.payload.len().min(125)],
                        );
                        break 'outer;
                    }
                    0x9 => {
                        if write_ws_frame(&mut stream, 0xA, &frame.payload).is_err() {
                            break 'outer;
                        }
                    }
                    0xA => {}
                    0x0 => {
                        if !fragment_open {
                            let _ = write_ws_close_code(&mut stream, 1002);
                            break 'outer;
                        }
                        if frame.fin {
                            fragment_open = false;
                        }
                    }
                    0x1 | 0x2 => {
                        if fragment_open {
                            let _ = write_ws_close_code(&mut stream, 1002);
                            break 'outer;
                        }
                        if !frame.fin {
                            fragment_open = true;
                        }
                    }
                    _ => {
                        let _ = write_ws_close_code(&mut stream, 1002);
                        break 'outer;
                    }
                },
                Err(code) => {
                    let _ = write_ws_close_code(&mut stream, code);
                    break 'outer;
                }
            }
        }
    }
}

fn write_ws_close_code(stream: &mut TcpStream, code: u16) -> io::Result<()> {
    write_ws_frame(stream, 0x8, &code.to_be_bytes())
}

fn write_ws_frame(stream: &mut TcpStream, opcode: u8, payload: &[u8]) -> io::Result<()> {
    let mut frame = Vec::with_capacity(payload.len() + 10);
    frame.push(0x80 | (opcode & 0x0f));
    let len = payload.len();
    if len <= 125 {
        frame.push(len as u8);
    } else if len <= u16::MAX as usize {
        frame.push(126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(payload);
    stream.write_all(&frame)?;
    stream.flush()
}

#[derive(Debug, PartialEq, Eq)]
struct WsClientFrame {
    opcode: u8,
    fin: bool,
    payload: Vec<u8>,
}

fn parse_ws_client_frame(buf: &mut Vec<u8>) -> Result<Option<WsClientFrame>, u16> {
    if buf.len() < 2 {
        return Ok(None);
    }
    let b0 = buf[0];
    let b1 = buf[1];
    if b0 & 0x70 != 0 {
        return Err(1002);
    }
    let fin = (b0 & 0x80) != 0;
    let opcode = b0 & 0x0f;
    let is_control = opcode & 0x08 != 0;
    if !matches!(opcode, 0x0 | 0x1 | 0x2 | 0x8 | 0x9 | 0xA) {
        return Err(1002);
    }
    let masked = (b1 & 0x80) != 0;
    if !masked {
        return Err(1002);
    }
    let len7 = (b1 & 0x7f) as usize;
    if is_control && (!fin || len7 > 125) {
        return Err(1002);
    }
    let mut offset = 2usize;
    let payload_len = if len7 <= 125 {
        len7
    } else if len7 == 126 {
        if buf.len() < 4 {
            return Ok(None);
        }
        offset = 4;
        u16::from_be_bytes([buf[2], buf[3]]) as usize
    } else {
        if buf.len() < 10 {
            return Ok(None);
        }
        offset = 10;
        let mut arr = [0u8; 8];
        arr.copy_from_slice(&buf[2..10]);
        let v = u64::from_be_bytes(arr);
        if v > 1 << 20 {
            return Err(1009);
        }
        v as usize
    };
    if is_control && payload_len > 125 {
        return Err(1002);
    }
    if payload_len > 1 << 20 {
        return Err(1009);
    }
    if opcode == 0x8 && payload_len == 1 {
        return Err(1002);
    }
    let mask_offset = offset;
    offset += 4;
    if buf.len() < offset + payload_len {
        return Ok(None);
    }
    let mut payload = buf[offset..offset + payload_len].to_vec();
    let mask = [
        buf[mask_offset],
        buf[mask_offset + 1],
        buf[mask_offset + 2],
        buf[mask_offset + 3],
    ];
    for (i, b) in payload.iter_mut().enumerate() {
        *b ^= mask[i % 4];
    }
    buf.drain(..offset + payload_len);
    Ok(Some(WsClientFrame {
        opcode,
        fin,
        payload,
    }))
}

/// Exposed helper for tests/clients constructing same-origin Host checks.
pub fn host_by_addr(addr: &str) -> &str {
    addr
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::parse;

    #[test]
    fn token_compare_and_cookie_parse_rules() {
        assert!(tokens_equal("abc", "abc"));
        assert!(!tokens_equal("", ""));
        assert!(!tokens_equal("abc", "abd"));
        assert_eq!(percent_decode("a%20b+c", true), "a b c");
        assert_eq!(percent_decode("a%20b+c", false), "a b+c");
        assert_eq!(query_escape("a b/ص"), "a+b%2F%D8%B5");
    }

    #[test]
    fn origin_rules() {
        assert!(same_origin("http://127.0.0.1:8787", "127.0.0.1:8787"));
        assert!(same_origin("https://LOCALHOST:1", "localhost:1"));
        assert!(!same_origin("http://evil.example", "127.0.0.1:8787"));
        assert!(!same_origin("null", "127.0.0.1:8787"));
    }

    #[test]
    fn json_body_cap_flag_reported() {
        let req = Request {
            method: "POST".into(),
            path: "/api/gain".into(),
            query: vec![],
            headers: vec![],
            host: String::new(),
            body: br#"{"gain":1}"#.to_vec(),
            body_too_large: false,
        };
        let v = decode_body(&req).unwrap();
        assert_eq!(body_f64(&v, "gain").unwrap(), 1.0);
        let huge = Request {
            body_too_large: true,
            ..req
        };
        assert!(decode_body(&huge).unwrap_err().contains("too large"));
        let parsed = parse(r#"{"gain":1.5}"#).unwrap();
        assert_eq!(body_f64(&parsed, "gain").unwrap(), 1.5);
    }

    #[test]
    fn config_json_roundtrip_and_token_strip() {
        let mut cfg = config::Config::new_default();
        cfg.daemon.web_addr = "127.0.0.1:9999".into();
        cfg.audio.gain = 1.25;
        cfg.devices.push(config::DeviceEntry {
            id: "d1".into(),
            name: "Phone".into(),
            address: "192.168.1.5:8765".into(),
            token: "secret".into(),
            cert_sha256: "abc".into(),
        });
        let stripped = config::config_to_json(&cfg, true);
        assert!(stripped.contains("\"Token\":\"\""), "{stripped}");
        assert!(!stripped.contains("secret"));
        let v = json::parse(&stripped).unwrap();
        let back = config::config_from_json_value(&v).unwrap();
        assert_eq!(back.audio.gain, 1.25);
        assert_eq!(back.daemon.web_addr, "127.0.0.1:9999");
        assert_eq!(back.devices[0].token, "");
        assert_eq!(back.devices[0].cert_sha256, "abc");
        assert_eq!(back.devices[0].id, "d1");
    }
    #[test]
    fn malformed_percent_and_query_escape_are_byte_safe() {
        assert_eq!(percent_decode("%é%", true), "%é%");
        assert_eq!(percent_decode("%€", false), "%€");
        assert_eq!(percent_decode("%2G", true), "%2G");
        assert_eq!(percent_decode("%E2%82%AC", false), "€");
        assert_eq!(percent_decode("%2", true), "%2");
        assert_eq!(percent_decode("%", true), "%");
        assert_eq!(percent_decode("a%2Bb+c", true), "a+b c");
        assert_eq!(query_escape("tok+& = ص"), "tok%2B%26+%3D+%D8%B5");
    }

    #[test]
    fn slowloris_header_and_body_deadlines_close_connection() {
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let stop = AtomicBool::new(false);

        // Header timeout: partial request line, never finishing headers.
        let writer = thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            let _ = s.write_all(b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n");
            thread::sleep(Duration::from_millis(350));
        });
        let (mut server, _) = listener.accept().unwrap();
        server
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let start = Instant::now();
        let res = read_request_with_timeouts(
            &mut server,
            &stop,
            Duration::from_millis(100),
            Duration::from_millis(100),
        );
        let elapsed = start.elapsed();
        assert!(res.is_none(), "slowloris header must time out");
        assert!(elapsed >= Duration::from_millis(80), "elapsed={elapsed:?}");
        assert!(elapsed < Duration::from_secs(1), "elapsed={elapsed:?}");
        let _ = writer.join();

        // Body timeout: complete headers with Content-Length but short body.
        let writer = thread::spawn(move || {
            let mut s = TcpStream::connect(addr).unwrap();
            let _ =
                s.write_all(b"POST /api/gain HTTP/1.1\r\nHost: x\r\nContent-Length: 10\r\n\r\nab");
            thread::sleep(Duration::from_millis(350));
        });
        let (mut server, _) = listener.accept().unwrap();
        server
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        let start = Instant::now();
        let res = read_request_with_timeouts(
            &mut server,
            &stop,
            Duration::from_secs(1),
            Duration::from_millis(100),
        );
        let elapsed = start.elapsed();
        assert!(res.is_none(), "slow body must time out");
        assert!(elapsed >= Duration::from_millis(80), "elapsed={elapsed:?}");
        assert!(elapsed < Duration::from_secs(1), "elapsed={elapsed:?}");
        let _ = writer.join();
    }

    #[test]
    fn ws_parser_rejects_unmasked_and_invalid_control_frames() {
        // Unmasked client frame is a protocol error (close 1002).
        let mut unmasked = vec![0x81, 0x02, b'h', b'i'];
        assert_eq!(parse_ws_client_frame(&mut unmasked), Err(1002));

        // Oversized control frame (ping with 126-byte payload length marker).
        let mut big_ping = vec![0x89, 0x80 | 126, 0x00, 126];
        big_ping.extend_from_slice(&[1, 2, 3, 4]);
        big_ping.extend(std::iter::repeat_n(b'x', 126));
        assert_eq!(parse_ws_client_frame(&mut big_ping), Err(1002));

        // Non-FIN control frame.
        let mut frag_ping = vec![0x09, 0x80, 1, 2, 3, 4];
        assert_eq!(parse_ws_client_frame(&mut frag_ping), Err(1002));

        // Reserved bits set.
        let mut rsv = vec![0xC1, 0x80, 1, 2, 3, 4];
        assert_eq!(parse_ws_client_frame(&mut rsv), Err(1002));

        // Close frame with 1-byte payload is invalid.
        let mask = [1u8, 2, 3, 4];
        let mut close1 = vec![0x88, 0x81];
        close1.extend_from_slice(&mask);
        close1.push(b'x' ^ mask[0]);
        assert_eq!(parse_ws_client_frame(&mut close1), Err(1002));

        // Valid masked ping parses; payload unmasked.
        let mut ping = vec![0x89, 0x82];
        ping.extend_from_slice(&mask);
        let payload = b"hi";
        for (i, b) in payload.iter().enumerate() {
            ping.push(b ^ mask[i % 4]);
        }
        let frame = parse_ws_client_frame(&mut ping).unwrap().unwrap();
        assert_eq!(frame.opcode, 0x9);
        assert!(frame.fin);
        assert_eq!(frame.payload, b"hi");
        assert!(ping.is_empty());

        // Valid masked binary (fragmented FIN=0) parses with fin=false.
        let mut bin = vec![0x02, 0x81];
        bin.extend_from_slice(&mask);
        bin.push(0xAA ^ mask[0]);
        let frame = parse_ws_client_frame(&mut bin).unwrap().unwrap();
        assert_eq!(frame.opcode, 0x2);
        assert!(!frame.fin);
        assert_eq!(frame.payload, vec![0xAA]);
    }
}
