//! WebSocket client over the pinned TLS stream (RFC 6455): HTTP Upgrade,
//! masked client frames, unmasked server frames, fragmentation, control
//! frames, read limits, and single-threaded polled I/O so the daemon ping
//! timer runs during reads.

use crate::cancel::Cancel;
use crate::crypto::{base64_encode, sha1};
use crate::sys;
use crate::tls::{self, ReadResult, TlsStream};
use std::time::{Duration, Instant};

const WS_GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
pub const HANDSHAKE_MAX_BYTES: usize = 64 * 1024;
const OP_CONT: u8 = 0x0;
const OP_TEXT: u8 = 0x1;
const OP_BINARY: u8 = 0x2;
const OP_CLOSE: u8 = 0x8;
const OP_PING: u8 = 0x9;
const OP_PONG: u8 = 0xA;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WsMessage {
    Text(Vec<u8>),
    Binary(Vec<u8>),
}

impl WsMessage {
    pub fn data(&self) -> &[u8] {
        match self {
            WsMessage::Text(v) | WsMessage::Binary(v) => v,
        }
    }
}

struct Fragment {
    opcode: u8,
    data: Vec<u8>,
}

pub struct WsConn {
    tls: TlsStream,
    inbuf: Vec<u8>,
    read_limit: usize,
    fragment: Option<Fragment>,
    closed: bool,
}

fn header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n").map(|i| i + 4)
}

fn expected_accept(key: &str) -> String {
    let mut input = Vec::from(key.as_bytes());
    input.extend_from_slice(WS_GUID.as_bytes());
    base64_encode(&sha1(&input))
}

fn verify_upgrade_response(head: &[u8], key: &str) -> Result<(), String> {
    let text = String::from_utf8_lossy(head);
    let mut lines = text.split("\r\n");
    let status = lines.next().unwrap_or("");
    if !status.starts_with("HTTP/1.1 101") {
        return Err("websocket: bad handshake".to_string());
    }
    let expected = expected_accept(key);
    let mut accept: Option<String> = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("sec-websocket-accept") {
                accept = Some(value.trim().to_string());
            }
        }
    }
    match accept {
        Some(got) if got == expected => Ok(()),
        _ => Err("websocket: bad handshake".to_string()),
    }
}

/// Dials `wss://<addr>/` with TLS pinning and the WebSocket Upgrade
/// handshake. Returns the connection and the observed leaf fingerprint.
pub fn dial_wss(addr: &str, expect_fp: &str, cancel: &Cancel) -> Result<(WsConn, String), String> {
    dial_wss_until(
        addr,
        expect_fp,
        cancel,
        Instant::now() + Duration::from_secs(10),
    )
}

pub fn dial_wss_with_timeout(
    addr: &str,
    expect_fp: &str,
    cancel: &Cancel,
    timeout: Duration,
) -> Result<(WsConn, String), String> {
    dial_wss_until(addr, expect_fp, cancel, Instant::now() + timeout)
}

/// Dials WSS with one absolute deadline shared by TCP connect, TLS handshake,
/// HTTP Upgrade write and Upgrade response read.
pub fn dial_wss_until(
    addr: &str,
    expect_fp: &str,
    cancel: &Cancel,
    deadline: Instant,
) -> Result<(WsConn, String), String> {
    let (mut tls, observed) = tls::dial_tls_until(addr, expect_fp, deadline, cancel)?;

    let mut key_bytes = [0u8; 16];
    sys::random_bytes(&mut key_bytes).map_err(|e| format!("websocket: generate key: {e}"))?;
    let key = base64_encode(&key_bytes);
    let request = format!(
        "GET / HTTP/1.1\r\nHost: {addr}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    tls.write_all_until(request.as_bytes(), deadline, cancel)
        .map_err(|e| format!("websocket: write upgrade: {e}"))?;

    // Read HTTP handshake response (max 64 KiB) within the shared deadline.
    let mut response = Vec::new();
    let leftover: Vec<u8>;
    loop {
        if let Some(end) = header_end(&response) {
            if end > HANDSHAKE_MAX_BYTES {
                return Err("websocket: handshake response too large".to_string());
            }
            let head = response[..end].to_vec();
            leftover = response[end..].to_vec();
            verify_upgrade_response(&head, &key)?;
            break;
        }
        if response.len() >= HANDSHAKE_MAX_BYTES {
            return Err("websocket: handshake response too large".to_string());
        }
        if cancel.is_cancelled() {
            return Err("context canceled".to_string());
        }
        let now = Instant::now();
        if now >= deadline {
            return Err("websocket: handshake timeout".to_string());
        }
        let mut tmp = [0u8; 4096];
        match tls.try_read(&mut tmp)? {
            ReadResult::Data(n) => {
                response.extend_from_slice(&tmp[..n]);
            }
            ReadResult::Eof => {
                return Err("websocket: bad handshake".to_string());
            }
            ReadResult::WantRead => {
                let slice = deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(100));
                let ready = tls
                    .poll_ready(false, slice)
                    .map_err(|e| format!("websocket: poll: {e}"))?;
                if !ready {
                    continue;
                }
            }
            ReadResult::WantWrite => {
                let slice = deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(100));
                let _ = tls
                    .poll_ready(true, slice)
                    .map_err(|e| format!("websocket: poll: {e}"))?;
            }
        }
    }

    Ok((
        WsConn {
            tls,
            inbuf: leftover,
            read_limit: HANDSHAKE_MAX_BYTES,
            fragment: None,
            closed: false,
        },
        observed,
    ))
}

impl WsConn {
    pub fn set_read_limit(&mut self, limit: usize) {
        self.read_limit = limit.max(125);
    }

    pub fn read_limit(&self) -> usize {
        self.read_limit
    }

    fn write_frame(
        &mut self,
        opcode: u8,
        payload: &[u8],
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<(), String> {
        let mut frame = Vec::with_capacity(payload.len() + 14);
        frame.push(0x80 | (opcode & 0x0f));
        let len = payload.len();
        if len <= 125 {
            frame.push(0x80 | len as u8);
        } else if len <= u16::MAX as usize {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        let mut mask = [0u8; 4];
        sys::random_bytes(&mut mask).map_err(|e| format!("websocket: generate mask: {e}"))?;
        frame.extend_from_slice(&mask);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask[i % 4]);
        }
        self.tls.write_all_timeout(&frame, timeout, cancel)
    }

    pub fn send_text(
        &mut self,
        text: &str,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<(), String> {
        self.write_frame(OP_TEXT, text.as_bytes(), timeout, cancel)
    }

    pub fn send_binary(
        &mut self,
        data: &[u8],
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<(), String> {
        self.write_frame(OP_BINARY, data, timeout, cancel)
    }

    pub fn close(&mut self) {
        if self.closed {
            return;
        }
        self.closed = true;
        let cancel = Cancel::new();
        let _ = self.write_frame(OP_CLOSE, &[], Duration::from_millis(200), &cancel);
        self.tls.close_notify();
    }

    /// Parses one complete message from `inbuf`, handling fragmentation and
    /// control frames (ping -> pong, pong ignored). Returns Ok(None) if more
    /// bytes are needed.
    fn parse_buffered(&mut self, cancel: &Cancel) -> Result<Option<WsMessage>, String> {
        loop {
            if self.inbuf.len() < 2 {
                return Ok(None);
            }
            let b0 = self.inbuf[0];
            let b1 = self.inbuf[1];
            let fin = (b0 & 0x80) != 0;
            let opcode = b0 & 0x0f;
            if b0 & 0x70 != 0 {
                return Err("websocket: invalid reserved bits".to_string());
            }
            let masked = (b1 & 0x80) != 0;
            let len7 = (b1 & 0x7f) as u64;
            let mut offset = 2usize;
            let payload_len = if len7 <= 125 {
                len7
            } else if len7 == 126 {
                if self.inbuf.len() < 4 {
                    return Ok(None);
                }
                let v = u16::from_be_bytes([self.inbuf[2], self.inbuf[3]]) as u64;
                offset = 4;
                v
            } else {
                if self.inbuf.len() < 10 {
                    return Ok(None);
                }
                let mut arr = [0u8; 8];
                arr.copy_from_slice(&self.inbuf[2..10]);
                offset = 10;
                u64::from_be_bytes(arr)
            };
            let mask_offset = offset;
            if masked {
                offset += 4;
            }
            let is_control = (opcode & 0x8) != 0;
            if is_control && (payload_len > 125 || !fin) {
                return Err("websocket: invalid control frame".to_string());
            }
            if opcode == OP_CLOSE || opcode == OP_PING || opcode == OP_PONG {
                if payload_len > self.read_limit as u64 {
                    return Err("websocket: read limit exceeded".to_string());
                }
            } else {
                let current = self.fragment.as_ref().map(|f| f.data.len()).unwrap_or(0);
                let total = current as u64 + payload_len;
                if total > self.read_limit as u64 {
                    return Err("websocket: read limit exceeded".to_string());
                }
                if opcode == OP_TEXT || opcode == OP_BINARY {
                    if self.fragment.is_some() {
                        return Err("websocket: unexpected data frame".to_string());
                    }
                } else if opcode == OP_CONT {
                    if self.fragment.is_none() {
                        return Err("websocket: unexpected continuation frame".to_string());
                    }
                } else {
                    return Err("websocket: unknown opcode".to_string());
                }
            }
            let total_len = offset
                .checked_add(payload_len as usize)
                .ok_or_else(|| "websocket: frame too large".to_string())?;
            if self.inbuf.len() < total_len {
                // Do not let a declared-but-incomplete frame force unbounded
                // buffering beyond the limit plus one TLS record.
                if self.inbuf.len() > self.read_limit + 65536 {
                    return Err("websocket: read limit exceeded".to_string());
                }
                return Ok(None);
            }
            let mut payload = self.inbuf[offset..total_len].to_vec();
            if masked {
                let mut mask = [0u8; 4];
                mask.copy_from_slice(&self.inbuf[mask_offset..mask_offset + 4]);
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= mask[i % 4];
                }
            }
            self.inbuf.drain(..total_len);

            match opcode {
                OP_CLOSE => {
                    self.closed = true;
                    let _ = self.write_frame(
                        OP_CLOSE,
                        &payload[..payload.len().min(125)],
                        Duration::from_millis(500),
                        cancel,
                    );
                    return Err("websocket: close frame".to_string());
                }
                OP_PING => {
                    self.write_frame(OP_PONG, &payload, Duration::from_secs(2), cancel)?;
                    continue;
                }
                OP_PONG => continue,
                OP_TEXT | OP_BINARY => {
                    if fin {
                        return Ok(Some(if opcode == OP_TEXT {
                            WsMessage::Text(payload)
                        } else {
                            WsMessage::Binary(payload)
                        }));
                    }
                    self.fragment = Some(Fragment {
                        opcode,
                        data: payload,
                    });
                    continue;
                }
                OP_CONT => {
                    let frag = self
                        .fragment
                        .as_mut()
                        .ok_or_else(|| "websocket: unexpected continuation frame".to_string())?;
                    frag.data.extend_from_slice(&payload);
                    if fin {
                        let frag = self.fragment.take().unwrap();
                        return Ok(Some(if frag.opcode == OP_TEXT {
                            WsMessage::Text(frag.data)
                        } else {
                            WsMessage::Binary(frag.data)
                        }));
                    }
                    continue;
                }
                _ => return Err("websocket: unknown opcode".to_string()),
            }
        }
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
            if self
                .tls
                .poll_ready(want_write, slice)
                .map_err(|e| format!("poll: {e}"))?
            {
                return Ok(true);
            }
        }
    }

    /// Polls for the next complete data message until `wait` elapses.
    /// Returns Ok(None) on timeout. Control frames are handled internally;
    /// a close frame returns an error like gorilla's ReadMessage.
    pub fn poll(&mut self, wait: Duration, cancel: &Cancel) -> Result<Option<WsMessage>, String> {
        let deadline = Instant::now() + wait;
        loop {
            if cancel.is_cancelled() {
                return Err("context canceled".to_string());
            }
            if let Some(msg) = self.parse_buffered(cancel)? {
                return Ok(Some(msg));
            }
            let mut tmp = [0u8; 4096];
            match self.tls.try_read(&mut tmp)? {
                ReadResult::Data(n) => {
                    self.inbuf.extend_from_slice(&tmp[..n]);
                    if self.inbuf.len() > self.read_limit + 65536 {
                        return Err("websocket: read limit exceeded".to_string());
                    }
                    continue;
                }
                ReadResult::Eof => {
                    return Err("websocket: connection closed".to_string());
                }
                ReadResult::WantWrite => {
                    if !self.wait_ready(true, deadline, cancel)? {
                        return Ok(None);
                    }
                }
                ReadResult::WantRead => {
                    if !self.wait_ready(false, deadline, cancel)? {
                        return Ok(None);
                    }
                }
            }
        }
    }
}

impl Drop for WsConn {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc6455_accept_value() {
        assert_eq!(
            expected_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[test]
    fn upgrade_response_validation() {
        let resp =
            b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n";
        assert!(verify_upgrade_response(resp, "dGhlIHNhbXBsZSBub25jZQ==").is_ok());
        assert!(verify_upgrade_response(b"HTTP/1.1 200 OK\r\n\r\n", "x").is_err());
        assert!(verify_upgrade_response(
            b"HTTP/1.1 101 Switching Protocols\r\nSec-WebSocket-Accept: wrong\r\n\r\n",
            "x"
        )
        .is_err());
    }

    #[test]
    fn header_end_finds_terminator() {
        assert_eq!(header_end(b"HTTP/1.1 101\r\n\r\nrest"), Some(16));
        assert_eq!(header_end(b"HTTP/1.1 101\r\n"), None);
    }
}
