//! TLS 1.2+1.3 client via system mbedTLS 3.6.8 and the C shim
//! (`src/mbedtls_shim.c`), with leaf certificate SHA-256 pinning (TOFU when
//! the pin is empty) and no system CA validation. Matches the legacy Go
//! implementation.

use crate::cancel::Cancel;
use crate::crypto::{constant_time_eq, hex_lower, sha256};
use crate::sys;
use std::ffi::{CStr, CString};
use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::os::raw::{c_char, c_int, c_void};
use std::time::{Duration, Instant};

#[cfg(unix)]
fn socket_fd(stream: &TcpStream) -> sys::SocketFd {
    use std::os::unix::io::AsRawFd;
    stream.as_raw_fd() as sys::SocketFd
}

#[cfg(windows)]
fn socket_fd(stream: &TcpStream) -> sys::SocketFd {
    use std::os::windows::io::AsRawSocket;
    stream.as_raw_socket() as sys::SocketFd
}

const MBEDTLS_ERR_SSL_WANT_READ: c_int = -0x6900;
const MBEDTLS_ERR_SSL_WANT_WRITE: c_int = -0x6880;
const MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY: c_int = -0x7880;
const MBEDTLS_ERR_SSL_CONN_EOF: c_int = -0x7280;

extern "C" {
    fn sawt_tls_version_check(errbuf: *mut c_char, errlen: usize) -> c_int;
    fn sawt_tls_new() -> *mut c_void;
    fn sawt_tls_free(ctx: *mut c_void);
    fn sawt_tls_setup(ctx: *mut c_void, hostname: *const c_char, fd: isize) -> c_int;
    fn sawt_tls_handshake(ctx: *mut c_void) -> c_int;
    fn sawt_tls_read(ctx: *mut c_void, buf: *mut u8, len: usize) -> c_int;
    fn sawt_tls_write(ctx: *mut c_void, buf: *const u8, len: usize) -> c_int;
    fn sawt_tls_close_notify(ctx: *mut c_void) -> c_int;
    fn sawt_tls_peer_fingerprint_sha256(ctx: *mut c_void, out: *mut u8) -> c_int;
    fn sawt_tls_strerror(errnum: c_int, buffer: *mut c_char, buflen: usize);
}

fn ssl_error_string(code: c_int) -> String {
    let mut buf = [0 as c_char; 256];
    // Safe: the shim writes a NUL-terminated message into the live buffer.
    unsafe {
        sawt_tls_strerror(code, buf.as_mut_ptr(), buf.len());
        let msg = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
        if msg.is_empty() {
            format!("mbedtls error {code}")
        } else {
            msg
        }
    }
}

/// Verifies that the loaded mbedTLS library matches the headers the shim was
/// compiled against; fails closed on mismatch.
pub fn check_runtime_version() -> Result<(), String> {
    let mut buf = [0 as c_char; 256];
    // Safe: live buffer passed with its length.
    let rc = unsafe { sawt_tls_version_check(buf.as_mut_ptr(), buf.len()) };
    if rc == 0 {
        return Ok(());
    }
    // Safe: shim NUL-terminates the error message.
    let msg = unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_string_lossy()
        .into_owned();
    Err(format!(
        "tls: {}",
        if msg.is_empty() {
            "mbedTLS runtime version mismatch".to_string()
        } else {
            msg
        }
    ))
}

pub fn cert_fingerprint(der: &[u8]) -> String {
    hex_lower(&sha256(der))
}

// Compatibility alias used by tests in other modules; avoids unused warning
// while keeping the single implementation here.
pub fn cert_fingerprint_bytes(der: &[u8]) -> String {
    cert_fingerprint(der)
}

/// Reports whether s looks like a SHA-256 fingerprint: exactly 64 lowercase
/// hex characters.
pub fn valid_fingerprint(s: &str) -> bool {
    if s.len() != 64 {
        return false;
    }
    s.bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn truncate12(s: &str) -> &str {
    let end = s.char_indices().nth(12).map(|(i, _)| i).unwrap_or(s.len());
    &s[..end]
}

/// Fails closed when the presented pin does not match the expected pin.
/// Empty expected pin means TOFU (accept and record observed).
pub fn check_pin(expect_fp: &str, observed: &str) -> Result<(), String> {
    if expect_fp.is_empty() {
        return Ok(());
    }
    if !constant_time_eq(expect_fp.as_bytes(), observed.as_bytes()) {
        return Err(format!(
            "tls: certificate fingerprint mismatch (expected {}…, got {}…): the phone's certificate changed — re-pair with a new 6-digit code",
            truncate12(expect_fp),
            truncate12(observed)
        ));
    }
    Ok(())
}

/// Fails closed when the server contradicts the pinned fingerprint inside its
/// JSON control messages. Malformed or empty advertisements are ignored.
pub fn check_advertised_fp(advertised: &str, observed: &str) -> Result<(), String> {
    if advertised.is_empty() || observed.is_empty() {
        return Ok(());
    }
    if !valid_fingerprint(advertised) {
        return Ok(());
    }
    if !constant_time_eq(advertised.as_bytes(), observed.as_bytes()) {
        return Err(format!(
            "tls: server advertised cert_sha256 {}… but presented {}…",
            truncate12(advertised),
            truncate12(observed)
        ));
    }
    Ok(())
}

pub enum ReadResult {
    Data(usize),
    Eof,
    WantRead,
    WantWrite,
}

pub struct TlsStream {
    stream: TcpStream,
    ctx: *mut c_void,
    setup_done: bool,
    closed_notified: bool,
}

impl TlsStream {
    pub fn raw_fd(&self) -> sys::SocketFd {
        socket_fd(&self.stream)
    }

    /// Polls the socket for readiness until timeout. Returns Ok(true) when a
    /// poll event is present, Ok(false) on timeout.
    pub fn poll_ready(&self, want_write: bool, timeout: Duration) -> io::Result<bool> {
        let events = if want_write {
            sys::POLLOUT
        } else {
            sys::POLLIN
        };
        let ms = timeout.as_millis().min(c_int::MAX as u128) as c_int;
        let revents = sys::poll_fd(self.raw_fd(), events, ms)?;
        Ok(revents != 0)
    }

    fn wait_ready(
        &self,
        want_write: bool,
        deadline: Instant,
        cancel: &Cancel,
    ) -> Result<bool, String> {
        loop {
            if cancel.is_cancelled() {
                return Err("context canceled".to_string());
            }
            let now = Instant::now();
            if now >= deadline {
                return Ok(false);
            }
            let slice = deadline
                .saturating_duration_since(now)
                .min(Duration::from_millis(100));
            match self.poll_ready(want_write, slice) {
                Ok(true) => return Ok(true),
                Ok(false) => continue,
                Err(e) => return Err(format!("poll: {e}")),
            }
        }
    }

    pub fn try_read(&mut self, buf: &mut [u8]) -> Result<ReadResult, String> {
        if buf.is_empty() {
            return Ok(ReadResult::Data(0));
        }
        // Safe: ctx is the opaque shim-owned context for this live stream;
        // buf is a live writable slice.
        let rc = unsafe { sawt_tls_read(self.ctx, buf.as_mut_ptr(), buf.len()) };
        if rc > 0 {
            Ok(ReadResult::Data(rc as usize))
        } else if rc == 0 {
            Ok(ReadResult::Eof)
        } else if rc == MBEDTLS_ERR_SSL_WANT_READ {
            Ok(ReadResult::WantRead)
        } else if rc == MBEDTLS_ERR_SSL_WANT_WRITE {
            Ok(ReadResult::WantWrite)
        } else if rc == MBEDTLS_ERR_SSL_PEER_CLOSE_NOTIFY || rc == MBEDTLS_ERR_SSL_CONN_EOF {
            Ok(ReadResult::Eof)
        } else {
            Err(format!("tls read: {}", ssl_error_string(rc)))
        }
    }

    pub fn write_all_timeout(
        &mut self,
        data: &[u8],
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        self.write_all_until(data, deadline, cancel)
    }

    /// Writes all bytes before one absolute deadline shared with the caller.
    pub fn write_all_until(
        &mut self,
        data: &[u8],
        deadline: Instant,
        cancel: &Cancel,
    ) -> Result<(), String> {
        let mut remaining = data;
        while !remaining.is_empty() {
            if cancel.is_cancelled() {
                return Err("context canceled".to_string());
            }
            if Instant::now() >= deadline {
                return Err("tls write: i/o timeout".to_string());
            }
            // Safe: ctx is the opaque live context; remaining is a live slice.
            let rc = unsafe { sawt_tls_write(self.ctx, remaining.as_ptr(), remaining.len()) };
            if rc > 0 {
                remaining = &remaining[rc as usize..];
                continue;
            }
            if rc == 0 {
                return Err("tls write: connection closed".to_string());
            }
            let want_write = if rc == MBEDTLS_ERR_SSL_WANT_WRITE {
                true
            } else if rc == MBEDTLS_ERR_SSL_WANT_READ {
                false
            } else {
                return Err(format!("tls write: {}", ssl_error_string(rc)));
            };
            if !self.wait_ready(want_write, deadline, cancel)? {
                return Err("tls write: i/o timeout".to_string());
            }
        }
        Ok(())
    }

    pub fn close_notify(&mut self) {
        if self.closed_notified || !self.setup_done {
            return;
        }
        self.closed_notified = true;
        // Safe: best-effort close_notify on the opaque live context.
        unsafe {
            let _ = sawt_tls_close_notify(self.ctx);
        }
    }
}

impl Drop for TlsStream {
    fn drop(&mut self) {
        self.close_notify();
        // Safe: ctx was allocated by sawt_tls_new and is freed exactly once.
        unsafe {
            sawt_tls_free(self.ctx);
        }
        self.ctx = std::ptr::null_mut();
    }
}

fn peer_fingerprint(ctx: *mut c_void) -> Result<String, String> {
    let mut digest = [0u8; 32];
    // Safe: shim hashes the real peer cert DER via mbedTLS headers and writes
    // exactly 32 bytes into the live buffer.
    let rc = unsafe { sawt_tls_peer_fingerprint_sha256(ctx, digest.as_mut_ptr()) };
    if rc != 0 {
        return Err("tls: server presented no certificate".to_string());
    }
    Ok(hex_lower(&digest))
}

fn parse_host_port(addr: &str) -> Result<(String, u16), String> {
    if let Some(rest) = addr.strip_prefix('[') {
        let Some(end) = rest.find(']') else {
            return Err(format!("invalid address {addr:?}"));
        };
        let host = &rest[..end];
        let after = &rest[end + 1..];
        let port = after
            .strip_prefix(':')
            .ok_or_else(|| format!("missing port in address {addr:?}"))?
            .parse::<u16>()
            .map_err(|_| format!("invalid port in address {addr:?}"))?;
        return Ok((host.to_string(), port));
    }
    let (host, port) = addr
        .rsplit_once(':')
        .ok_or_else(|| format!("missing port in address {addr:?}"))?;
    let port = port
        .parse::<u16>()
        .map_err(|_| format!("invalid port in address {addr:?}"))?;
    Ok((host.to_string(), port))
}

fn tcp_connect_until(addr: &str, deadline: Instant, cancel: &Cancel) -> Result<TcpStream, String> {
    let addrs: Vec<_> = addr
        .to_socket_addrs()
        .map_err(|e| format!("dial tcp {addr}: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("dial tcp {addr}: no addresses"));
    }
    let mut last_err = None;
    for sockaddr in addrs {
        if cancel.is_cancelled() {
            return Err("context canceled".to_string());
        }
        let now = Instant::now();
        if now >= deadline {
            last_err = Some("i/o timeout".to_string());
            break;
        }
        let remaining = deadline.saturating_duration_since(now);
        match TcpStream::connect_timeout(&sockaddr, remaining) {
            Ok(stream) => {
                let _ = stream.set_nodelay(true);
                let _ = stream.set_nonblocking(true);
                return Ok(stream);
            }
            Err(e) => last_err = Some(e.to_string()),
        }
    }
    Err(format!(
        "dial tcp {addr}: {}",
        last_err.unwrap_or_else(|| "connection failed".to_string())
    ))
}

/// Connects TCP + TLS (TLS 1.2..1.3, no system CA validation) and verifies
/// the leaf SHA-256 pin before returning. An empty `expect_fp` performs TOFU
/// and returns the observed fingerprint.
pub fn dial_tls(
    addr: &str,
    expect_fp: &str,
    timeout: Duration,
    cancel: &Cancel,
) -> Result<(TlsStream, String), String> {
    dial_tls_until(addr, expect_fp, Instant::now() + timeout, cancel)
}

/// Like `dial_tls` with one absolute deadline covering TCP connect and the
/// TLS handshake.
pub fn dial_tls_until(
    addr: &str,
    expect_fp: &str,
    deadline: Instant,
    cancel: &Cancel,
) -> Result<(TlsStream, String), String> {
    check_runtime_version()?;
    #[cfg(windows)]
    sys::ensure_winsock();
    let stream = tcp_connect_until(addr, deadline, cancel)?;
    let fd = socket_fd(&stream);
    // Safe: allocates and initialises correctly sized mbedTLS contexts in the
    // shim and returns an opaque pointer (or NULL on failure/version mismatch).
    let ctx = unsafe { sawt_tls_new() };
    if ctx.is_null() {
        return Err("tls: initialize mbedTLS context failed".to_string());
    }
    let mut tls = TlsStream {
        stream,
        ctx,
        setup_done: false,
        closed_notified: false,
    };
    let host = parse_host_port(addr)
        .ok()
        .and_then(|(host, _)| CString::new(host).ok());
    let host_ptr = host
        .as_ref()
        .map(|h| h.as_ptr())
        .unwrap_or(std::ptr::null());
    // Safe: ctx is opaque and live; hostname is a valid NUL-terminated string
    // for the duration of the call or NULL.
    let rc = unsafe { sawt_tls_setup(tls.ctx, host_ptr, fd as isize) };
    if rc != 0 {
        return Err(format!("tls setup: {}", ssl_error_string(rc)));
    }
    tls.setup_done = true;
    loop {
        if cancel.is_cancelled() {
            return Err("context canceled".to_string());
        }
        // Safe: opaque live context.
        let rc = unsafe { sawt_tls_handshake(tls.ctx) };
        if rc == 0 {
            break;
        }
        let want_write = if rc == MBEDTLS_ERR_SSL_WANT_READ {
            false
        } else if rc == MBEDTLS_ERR_SSL_WANT_WRITE {
            true
        } else {
            return Err(format!("tls handshake: {}", ssl_error_string(rc)));
        };
        let now = Instant::now();
        if now >= deadline {
            return Err("tls handshake: i/o timeout".to_string());
        }
        let slice = deadline
            .saturating_duration_since(now)
            .min(Duration::from_millis(100));
        let events = if want_write {
            sys::POLLOUT
        } else {
            sys::POLLIN
        };
        let revents = sys::poll_fd(
            fd,
            events,
            slice.as_millis().min(c_int::MAX as u128) as c_int,
        )
        .map_err(|e| format!("tls handshake: poll: {e}"))?;
        if revents == 0 {
            continue;
        }
    }
    let observed = peer_fingerprint(tls.ctx)?;
    check_pin(expect_fp, &observed)?;
    Ok((tls, observed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_mbedtls_version_matches_headers() {
        check_runtime_version().expect("mbedTLS runtime must match headers");
    }

    #[test]
    fn valid_fingerprint_rules() {
        let good = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        assert!(valid_fingerprint(good));
        for bad in [
            String::new(),
            good[..63].to_string(),
            format!("{good}0"),
            good.to_uppercase(),
            "g".repeat(64),
            " ".repeat(64),
        ] {
            assert!(!valid_fingerprint(&bad), "should reject {bad:?}");
        }
    }

    #[test]
    fn cert_fingerprint_vectors() {
        assert_eq!(
            cert_fingerprint(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            cert_fingerprint(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn check_pin_tofu_match_and_mismatch_message() {
        let fp = "a".repeat(64);
        let other = "b".repeat(64);
        assert!(check_pin("", &fp).is_ok());
        assert!(check_pin(&fp, &fp).is_ok());
        let err = check_pin(&other, &fp).unwrap_err();
        assert_eq!(
            err,
            format!(
                "tls: certificate fingerprint mismatch (expected {}…, got {}…): the phone's certificate changed — re-pair with a new 6-digit code",
                &other[..12],
                &fp[..12]
            )
        );
    }

    #[test]
    fn check_advertised_fp_rules() {
        let fp = "a".repeat(64);
        let other = "b".repeat(64);
        assert!(check_advertised_fp("", &fp).is_ok());
        assert!(check_advertised_fp(&fp, "").is_ok());
        assert!(check_advertised_fp("bogus", &fp).is_ok());
        assert!(check_advertised_fp(&fp, &fp).is_ok());
        let err = check_advertised_fp(&fp, &other).unwrap_err();
        assert_eq!(
            err,
            format!(
                "tls: server advertised cert_sha256 {}… but presented {}…",
                &fp[..12],
                &other[..12]
            )
        );
    }
}
