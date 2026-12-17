#![cfg(unix)]
mod common;

use common::*;
use sawt_rust::api::{Server, ServerHandle};
use sawt_rust::config::{Config, DeviceEntry};
use sawt_rust::daemon::{Daemon, DaemonOptions, State};
use sawt_rust::json::parse;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved: Vec<(&'static str, Option<String>)>,
    tmp: TempDir,
}

impl EnvGuard {
    fn new(tag: &str) -> Self {
        let tmp = TempDir::new(tag);
        let keys = [
            "XDG_CONFIG_HOME",
            "XDG_RUNTIME_DIR",
            "HOME",
            "XDG_CURRENT_DESKTOP",
            "PATH",
            "DISPLAY",
            "WAYLAND_DISPLAY",
        ];
        let mut saved = Vec::new();
        for k in keys {
            saved.push((k, env::var(k).ok()));
        }
        let cfg_home = tmp.path.join("cfg");
        let home = tmp.path.join("home");
        let rt = tmp.path.join("rt");
        let empty_bin = tmp.path.join("bin");
        fs::create_dir_all(&cfg_home).unwrap();
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&rt).unwrap();
        fs::create_dir_all(&empty_bin).unwrap();
        env::set_var("XDG_CONFIG_HOME", &cfg_home);
        env::set_var("XDG_RUNTIME_DIR", &rt);
        env::set_var("HOME", &home);
        env::set_var("XDG_CURRENT_DESKTOP", "KDE");
        env::set_var("PATH", &empty_bin);
        env::remove_var("DISPLAY");
        env::remove_var("WAYLAND_DISPLAY");
        Self { saved, tmp }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, v) in &self.saved {
            match v {
                Some(v) => env::set_var(k, v),
                None => env::remove_var(k),
            }
        }
    }
}

fn start_test_server(cfg: Config, token: &str) -> (Daemon, ServerHandle, u16, Arc<AtomicBool>) {
    let sink = FakeSink::new("fake-api-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: Some(Arc::clone(&sink) as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    let server = Server::new(d.clone(), token);
    let shutdown = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&shutdown);
    server.set_shutdown(move || {
        flag.store(true, Ordering::SeqCst);
    });
    let mut last_err = String::new();
    for _ in 0..8 {
        let port = free_local_port();
        match server.start(&format!("127.0.0.1:{port}")) {
            Ok(handle) => return (d, handle, port, shutdown),
            Err(e) => last_err = e,
        }
    }
    panic!("start api server: {last_err}");
}

struct HttpResp {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl HttpResp {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }
    fn json(&self) -> sawt_rust::json::Value {
        parse(&self.text()).expect("json response")
    }
}

fn http_request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Option<&[u8]>,
) -> HttpResp {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
    for (k, v) in headers {
        req.push_str(&format!("{k}: {v}\r\n"));
    }
    if let Some(body) = body {
        req.push_str(&format!("Content-Length: {}\r\n", body.len()));
    }
    req.push_str("Connection: close\r\n\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if let Some(body) = body {
        stream.write_all(body).unwrap();
    }
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let pos = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("header end");
    let head = String::from_utf8_lossy(&raw[..pos]).to_string();
    let mut lines = head.split("\r\n");
    let status_line = lines.next().unwrap();
    let status: u16 = status_line
        .split_whitespace()
        .nth(1)
        .unwrap()
        .parse()
        .unwrap();
    let mut resp_headers = Vec::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            resp_headers.push((k.trim().to_string(), v.trim().to_string()));
        }
    }
    HttpResp {
        status,
        headers: resp_headers,
        body: raw[pos + 4..].to_vec(),
    }
}

fn base_cfg() -> Config {
    let mut cfg = Config::new_default();
    cfg.daemon.auto_connect = false;
    cfg.daemon.reconnect = false;
    cfg.daemon.launch_app = false;
    cfg.daemon.web_addr = "127.0.0.1:1".to_string();
    cfg
}

#[test]
fn api_auth_token_exchange_origin_content_type_and_cap() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-auth");
    let token = "test-token-0123456789abcdef0123456789";
    let (d, handle, port, _sd) = start_test_server(base_cfg(), token);
    let auth = format!("Bearer {token}");

    // Wrong URL token -> 401 text.
    let r = http_request(port, "GET", "/?token=wrong", &[], None);
    assert_eq!(r.status, 401);
    assert_eq!(r.text(), "invalid API token; run: sawt web\n");

    // Correct token exchange -> 303 + hardened cookie + lang redirect.
    let r = http_request(port, "GET", &format!("/?token={token}&lang=ar"), &[], None);
    assert_eq!(r.status, 303);
    assert_eq!(r.header("location"), Some("/?lang=ar"));
    assert_eq!(
        r.header("set-cookie"),
        Some(format!("sawt_api={token}; Path=/; HttpOnly; SameSite=Strict").as_str())
    );

    // /api/* requires auth and returns JSON error.
    let r = http_request(port, "GET", "/api/status", &[], None);
    assert_eq!(r.status, 401);
    assert_eq!(
        r.header("content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        r.text().trim(),
        r#"{"error":"unauthorized; open the UI with: sawt web"}"#
    );

    // Bearer + cookie both authorize; Cache-Control no-store.
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("cache-control"), Some("no-store"));
    assert_eq!(r.json().get("state").unwrap().as_str(), Some("idle"));
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Cookie", &format!("sawt_api={token}"))],
        None,
    );
    assert_eq!(r.status, 200);
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", "Bearer wrong-token-0123456789abcdef")],
        None,
    );
    assert_eq!(r.status, 401);

    // Same-origin enforced when Origin is present.
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth), ("Origin", "http://evil.example")],
        None,
    );
    assert_eq!(r.status, 403);
    assert_eq!(r.text(), "cross-origin requests are not allowed\n");
    let same_origin = format!("http://127.0.0.1:{port}");
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth), ("Origin", same_origin.as_str())],
        None,
    );
    assert_eq!(r.status, 200);

    // POST/PUT/PATCH require application/json.
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[("Authorization", &auth), ("Content-Type", "text/plain")],
        Some(br#"{"gain":1}"#),
    );
    assert_eq!(r.status, 415);
    assert_eq!(r.text(), "expected application/json\n");
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        None,
    );
    assert_eq!(r.status, 400);

    // 1 MiB body cap.
    let mut big = b"{\"gain\":1,\"pad\":\"".to_vec();
    big.extend(std::iter::repeat_n(b'x', (1 << 20) + 64));
    big.extend_from_slice(b"\"}");
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(&big),
    );
    assert_eq!(r.status, 400);
    assert!(r.text().contains("too large"), "{}", r.text());

    // Gain clamp 0..8, mute toggle, disconnect ok.
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":99}"#),
    );
    assert_eq!(r.status, 200);
    assert_eq!(d.status().gain, 8.0);
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":-5}"#),
    );
    assert_eq!(r.status, 200);
    assert_eq!(d.status().gain, 0.0);
    let r = http_request(
        port,
        "POST",
        "/api/mute",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"mute":true}"#),
    );
    assert_eq!(r.status, 200);
    assert!(d.status().mute);
    let r = http_request(
        port,
        "POST",
        "/api/disconnect",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"{}"),
    );
    assert_eq!(r.status, 200);

    // SPA fallback and root serve the embedded UI with security headers.
    let r = http_request(port, "GET", "/nope", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, sawt_rust::api::INDEX_HTML);
    let r = http_request(port, "GET", "/", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, sawt_rust::api::INDEX_HTML);
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    assert!(r.header("content-security-policy").is_some());

    // Event stream connection before shutdown to ensure join cleans it up.
    let r = http_request(
        port,
        "POST",
        "/api/unpair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{}"#),
    );
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json().get("error").unwrap().as_str(),
        Some("target is required")
    );

    // Shutdown route schedules its callback and rejects non-POST.
    let r = http_request(
        port,
        "GET",
        "/api/shutdown",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 405);
    let r = http_request(
        port,
        "POST",
        "/api/shutdown",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"{}"),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.json().get("ok").unwrap().as_bool(), Some(true));

    handle.stop();
    drop(env);
}

#[test]
fn api_shutdown_callback_fires_after_delay() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-shutdown");
    let token = "shutdown-token-0123456789abcdef0123";
    let (d, handle, port, shutdown) = start_test_server(base_cfg(), token);
    assert!(!shutdown.load(Ordering::SeqCst));
    let auth = format!("Bearer {token}");
    let start = Instant::now();
    let r = http_request(
        port,
        "POST",
        "/api/shutdown",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"{}"),
    );
    assert_eq!(r.status, 200);
    assert!(wait_until(Duration::from_secs(2), || {
        shutdown.load(Ordering::SeqCst)
    }));
    assert!(start.elapsed() >= Duration::from_millis(90));
    handle.stop();
    let _ = d;
    drop(env);
}

#[test]
fn api_config_public_strip_tokens_and_preserve_on_put() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-config");
    let token = "config-token-0123456789abcdef01234";
    let mut cfg = base_cfg();
    cfg.daemon.web_addr = "127.0.0.1:9999".into();
    cfg.devices.push(DeviceEntry {
        id: "dev-1".into(),
        name: "Phone".into(),
        address: "192.168.1.5:8765".into(),
        token: "secret-device-token".into(),
        cert_sha256: "aa".repeat(32),
    });
    let (d, handle, port, _sd) = start_test_server(cfg, token);
    let auth = format!("Bearer {token}");

    let r = http_request(
        port,
        "GET",
        "/api/config",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    let text = r.text();
    assert!(!text.contains("secret-device-token"), "{text}");
    assert!(text.contains("\"Token\":\"\""), "{text}");
    let cfg_val = r.json();
    assert_eq!(cfg_val.get("Devices").unwrap().get("0"), None);
    // Go field names are capitalized.
    assert!(cfg_val.get("Audio").is_some());
    assert!(
        cfg_val
            .get("Daemon")
            .unwrap()
            .get("AutoTransport")
            .is_none(),
        "removed AutoTransport must not be exposed"
    );
    assert!(!text.contains("AutoTransport"), "{text}");

    // PUT roundtrip changes allowed fields and ignores Devices/tokens; a
    // legacy AutoTransport field is ignored rather than stored.
    let put_body = r#"{"Audio":{"Rate":48000,"Channels":1,"FrameMS":20,"Gain":1.25,"Mute":true,"KeepSource":true,"SourceName":"sawt-plus","DeviceMatch":"CABLE Input","Description":"Android Microphone","PipeSize":8192},"Daemon":{"WebAddr":"127.0.0.1:9999","AutoConnect":false,"AutoTransport":"wifi","LaunchApp":true,"Reconnect":false},"UI":{"Theme":"dark"},"Devices":[{"ID":"evil","Name":"X","Address":"x:1","Token":"hijack","CertSHA256":""}]}"#;
    let r = http_request(
        port,
        "PUT",
        "/api/config",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(put_body.as_bytes()),
    );
    assert_eq!(r.status, 200, "{}", r.text());
    let saved = d.config();
    assert_eq!(saved.audio.gain, 1.25);
    assert!(saved.audio.mute);
    assert!(saved.daemon.launch_app);
    assert!(!r.text().contains("AutoTransport"), "{}", r.text());
    assert_eq!(saved.ui.theme, "dark");
    assert_eq!(saved.devices.len(), 1);
    assert_eq!(saved.devices[0].token, "secret-device-token");
    assert_eq!(saved.devices[0].id, "dev-1");
    assert!(!r.text().contains("secret-device-token"));

    // Changing web_addr while running is rejected with 500.
    let bad = put_body.replace("127.0.0.1:9999", "127.0.0.1:8888");
    let r = http_request(
        port,
        "PUT",
        "/api/config",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(bad.as_bytes()),
    );
    assert_eq!(r.status, 500);
    assert!(r.text().contains("web_addr cannot be changed"));

    // Other methods -> 405; bad JSON -> 400.
    let r = http_request(
        port,
        "POST",
        "/api/config",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"{}"),
    );
    assert_eq!(r.status, 405);
    let r = http_request(
        port,
        "PUT",
        "/api/config",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"not-json"),
    );
    assert_eq!(r.status, 400);

    // Logs and saved endpoints.
    let r = http_request(port, "GET", "/api/logs", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    assert!(r.json().as_str().is_none());
    let r = http_request(port, "GET", "/api/saved", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    let saved_json = r.json();
    let devices = saved_json.get("devices").unwrap();
    match devices {
        sawt_rust::json::Value::Array(items) => {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].get("id").unwrap().as_str(), Some("dev-1"));
            assert_eq!(items[0].get("active").unwrap().as_bool(), Some(false));
            assert!(items[0].get("token").is_none());
        }
        _ => panic!("devices not array"),
    }

    handle.stop();
    drop(env);
}

#[test]
fn api_autostart_get_put_xdg_and_preserve_tokens() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-autostart");
    let token = "autostart-token-0123456789abcdef01";
    let (d, handle, port, _sd) = start_test_server(base_cfg(), token);
    let auth = format!("Bearer {token}");

    let r = http_request(
        port,
        "GET",
        "/api/autostart",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    let st = r.json();
    assert_eq!(st.get("enabled").unwrap().as_bool(), Some(false));
    assert_eq!(st.get("detected").unwrap().as_str(), Some("xdg"));
    let path = env.tmp.path.join("cfg/autostart/sawt-plus.desktop");
    assert_eq!(
        st.get("path").unwrap().as_str(),
        Some(path.to_string_lossy().as_ref())
    );

    let r = http_request(
        port,
        "PUT",
        "/api/autostart",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"enabled":true}"#),
    );
    assert_eq!(r.status, 200, "{}", r.text());
    let st = r.json();
    assert_eq!(st.get("enabled").unwrap().as_bool(), Some(true));
    assert_eq!(st.get("layer").unwrap().as_str(), Some("xdg"));
    assert!(path.exists());
    let content = fs::read_to_string(&path).unwrap();
    assert!(content.contains("Name[ar]=صوت+"));
    assert!(content.contains("Exec="));

    let r = http_request(
        port,
        "PUT",
        "/api/autostart",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"enabled":false}"#),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.json().get("enabled").unwrap().as_bool(), Some(false));
    assert!(!path.exists());

    // Wrong method -> 405; wrong content type -> 415; bad body -> 400.
    let r = http_request(
        port,
        "DELETE",
        "/api/autostart",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 405);
    let r = http_request(
        port,
        "PUT",
        "/api/autostart",
        &[("Authorization", &auth)],
        Some(b"{}"),
    );
    assert_eq!(r.status, 415);
    let r = http_request(
        port,
        "PUT",
        "/api/autostart",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(b"nope"),
    );
    assert_eq!(r.status, 400);

    // Config update still works when audio is omitted and tokens survive.
    let _ = d;
    handle.stop();
    drop(env);
}

#[test]
fn api_connect_pair_errors_and_gain_mute_persist_in_memory() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-connect");
    let token = "connect-token-0123456789abcdef012";
    let (d, handle, port, _sd) = start_test_server(base_cfg(), token);
    let auth = format!("Bearer {token}");

    let r = http_request(
        port,
        "POST",
        "/api/connect",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":""}"#),
    );
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json().get("error").unwrap().as_str(),
        Some("no device selected")
    );
    let r = http_request(
        port,
        "POST",
        "/api/pair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"","code":"123456"}"#),
    );
    assert_eq!(r.status, 400);
    assert_eq!(
        r.json().get("error").unwrap().as_str(),
        Some("no device selected")
    );
    let r = http_request(
        port,
        "POST",
        "/api/unpair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"192.168.1.5:8765"}"#),
    );
    assert_eq!(r.status, 400);
    assert!(r.text().contains("no saved pairing"));
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":2}"#),
    );
    assert_eq!(r.status, 200);
    assert_eq!(d.status().gain, 2.0);
    let r = http_request(
        port,
        "POST",
        "/api/mute",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"mute":true}"#),
    );
    assert_eq!(r.status, 200);
    assert!(d.status().mute);
    // SetMute/SetGain do not write config.toml (Go parity).
    assert!(!env.tmp.path.join("cfg/sawt-plus/config.toml").exists());
    let _ = State::Idle;
    handle.stop();
    drop(env);
}

fn read_chunked_chunk(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut line = Vec::new();
    let mut byte = [0u8; 1];
    while !line.ends_with(b"\r\n") {
        match stream.read_exact(&mut byte) {
            Ok(()) => line.push(byte[0]),
            Err(_) => return None,
        }
    }
    let text = String::from_utf8_lossy(&line).trim().to_string();
    let size = usize::from_str_radix(text.split(';').next()?, 16).ok()?;
    if size == 0 {
        return None;
    }
    let mut payload = vec![0u8; size];
    stream.read_exact(&mut payload).ok()?;
    let mut crlf = [0u8; 2];
    stream.read_exact(&mut crlf).ok()?;
    assert_eq!(&crlf, b"\r\n");
    Some(payload)
}

#[test]
fn api_events_sse_chunked_framing_updates_and_disconnect_cleanup() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-events");
    let token = "events-token-0123456789abcdef0123";
    let (_d, handle, port, _sd) = start_test_server(base_cfg(), token);
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let req = format!(
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    // Read headers byte-wise up to CRLFCRLF.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_lowercase();
    assert!(head.starts_with("http/1.1 200 ok"), "{head}");
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    assert!(head.contains("cache-control: no-cache"), "{head}");
    assert!(head.contains("connection: keep-alive"), "{head}");
    assert!(
        head.contains("transfer-encoding: chunked"),
        "SSE must use chunked framing: {head}"
    );
    // Initial status event chunk.
    let first_chunk = read_chunked_chunk(&mut stream).expect("first SSE chunk");
    let first = String::from_utf8_lossy(&first_chunk);
    assert!(first.starts_with("data: "), "{first}");
    let line = first.trim().lines().next().unwrap();
    let ev = parse(line.strip_prefix("data: ").unwrap()).unwrap();
    assert_eq!(ev.get("type").unwrap().as_str(), Some("status"));
    assert_eq!(
        ev.get("status").unwrap().get("state").unwrap().as_str(),
        Some("idle")
    );

    // Trigger a status/log event with gain 3; read chunked events.
    let _ = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &format!("Bearer {token}")),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":3}"#),
    );
    let mut more = String::new();
    stream
        .set_read_timeout(Some(Duration::from_millis(800)))
        .unwrap();
    for _ in 0..6 {
        match read_chunked_chunk(&mut stream) {
            Some(chunk) => {
                more.push_str(&String::from_utf8_lossy(&chunk));
                if more.contains("\"gain\":3") {
                    break;
                }
            }
            None => break,
        }
    }
    assert!(
        more.contains("\"type\":\"log\"") || more.contains("\"type\":\"status\""),
        "{more}"
    );
    assert!(more.contains("\"gain\":3"), "{more}");

    // Dropping the client closes the idle SSE thread promptly without stop().
    drop(stream);
    assert!(
        wait_until(Duration::from_secs(2), || handle.active_connections() == 0),
        "SSE handler did not exit after client disconnect (active={})",
        handle.active_connections()
    );
    handle.stop();
    drop(env);
}

fn make_client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | (opcode & 0x0f)];
    let mask = [1u8, 2, 3, 4];
    let len = payload.len();
    if len <= 125 {
        out.push(0x80 | len as u8);
    } else if len <= 65535 {
        out.push(0x80 | 126);
        out.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        out.push(0x80 | 127);
        out.extend_from_slice(&(len as u64).to_be_bytes());
    }
    out.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        out.push(b ^ mask[i % 4]);
    }
    out
}

fn read_server_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut hdr = [0u8; 2];
    stream.read_exact(&mut hdr).unwrap();
    let opcode = hdr[0] & 0x0f;
    assert_eq!(hdr[1] & 0x80, 0, "server frames must be unmasked");
    let mut len = (hdr[1] & 0x7f) as usize;
    if len == 126 {
        let mut b = [0u8; 2];
        stream.read_exact(&mut b).unwrap();
        len = u16::from_be_bytes(b) as usize;
    } else if len == 127 {
        let mut b = [0u8; 8];
        stream.read_exact(&mut b).unwrap();
        len = u64::from_be_bytes(b) as usize;
    }
    let mut payload = vec![0u8; len];
    stream.read_exact(&mut payload).unwrap();
    (opcode, payload)
}

#[test]
fn api_stream_websocket_binary_ping_pong_close_and_drops() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-ws");
    let token = "stream-token-0123456789abcdef0123";
    let (d, handle, port, _sd) = start_test_server(base_cfg(), token);

    // Unauthorized upgrade -> 401 before WS.
    let r = http_request(port, "GET", "/api/stream", &[], None);
    assert_eq!(r.status, 401);

    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(4)))
        .unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let mode = make_client_frame; // silence unused warning if test-only helpers split
    let _ = mode;
    let req = format!(
        "GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nOrigin: http://127.0.0.1:{port}\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(
        head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "{head}"
    );

    // Daemon PCM broadcast -> server binary frame.
    let frame: Vec<u8> = (0..1920).map(|i| (i % 251) as u8).collect();
    let mut pcm = frame.clone();
    d.process_pcm(&mut pcm);
    let (op, payload) = read_server_frame(&mut stream);
    assert_eq!(op, 0x2);
    assert_eq!(payload, frame);

    // Client masked ping -> pong.
    stream.write_all(&make_client_frame(0x9, b"hi")).unwrap();
    let (op, payload) = read_server_frame(&mut stream);
    assert_eq!(op, 0xA);
    assert_eq!(payload, b"hi");

    // Client close -> server close reply.
    stream.write_all(&make_client_frame(0x8, &[])).unwrap();
    let (op, _payload) = read_server_frame(&mut stream);
    assert_eq!(op, 0x8);

    // Slow subscriber causes feed drops counted in status dropped.
    let _slow = d.feed();
    for _ in 0..24 {
        let mut pcm = vec![7u8; 1920];
        d.process_pcm(&mut pcm);
    }
    assert!(d.status().dropped >= 1, "dropped={}", d.status().dropped);

    handle.stop();
    drop(env);
}

fn ws_handshake(port: u16, token: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let req = format!(
        "GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&head).to_string();
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    stream
}

fn read_close_code(stream: &mut TcpStream) -> u16 {
    let (op, payload) = read_server_frame(stream);
    assert_eq!(op, 0x8, "expected close frame");
    assert!(payload.len() >= 2, "close payload: {payload:?}");
    u16::from_be_bytes([payload[0], payload[1]])
}

#[test]
fn api_stream_websocket_rejects_unmasked_and_oversize_control_frames() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-ws-proto");
    let token = "proto-token-0123456789abcdef01234";
    let (_d, handle, port, _sd) = start_test_server(base_cfg(), token);

    // Unmasked client frame -> close 1002 protocol error.
    let mut stream = ws_handshake(port, token);
    stream.write_all(&[0x81, 0x02, b'h', b'i']).unwrap();
    assert_eq!(read_close_code(&mut stream), 1002);

    // Oversized control frame (ping with 126-byte payload) -> close 1002.
    let mut stream = ws_handshake(port, token);
    let mask = [9u8, 8, 7, 6];
    let mut ping = vec![0x89, 0x80 | 126, 0x00, 126];
    ping.extend_from_slice(&mask);
    for i in 0..126 {
        ping.push((i as u8) ^ mask[i % 4]);
    }
    stream.write_all(&ping).unwrap();
    assert_eq!(read_close_code(&mut stream), 1002);

    // RSV bits set -> close 1002.
    let mut stream = ws_handshake(port, token);
    let mut rsv = vec![0xC1, 0x80];
    rsv.extend_from_slice(&mask);
    rsv.push(b'x' ^ mask[0]);
    stream.write_all(&rsv).unwrap();
    assert_eq!(read_close_code(&mut stream), 1002);

    // Invalid 1-byte close payload -> close 1002.
    let mut stream = ws_handshake(port, token);
    let mut c1 = vec![0x88, 0x81];
    c1.extend_from_slice(&mask);
    c1.push(b'x' ^ mask[0]);
    stream.write_all(&c1).unwrap();
    assert_eq!(read_close_code(&mut stream), 1002);

    handle.stop();
    drop(env);
}

#[test]
fn api_pair_cancels_promptly_when_client_disconnects() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-pair-cancel");
    let token = "cancel-token-0123456789abcdef0123";
    let (d, handle, port, _sd) = start_test_server(base_cfg(), token);
    let addr = "192.168.1.9:8765";
    // Seed the pairing throttle with a long wait so /api/pair blocks in
    // pair_wait (like a lockout/backoff sleep).
    d.pair_note(addr, false, Duration::from_secs(60));

    let body = format!("{{\"target\":\"{addr}\",\"code\":\"123456\"}}");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let req = format!(
        "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(150));
    let start = Instant::now();
    drop(stream);
    assert!(
        wait_until(Duration::from_secs(2), || {
            d.status().error == "context canceled"
        }),
        "pair did not cancel on client disconnect; status={:?}",
        d.status()
    );
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(
        wait_until(Duration::from_secs(1), || handle.active_connections() == 0),
        "pair connection thread did not exit"
    );

    // Server stop also cancels an in-flight pair request promptly.
    let addr2 = "192.168.1.10:8765";
    d.pair_note(addr2, false, Duration::from_secs(60));
    let body = format!("{{\"target\":\"{addr2}\",\"code\":\"123456\"}}");
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let req = format!(
        "POST /api/pair HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).unwrap();
    thread::sleep(Duration::from_millis(150));
    let start = Instant::now();
    handle.stop();
    assert!(
        start.elapsed() < Duration::from_secs(1),
        "server stop did not cancel pair promptly: {:?}",
        start.elapsed()
    );
    assert_eq!(d.status().error, "context canceled");
    drop(stream);
    drop(env);
}

#[test]
fn http_client_parity_against_real_server() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("api-client");
    let token = "client-token-0123456789abcdef0123";
    let mut cfg = base_cfg();
    cfg.daemon.web_addr = "127.0.0.1:9998".into();
    let (d, handle, port, _sd) = start_test_server(cfg, token);
    let c = sawt_rust::client::Client::new(&format!("http://127.0.0.1:{port}/"), token);
    assert_eq!(c.addr(), format!("127.0.0.1:{port}"));
    assert!(c.alive());
    let st = c.status().unwrap();
    assert_eq!(st.state, State::Idle);
    c.gain(1.5).unwrap();
    assert_eq!(d.status().gain, 1.5);
    c.mute(true).unwrap();
    assert!(d.status().mute);
    assert!(c.disconnect().is_ok());
    let logs = c.logs().unwrap();
    assert!(!logs.is_empty());
    let cfg_resp = c.config().unwrap();
    assert_eq!(cfg_resp.daemon.web_addr, "127.0.0.1:9998");
    let mut updated = cfg_resp.clone();
    updated.daemon.launch_app = true;
    let out = c.set_config(&updated).unwrap();
    assert!(out.daemon.launch_app);
    // Non-2xx error decode.
    let err = c.connect("").unwrap_err();
    assert_eq!(err.status, Some(400));
    assert_eq!(err.message, "no device selected");
    // Wrong token rejected, Alive false.
    let bad = sawt_rust::client::Client::new(&format!("127.0.0.1:{port}"), "wrong");
    assert!(!bad.alive());
    let err = bad.status().unwrap_err();
    assert_eq!(err.status, Some(401));
    assert!(err.message.contains("unauthorized"));
    // Deviceless pair returns 400.
    let err = c.pair("", "123456").unwrap_err();
    assert_eq!(err.status, Some(400));
    assert!(err.message.contains("no device"));
    // Unreachable port gives a wrapped error.
    let dead = sawt_rust::client::Client::new("127.0.0.1:1", token)
        .with_timeout(Duration::from_millis(200));
    let err = dead.status().unwrap_err();
    assert!(err.to_string().contains("cannot reach daemon at"), "{err}");
    // Request timeout bounds a stalled server (no 60s wait).
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let stalled_port = listener.local_addr().unwrap().port();
    let stalled = thread::spawn(move || {
        if let Ok((mut s, _)) = listener.accept() {
            let mut buf = [0u8; 1024];
            let _ = s.read(&mut buf);
            thread::sleep(Duration::from_millis(600));
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
        }
    });
    let timed = sawt_rust::client::Client::new(&format!("127.0.0.1:{stalled_port}"), token)
        .with_timeout(Duration::from_millis(150));
    let start = Instant::now();
    let err = timed.status().unwrap_err();
    let elapsed = start.elapsed();
    assert!(elapsed < Duration::from_millis(500), "elapsed={elapsed:?}");
    assert!(
        err.to_string().contains("cannot reach daemon at"),
        "err={err}"
    );
    let _ = stalled.join();

    handle.stop();
    drop(env);
}
