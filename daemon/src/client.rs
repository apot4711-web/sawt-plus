//! Minimal std-only HTTP/1.1 JSON client matching the local API.
//! Supports timeouts, the local API Bearer token, error decoding, and the
//! daemon endpoints used by the CLI.

use crate::config::{self, Config, DeviceEntry};
use crate::daemon::{LogEntry, Status};
use crate::discovery::Device as DiscoveryDevice;
use crate::json::J;
use std::fmt;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct ClientError {
    pub status: Option<u16>,
    pub message: String,
}

impl ClientError {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            status: None,
            message: message.into(),
        }
    }

    pub fn http(status: u16, message: String) -> Self {
        Self {
            status: Some(status),
            message,
        }
    }
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.message.is_empty() {
            return write!(f, "{}", self.message);
        }
        match self.status {
            Some(status) => write!(f, "daemon returned HTTP {status}"),
            None => write!(f, "daemon request failed"),
        }
    }
}

impl std::error::Error for ClientError {}

#[derive(Clone, Debug)]
pub struct Client {
    addr: String,
    token: String,
    timeout: Duration,
}

impl Client {
    pub fn new(addr: &str, token: &str) -> Self {
        let mut addr = addr.to_string();
        for prefix in ["http://", "https://"] {
            if let Some(rest) = addr.strip_prefix(prefix) {
                addr = rest.to_string();
            }
        }
        if let Some(rest) = addr.strip_suffix('/') {
            addr = rest.to_string();
        }
        Self {
            addr,
            token: token.to_string(),
            timeout: Duration::from_secs(60),
        }
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    fn build_request(&self, method: &str, path: &str, body: Option<&str>) -> Vec<u8> {
        let mut out = String::new();
        out.push_str(&format!("{method} {path} HTTP/1.1\r\n"));
        out.push_str(&format!("Host: {}\r\n", self.addr));
        if !self.token.is_empty() {
            out.push_str(&format!("Authorization: Bearer {}\r\n", self.token));
        }
        if let Some(body) = body {
            out.push_str("Content-Type: application/json\r\n");
            out.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        out.push_str("Connection: close\r\n\r\n");
        if let Some(body) = body {
            out.push_str(body);
        }
        out.into_bytes()
    }

    fn connect_until(&self, deadline: Instant) -> Result<TcpStream, ClientError> {
        let err_msg =
            |e: String| ClientError::new(format!("cannot reach daemon at {}: {e}", self.addr));
        let addrs: Vec<SocketAddr> = self
            .addr
            .to_socket_addrs()
            .map_err(|e| err_msg(e.to_string()))?
            .collect();
        if addrs.is_empty() {
            return Err(err_msg("no addresses found".to_string()));
        }
        let mut last_err = String::new();
        for addr in addrs {
            let now = Instant::now();
            if now >= deadline {
                return Err(err_msg("i/o timeout".to_string()));
            }
            let timeout = deadline.saturating_duration_since(now);
            match TcpStream::connect_timeout(&addr, timeout) {
                Ok(stream) => return Ok(stream),
                Err(e) => last_err = e.to_string(),
            }
        }
        Err(err_msg(last_err))
    }

    fn raw_request(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
        timeout: Duration,
    ) -> Result<(u16, Vec<u8>), ClientError> {
        let deadline = Instant::now() + timeout;
        let mut stream = self.connect_until(deadline)?;
        let req = self.build_request(method, path, body);
        {
            let now = Instant::now();
            if now >= deadline {
                return Err(ClientError::new(format!(
                    "cannot reach daemon at {}: i/o timeout",
                    self.addr
                )));
            }
            let _ = stream.set_write_timeout(Some(deadline.saturating_duration_since(now)));
            if let Err(e) = stream.write_all(&req) {
                return Err(ClientError::new(format!(
                    "cannot reach daemon at {}: {e}",
                    self.addr
                )));
            }
        }

        let mut buf: Vec<u8> = Vec::new();
        let mut tmp = [0u8; 8192];
        let mut header_end: Option<usize> = None;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err(ClientError::new(format!(
                    "cannot reach daemon at {}: i/o timeout",
                    self.addr
                )));
            }
            let _ = stream.set_read_timeout(Some(deadline.saturating_duration_since(now)));
            match stream.read(&mut tmp) {
                Ok(0) => {
                    if header_end.is_none() {
                        return Err(ClientError::new(format!(
                            "cannot reach daemon at {}: EOF",
                            self.addr
                        )));
                    }
                    break;
                }
                Ok(n) => {
                    buf.extend_from_slice(&tmp[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                        } else if buf.len() > 64 * 1024 {
                            return Err(ClientError::new(format!(
                                "cannot reach daemon at {}: response header too large",
                                self.addr
                            )));
                        }
                    }
                    if let Some(end) = header_end {
                        if let Some((content_len, chunked)) = parse_length(&buf[..end]) {
                            if !chunked {
                                if let Some(len) = content_len {
                                    if buf.len() >= end + len {
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if buf.len() >= 8 * 1024 * 1024 + 64 * 1024 {
                        break;
                    }
                }
                Err(e)
                    if e.kind() == io::ErrorKind::WouldBlock
                        || e.kind() == io::ErrorKind::TimedOut =>
                {
                    return Err(ClientError::new(format!(
                        "cannot reach daemon at {}: {e}",
                        self.addr
                    )));
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    return Err(ClientError::new(format!(
                        "cannot reach daemon at {}: {e}",
                        self.addr
                    )));
                }
            }
        }
        let end = header_end.ok_or_else(|| {
            ClientError::new(format!(
                "cannot reach daemon at {}: malformed HTTP response",
                self.addr
            ))
        })?;
        let head = String::from_utf8_lossy(&buf[..end]).to_string();
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or("");
        let mut parts = status_line.split_whitespace();
        let _version = parts.next();
        let status: u16 = parts.next().and_then(|s| s.parse().ok()).ok_or_else(|| {
            ClientError::new(format!(
                "cannot reach daemon at {}: malformed HTTP status",
                self.addr
            ))
        })?;
        let mut chunked = false;
        let mut content_len: Option<usize> = None;
        for line in lines {
            if line.is_empty() {
                break;
            }
            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim().to_ascii_lowercase();
                let value = value.trim();
                if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked") {
                    chunked = true;
                } else if name == "content-length" {
                    content_len = value.parse::<usize>().ok();
                }
            }
        }
        let mut body = buf[end..].to_vec();
        if chunked {
            body = decode_chunked(&body).unwrap_or_default();
        } else if let Some(len) = content_len {
            body.truncate(len.min(8 * 1024 * 1024));
        } else {
            body.truncate(8 * 1024 * 1024);
        }
        Ok((status, body))
    }

    fn do_json(
        &self,
        method: &str,
        path: &str,
        body: Option<&str>,
    ) -> Result<Vec<u8>, ClientError> {
        let (status, data) = self.raw_request(method, path, body, self.timeout)?;
        if !(200..300).contains(&status) {
            let mut message = String::new();
            if let Ok(v) = crate::json::parse(&String::from_utf8_lossy(&data)) {
                if let Some(err) = v.get("error").and_then(|e| e.as_str()) {
                    message = err.to_string();
                }
            }
            return Err(ClientError::http(status, message));
        }
        Ok(data)
    }

    pub fn alive(&self) -> bool {
        match self.raw_request("GET", "/api/status", None, Duration::from_millis(700)) {
            Ok((status, _)) => status == 200,
            Err(_) => false,
        }
    }

    pub fn status(&self) -> Result<Status, ClientError> {
        let data = self.do_json("GET", "/api/status", None)?;
        if data.is_empty() {
            return Ok(Status {
                state: crate::daemon::State::Idle,
                device: String::new(),
                device_id: String::new(),
                address: String::new(),
                transport: String::new(),
                source: String::new(),
                rate: 0,
                channels: 0,
                frame_ms: 0,
                clients: 0,
                rtt_ms: 0,
                frames: 0,
                bytes: 0,
                dropped: 0,
                gain: 0.0,
                mute: false,
                since: std::time::UNIX_EPOCH,
                last_frame_at: None,
                active: false,
                error: String::new(),
                queue_depth: 0,
                queue_max_depth: 0,
                queue_capacity: 0,
                queue_dropped: 0,
                queue_oldest_at: None,
                queue_newest_at: None,
                queue_oldest_age_ms: None,
                queue_newest_age_ms: None,
                audio_engine: None,
            });
        }
        let text = String::from_utf8_lossy(&data);
        Status::from_json_str(&text).map_err(ClientError::new)
    }

    pub fn logs(&self) -> Result<Vec<LogEntry>, ClientError> {
        let data = self.do_json("GET", "/api/logs", None)?;
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let value =
            crate::json::parse(&String::from_utf8_lossy(&data)).map_err(ClientError::new)?;
        let crate::json::Value::Array(items) = value else {
            return Err(ClientError::new("logs response is not a JSON array"));
        };
        let mut logs = Vec::new();
        for item in items {
            logs.push(LogEntry::from_json_value(&item).map_err(ClientError::new)?);
        }
        Ok(logs)
    }

    pub fn devices(&self, timeout: Option<Duration>) -> Result<Vec<DiscoveryDevice>, ClientError> {
        let mut path = "/api/devices".to_string();
        if let Some(t) = timeout {
            if !t.is_zero() {
                path.push_str("?timeout=");
                path.push_str(&crate::timefmt::format_go_duration(t));
            }
        }
        let data = self.do_json("GET", &path, None)?;
        if data.is_empty() {
            return Ok(Vec::new());
        }
        let value =
            crate::json::parse(&String::from_utf8_lossy(&data)).map_err(ClientError::new)?;
        let mut devices = Vec::new();
        if let Some(crate::json::Value::Array(items)) = value.get("devices") {
            for item in items {
                devices.push(DiscoveryDevice::from_json_value(item).map_err(ClientError::new)?);
            }
        }
        if let Some(err) = value.get("error").and_then(|e| e.as_str()) {
            if !err.is_empty() {
                return Err(ClientError::new(err.to_string()));
            }
        }
        Ok(devices)
    }

    pub fn connect(&self, target: &str) -> Result<(), ClientError> {
        let body = J::Obj(vec![("target".to_string(), J::str(target))]).compact();
        self.do_json("POST", "/api/connect", Some(&body))
            .map(|_| ())
    }

    pub fn disconnect(&self) -> Result<(), ClientError> {
        self.do_json("POST", "/api/disconnect", Some("{}"))
            .map(|_| ())
    }

    pub fn pair(&self, target: &str, code: &str) -> Result<DeviceEntry, ClientError> {
        // Go marshals map[string]string sorted lexicographically: code, target.
        let body = J::Obj(vec![
            ("code".to_string(), J::str(code)),
            ("target".to_string(), J::str(target)),
        ])
        .compact();
        let data = self.do_json("POST", "/api/pair", Some(&body))?;
        if data.is_empty() {
            return Ok(DeviceEntry::default());
        }
        DeviceEntry::from_json_str(&String::from_utf8_lossy(&data)).map_err(ClientError::new)
    }

    pub fn unpair(&self, target: &str) -> Result<(), ClientError> {
        let body = J::Obj(vec![("target".to_string(), J::str(target))]).compact();
        self.do_json("POST", "/api/unpair", Some(&body)).map(|_| ())
    }

    pub fn gain(&self, gain: f64) -> Result<(), ClientError> {
        let body = J::Obj(vec![("gain".to_string(), J::Float(gain))]).compact();
        self.do_json("POST", "/api/gain", Some(&body)).map(|_| ())
    }

    pub fn mute(&self, mute: bool) -> Result<(), ClientError> {
        let body = J::Obj(vec![("mute".to_string(), J::Bool(mute))]).compact();
        self.do_json("POST", "/api/mute", Some(&body)).map(|_| ())
    }

    pub fn shutdown(&self) -> Result<(), ClientError> {
        self.do_json("POST", "/api/shutdown", Some("{}"))
            .map(|_| ())
    }

    pub fn config(&self) -> Result<Config, ClientError> {
        let data = self.do_json("GET", "/api/config", None)?;
        if data.is_empty() {
            return Ok(Config {
                audio: config::AudioConfig::default(),
                daemon: config::DaemonConfig::default(),
                ui: config::UiConfig::default(),
                devices: Vec::new(),
            });
        }
        config::config_from_json(&String::from_utf8_lossy(&data)).map_err(ClientError::new)
    }

    pub fn set_config(&self, cfg: &Config) -> Result<Config, ClientError> {
        let body = config::config_to_json(cfg, false);
        let data = self.do_json("PUT", "/api/config", Some(&body))?;
        if data.is_empty() {
            return Ok(cfg.clone());
        }
        config::config_from_json(&String::from_utf8_lossy(&data)).map_err(ClientError::new)
    }
}

fn parse_length(head: &[u8]) -> Option<(Option<usize>, bool)> {
    let text = String::from_utf8_lossy(head);
    let mut len = None;
    let mut chunked = false;
    for line in text.split("\r\n") {
        if let Some((name, value)) = line.split_once(':') {
            let name = name.trim().to_ascii_lowercase();
            if name == "content-length" {
                len = value.trim().parse::<usize>().ok();
            } else if name == "transfer-encoding" && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }
    Some((len, chunked))
}

fn decode_chunked(mut data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let line_end = data.windows(2).position(|w| w == b"\r\n")?;
        let size_line = String::from_utf8_lossy(&data[..line_end]);
        let size = usize::from_str_radix(size_line.split(';').next()?.trim(), 16).ok()?;
        data = &data[line_end + 2..];
        if size == 0 {
            return Some(out);
        }
        if data.len() < size + 2 {
            return None;
        }
        out.extend_from_slice(&data[..size]);
        if &data[size..size + 2] != b"\r\n" {
            return None;
        }
        data = &data[size + 2..];
    }
}
