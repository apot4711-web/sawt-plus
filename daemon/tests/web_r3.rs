#![cfg(unix)]
mod common;

use common::*;
use sawt_rust::api::{Server, ServerHandle, FAVICON_SVG, INDEX_HTML};
use sawt_rust::config::{Config, DeviceEntry};
use sawt_rust::crypto::{hex_lower, sha256};
use sawt_rust::daemon::{Daemon, DaemonOptions};
use sawt_rust::json::{parse, Value};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TEST_LOCK: Mutex<()> = Mutex::new(());

const TOKEN: &str = "r3-token-0123456789abcdef0123456789";
const CSP: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; media-src 'self'; connect-src 'self' ws:";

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
            "TZ",
        ];
        let mut saved = Vec::new();
        for k in keys {
            saved.push((k, env::var(k).ok()));
        }
        let cfg_home = tmp.path.join("cfg");
        let home = tmp.path.join("home");
        let rt = tmp.path.join("rt");
        let empty_bin = tmp.path.join("bin");
        for d in [&cfg_home, &home, &rt, &empty_bin] {
            fs::create_dir_all(d).unwrap();
        }
        env::set_var("XDG_CONFIG_HOME", &cfg_home);
        env::set_var("XDG_RUNTIME_DIR", &rt);
        env::set_var("HOME", &home);
        env::set_var("XDG_CURRENT_DESKTOP", "KDE");
        env::set_var("PATH", &empty_bin);
        env::set_var("TZ", "UTC");
        env::remove_var("DISPLAY");
        env::remove_var("WAYLAND_DISPLAY");
        Self { saved, tmp }
    }

    fn config_dir(&self) -> std::path::PathBuf {
        self.tmp.path.join("cfg/sawt-plus")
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

fn base_cfg() -> Config {
    let mut cfg = Config::new_default();
    cfg.daemon.auto_connect = false;
    cfg.daemon.reconnect = false;
    cfg.daemon.launch_app = false;
    cfg.daemon.web_addr = "127.0.0.1:1".to_string();
    cfg
}

fn start_test_server(cfg: Config, token: &str) -> (Daemon, ServerHandle, u16) {
    let sink = FakeSink::new("fake-r3-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: Some(Arc::clone(&sink) as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    let server = Server::new(d.clone(), token);
    let mut last_err = String::new();
    for _ in 0..8 {
        let port = free_local_port();
        match server.start(&format!("127.0.0.1:{port}")) {
            Ok(handle) => return (d, handle, port),
            Err(e) => last_err = e,
        }
    }
    panic!("start api server: {last_err}");
}

fn as_array(v: &Value) -> &Vec<Value> {
    match v {
        Value::Array(a) => a,
        _ => panic!("expected JSON array"),
    }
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

    fn json(&self) -> Value {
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
    let status: u16 = lines
        .next()
        .unwrap()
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

fn read_headers(stream: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        stream.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    String::from_utf8_lossy(&head).to_string()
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

fn make_client_frame(opcode: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![0x80 | (opcode & 0x0f)];
    let mask = [9u8, 8, 7, 6];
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

struct SharedLog(Arc<Mutex<Vec<u8>>>);

impl Write for SharedLog {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn embedded_ui_bytes_match_hashes_and_rtl_brand() {
    assert_eq!(INDEX_HTML.len(), 179062);
    assert_eq!(
        hex_lower(&sha256(INDEX_HTML)),
        "b22ad1bb4ddbe98f02c380966c75c89e760099dd089204024b07caa5236aa9ea"
    );
    assert_eq!(FAVICON_SVG.len(), 947);
    assert_eq!(
        hex_lower(&sha256(FAVICON_SVG)),
        "333baca921ddc2a89f023619105d142ef5f6f5b8b6e4fa15ccbce66527a69340"
    );
    // Embedded bytes are the untouched source assets.
    let root = env!("CARGO_MANIFEST_DIR");
    assert_eq!(
        fs::read(format!("{root}/../web/index.html")).unwrap(),
        INDEX_HTML
    );
    assert_eq!(
        fs::read(format!("{root}/../web/favicon.svg")).unwrap(),
        FAVICON_SVG
    );
    let html = std::str::from_utf8(INDEX_HTML).unwrap();
    assert!(html.starts_with("<!doctype html>\n<html lang=\"ar\" dir=\"rtl\">"));
    assert!(html.contains("brand: \"صوت+\""));
    assert!(html.contains("هاتفك لاقط صوت لحاسوبك"));
    assert!(html.contains("Sawt+"));
    assert!(html.contains("closePageNote"));
    assert!(html.contains("إغلاق الصفحة لا يوقف الخدمة؛ لإيقافها اضغط زر الإيقاف"));
    assert!(html.contains(
        "Closing the page does not stop the service; to stop it, press the Stop button."
    ));
    // Calm disconnect/reconnecting status and how-to-use help section.
    assert!(html.contains("state_reconnecting"));
    assert!(html.contains("connectionLost"));
    assert!(html.contains("تم فصل الاتصال"));
    assert!(html.contains("جارٍ إعادة الاتصال"));
    assert!(html.contains("helpTitle") && html.contains("كيفية الاستخدام"));
    assert!(html.contains("How to use\""));
    assert!(!html.contains("كيف الاستخدام؟"));
    assert!(!html.contains("How to use?"));
    assert!(html.contains("helpIntro") && html.contains("helpCliLabel"));
    assert!(html.contains("افتح «صوت+» من قائمة ابدأ (يشغّل الخدمة ويفتح الصفحة)."));
    assert!(html
        .contains("Open “Sawt+” from the Start menu (it starts the service and opens the page)."));
    assert!(html.contains("في تطبيق الاجتماعات/التسجيل اختر CABLE Output («لاقط صوت»)."));
    assert!(html.contains("Android Platform-Tools"));
    assert!(!html.contains("sawt.exe audio device"));
    assert!(!html.contains("sawt.exe adb run"));
    assert!(html.contains("id=\"requirements\""));
    assert!(html.contains("requirements-card hidden"));
    assert!(html.contains("requirementsTitle: \"المتطلبات\""));
    assert!(html.contains("requirementsTitle: \"Requirements\""));
    assert!(html.contains("id=\"reqPlatformRow\""));
    assert!(html.contains("id=\"reqVbCableRow\""));
    assert!(html.contains("id=\"reqFirewallRow\""));
    assert!(html.contains("sawt.exe pair IP:8765 CODE"));
    assert!(html.contains("https://developer.android.com/tools/releases/platform-tools"));
    assert!(html.contains("https://developer.android.com/studio/terms"));
    assert!(html.contains("https://vb-audio.com/Cable/"));
    assert!(html.contains("https://shop.vb-audio.com/en/win-apps/11-vb-cable.html"));
    assert!(html.contains("not affiliated with VB-Audio"));
    assert!(html.contains("function renderRequirements()"));
    assert!(html.contains("if (cableMissing) refreshHost(true);"));
    assert!(html.contains("refreshHost(true);\napi(\"/api/status\")"));
    assert!(!html.contains("innerHTML"));
    assert!(html.contains("README.en.md"));
    assert!(html.contains("help-copy"));
    assert!(!html.contains("autoTransport") && !html.contains("AutoTransport"));
    assert!(!html.contains("Preferred connection") && !html.contains("تفضيل الاتصال"));
    assert!(html.contains("id=\"autoConnectRow\"") && html.contains("id=\"launchAppRow\""));
    assert!(!html.contains("id=\"autoTransportRow\""));
    assert!(!html.contains("ميكروفون"));
    // Regression: state "ok" must never trigger the ADB alert via usb_interface.
    assert!(!html.contains("hadb.usb_interface"));
    assert!(html.contains("if (hstate === \"ok\") return null;"));
    assert!(html
        .contains("const usbOff = !missing && !unauthorized && hstate === \"usb_debugging_off\";"));
    assert!(html.contains("adbNoPermissions") && html.contains("adbOffline"));
    assert!(html.contains("if (info.kind === \"missing\" && info.command)"));
    assert!(!html.contains("if (info.command) {"));
    assert!(html.contains("adb-command hidden") && html.contains("adb-command"));
    assert!(html.contains("async function refreshHost(force = false)"));
    assert!(html.contains("HOST_REFRESH_MS") && html.contains("now - ui.hostAt < HOST_REFRESH_MS"));
    assert!(html.contains("refreshHost(true)"));
    assert!(html.contains("if (adbContext()) refreshHost();"));
    for endpoint in [
        "/api/status",
        "/api/config",
        "/api/saved",
        "/api/devices",
        "/api/logs",
        "/api/events",
        "/api/stream",
        "/api/connect",
        "/api/disconnect",
        "/api/pair",
        "/api/unpair",
        "/api/gain",
        "/api/mute",
        "/api/autostart",
        "/api/shutdown",
        "/api/host",
    ] {
        assert!(html.contains(endpoint), "UI missing {endpoint}");
    }
}

#[test]
fn material3_web_contract_is_strict_and_complete() {
    let html = std::str::from_utf8(INDEX_HTML).unwrap();

    fn rule<'a>(html: &'a str, selector: &str) -> &'a str {
        let needle = format!("\n    {selector} {{");
        let start = html
            .find(&needle)
            .unwrap_or_else(|| panic!("missing CSS rule {selector}"))
            + needle.len();
        let end = html[start..].find('}').expect("rule end") + start;
        &html[start..end]
    }

    // 1. Complete semantic roles in both themes; no invented success/warning.
    let dark = rule(html, ":root");
    let light = rule(html, ":root[data-theme=\"light\"]");
    for role in [
        "primary",
        "on-primary",
        "primary-container",
        "on-primary-container",
        "secondary",
        "on-secondary",
        "secondary-container",
        "on-secondary-container",
        "tertiary",
        "on-tertiary",
        "tertiary-container",
        "on-tertiary-container",
        "error",
        "on-error",
        "error-container",
        "on-error-container",
        "surface",
        "surface-dim",
        "surface-bright",
        "surface-container-lowest",
        "surface-container-low",
        "surface-container",
        "surface-container-high",
        "surface-container-highest",
        "on-surface",
        "on-surface-variant",
        "outline",
        "outline-variant",
        "inverse-surface",
        "inverse-on-surface",
        "inverse-primary",
        "scrim",
        "shadow",
    ] {
        let decl = format!("--{role}:");
        assert!(dark.contains(&decl), "dark theme missing {decl}");
        assert!(light.contains(&decl), "light theme missing {decl}");
    }
    assert!(!html.contains("--ok"));
    assert!(!html.contains("--warn"));
    assert!(html.contains("#34d399"));
    // State-to-role mapping and visibly distinct tertiary containers.
    assert!(html
        .contains(".state-chip[data-state=\"streaming\"] { background: var(--primary-container);"));
    assert!(html.contains(
        ".state-chip[data-state=\"connecting\"],\n    .state-chip[data-state=\"discovering\"],\n    .state-chip[data-state=\"reconnecting\"] { background: var(--secondary-container);"
    ));
    assert!(html
        .contains(".state-chip[data-state=\"pairing\"] { background: var(--tertiary-container);"));
    assert!(
        html.contains(".state-chip[data-state=\"error\"] { background: var(--error-container);")
    );

    // 2. Exact M3 type scale declared and used.
    for (name, size, line, weight) in [
        ("title-large", "22px", "28px", "400"),
        ("title-medium", "16px", "24px", "500"),
        ("title-small", "14px", "20px", "500"),
        ("body-large", "16px", "24px", "400"),
        ("body-medium", "14px", "20px", "400"),
        ("body-small", "12px", "16px", "400"),
        ("label-large", "14px", "20px", "500"),
        ("label-medium", "12px", "16px", "500"),
        ("label-small", "11px", "16px", "500"),
    ] {
        assert!(dark.contains(&format!("--type-{name}-size: {size};")));
        assert!(dark.contains(&format!("--type-{name}-line: {line};")));
        assert!(dark.contains(&format!("--type-{name}-weight: {weight};")));
        let block = rule(html, &format!(".type-{name}"));
        assert!(
            block.contains(&format!("font-size: {size};")),
            "{name} size"
        );
        assert!(
            block.contains(&format!("line-height: {line};")),
            "{name} line"
        );
        assert!(
            block.contains(&format!("font-weight: {weight};")),
            "{name} weight"
        );
        assert!(
            html.matches(&format!("type-{name}")).count() >= 2,
            "{name} used"
        );
    }

    // 3. Shape, hierarchy, flat lists and dialogs.
    let card = rule(html, ".card");
    assert!(card.contains("border-radius: 12px;"));
    assert!(card.contains("padding: 16px;"));
    assert!(card.contains("background: var(--surface-container-low);"));
    assert!(!card.contains("28px"));
    let dialog = rule(html, ".dialog");
    assert!(dialog.contains("border-radius: 28px;"));
    assert!(dialog.contains("padding: 24px;"));
    assert!(dialog.contains("background: var(--surface-container-high);"));
    assert!(dialog.contains("box-shadow: var(--shadow-3);"));
    assert!(dialog.contains("min-width: 280px;"));
    assert!(dialog.contains("max-width: 560px;"));
    let btn = rule(html, ".btn");
    assert!(btn.contains("border-radius: 999px;"));
    let device = rule(html, ".device");
    assert!(device.contains("border-bottom: 1px solid var(--outline-variant);"));
    assert!(device.contains("border-radius: 12px;"));
    assert!(!device.contains("border-radius: 4px"));
    let pref = rule(html, ".pref-row");
    assert!(pref.contains("border-bottom: 1px solid var(--outline-variant);"));
    assert!(pref.contains("background: transparent;"));
    let appbar = rule(html, ".app-bar");
    assert!(appbar.contains("background: var(--surface);"));
    assert!(!appbar.contains("transparent"));
    assert!(!appbar.contains("color-mix"));
    assert!(!html.contains("backdrop-filter"));
    assert!(!html.contains("blur("));

    // 4. Buttons, touch targets, state layers, focus, disabled, no scale.
    assert!(btn.contains("min-height: 40px;"));
    assert!(btn.contains("padding: 0 16px;"));
    assert!(rule(html, ".btn::after").contains("inset: -4px;"));
    let icon_btn = rule(html, ".icon-btn");
    assert!(icon_btn.contains("width: 48px;"));
    assert!(icon_btn.contains("height: 48px;"));
    assert!(device.contains("min-height: 56px;"));
    assert!(pref.contains("min-height: 56px;"));
    let summary = rule(html, "details.manual summary, .diagnostics-summary");
    assert!(summary.contains("min-height: 48px;"));
    assert!(dark.contains("--state-hover: 0.08;"));
    assert!(dark.contains("--state-focus: 0.10;"));
    assert!(dark.contains("--state-pressed: 0.10;"));
    assert!(dark.contains("--state-dragged: 0.16;"));
    assert!(html.contains("opacity: var(--state-hover)"));
    assert!(html.contains("opacity: var(--state-focus)"));
    assert!(html.contains("opacity: var(--state-pressed)"));
    assert!(html.contains("opacity: var(--state-dragged)"));
    assert!(html.contains("data-dragged=\"true\""));
    assert!(html.contains("outline: 3px solid var(--primary)"));
    assert!(html.contains("opacity: 0.38") && html.contains("cursor: not-allowed"));
    // Centered active-device pulse ring (only scale usage) + static reduced motion.
    assert!(rule(html, ".device-icon").contains("position: relative;"));
    let pulse = rule(
        html,
        ".device[data-state=\"streaming\"] .device-icon.active::after",
    );
    assert!(pulse.contains("content: \"\";"));
    assert!(pulse.contains("position: absolute;"));
    assert!(pulse.contains("inset: -2px;"));
    assert!(pulse.contains("border-radius: 50%;"));
    assert!(pulse.contains("transform-origin: center;"));
    assert!(pulse.contains("animation: device-pulse 1.8s ease-out infinite;"));
    let pulse_keyframes_start = html.find("@keyframes device-pulse").unwrap();
    let pulse_keyframes = &html[pulse_keyframes_start..pulse_keyframes_start + 220];
    assert!(pulse_keyframes.contains("transform: scale(1);"));
    assert!(pulse_keyframes.contains("transform: scale(1.4);"));
    assert_eq!(html.matches("scale(").count(), 2);
    let reduced_start = html
        .find("@media (prefers-reduced-motion: reduce)")
        .unwrap();
    let reduced = &html[reduced_start..reduced_start + 520];
    assert!(reduced.contains(".device[data-state=\"streaming\"] .device-icon.active::after"));
    assert!(reduced.contains("animation: none !important;"));
    assert!(reduced.contains("transform: none;"));

    // 5. Slider, switch, outlined field, shadows, dialog actions.
    assert!(rule(html, ".slider-track").contains("background: var(--secondary-container);"));
    assert!(rule(html, ".slider-active").contains("background: var(--primary);"));
    assert!(rule(html, ".slider-track::before").contains("radial-gradient"));
    assert!(rule(html, ".slider-active::after").contains("radial-gradient"));
    assert!(!html.contains("repeating-linear-gradient"));
    let thumb = rule(html, ".slider-thumb");
    assert!(thumb.contains("width: 4px;"));
    assert!(thumb.contains("height: 56px;"));
    assert!(thumb.contains("box-shadow: 0 0 0 4px var(--surface-container-low);"));
    let ind = rule(html, ".slider-indicator");
    assert!(ind.contains("top: -34px;"));
    assert!(ind.contains("opacity: 0;"));
    assert!(html.contains(".slider[data-dragged=\"true\"] .slider-indicator"));
    assert!(html.contains(".slider:has(.m3-slider:focus-visible) .slider-indicator"));
    assert!(!ind.contains("inset-inline-start"));
    assert!(
        rule(html, "html[dir=\"ltr\"] .slider-indicator").contains("left: calc(var(--pct) * 1%);")
    );
    assert!(rule(html, "html[dir=\"ltr\"] .slider-indicator").contains("translateX(-50%)"));
    assert!(
        rule(html, "html[dir=\"rtl\"] .slider-indicator").contains("right: calc(var(--pct) * 1%);")
    );
    assert!(rule(html, "html[dir=\"rtl\"] .slider-indicator").contains("translateX(50%)"));
    assert!(rule(html, "html[dir=\"ltr\"] .slider-thumb").contains("left: calc(var(--pct) * 1%);"));
    assert!(rule(html, "html[dir=\"rtl\"] .slider-thumb").contains("right: calc(var(--pct) * 1%);"));
    assert!(rule(html, ".m3-slider").contains("direction: inherit;"));
    assert!(html.contains("--pct: 12.5;"));
    assert!(html.contains("function updateGainSlider()"));
    assert!(html.contains("setProperty(\"--pct\""));
    assert!(html.contains("addEventListener(\"input\", updateGainSlider)"));
    assert!(html.contains("id=\"gainSlider\""));
    assert!(html.contains("id=\"gainRange\""));
    assert!(html.contains("id=\"gainOut\""));
    assert!(rule(html, ".slider-thumb::after").contains("opacity: 0;"));
    assert!(rule(html, ".slider:hover .slider-thumb::after").contains("var(--state-hover)"));
    assert!(rule(
        html,
        ".slider:has(.m3-slider:focus-visible) .slider-thumb::after"
    )
    .contains("var(--state-focus)"));
    assert!(rule(html, ".slider:active .slider-thumb::after").contains("var(--state-pressed)"));
    assert!(
        rule(html, ".slider[data-dragged=\"true\"] .slider-thumb::after")
            .contains("var(--state-dragged)")
    );
    assert!(html.contains("function setSliderDragged(dragged)"));
    assert!(html.contains("slider.dataset.dragged = \"true\";"));
    assert!(html.contains("delete slider.dataset.dragged;"));
    assert!(html.contains("addEventListener(\"pointerdown\""));
    assert!(html.contains("addEventListener(\"lostpointercapture\""));
    assert!(html.contains("window.addEventListener(\"pointerup\""));
    assert!(html.contains("window.addEventListener(\"pointercancel\""));
    let sw = rule(html, ".switch");
    assert!(sw.contains("width: 52px;") && sw.contains("height: 32px;"));
    let swt = rule(html, ".switch-track");
    assert!(swt.contains("width: 52px;") && swt.contains("height: 32px;"));
    assert!(swt.contains("border: 2px solid var(--outline);"));
    let swth = rule(html, ".switch-thumb");
    assert!(swth.contains("width: 16px;") && swth.contains("height: 16px;"));
    let sw_checked = rule(html, ".switch input:checked + .switch-track .switch-thumb");
    assert!(sw_checked.contains("width: 24px;") && sw_checked.contains("height: 24px;"));
    let field = rule(html, ".field input");
    assert!(field.contains("height: 56px;"));
    assert!(field.contains("padding: 16px;"));
    assert!(html.contains(".field input:focus + label"));
    assert!(html.contains(".field input:not(:placeholder-shown) + label"));
    assert!(html.contains("id=\"targetInput\""));
    assert!(html.contains("id=\"dialogPairCode\""));
    for i in 0..=5 {
        let decl = format!("--shadow-{i}:");
        assert!(dark.contains(&decl), "dark missing {decl}");
        assert!(light.contains(&decl), "light missing {decl}");
    }
    let dialog = rule(html, ".dialog");
    assert!(dialog.contains("box-shadow: var(--shadow-3);"));
    assert!(dialog.contains("overflow-x: hidden;"));
    assert!(rule(html, ".dialog-scrim").contains("var(--scrim)"));
    assert!(rule(html, "body").contains("overflow-x: hidden;"));
    assert!(rule(html, ".settings-body").contains("overflow-x: hidden;"));
    assert!(rule(html, ".settings-body").contains("overflow-y: auto;"));
    assert!(rule(html, ".diagnostics-body").contains("overflow-x: hidden;"));
    assert!(rule(html, ".logs").contains("overflow-x: hidden;"));
    assert!(rule(html, ".logs").contains("overflow-y: auto;"));
    assert!(rule(html, ".settings-grid").contains("max-width: 100%;"));
    assert!(rule(html, ".pref-row").contains("min-width: 0;"));
    assert!(rule(html, ".pref-select").contains("min-width: 0;"));
    assert!(!html.contains("dialog-icon"));
    assert!(!html.contains("dialogIcon"));
    assert!(!html.contains("dialogClose"));
    assert!(!html.contains("settingsDialogClose"));
    assert!(!html.contains("shutdownDialogClose"));
    for id in [
        "id=\"dialogDismiss\"",
        "id=\"settingsClose\"",
        "id=\"shutdownCancel\"",
        "id=\"shutdownConfirm\"",
    ] {
        assert!(html.contains(id), "missing footer action {id}");
    }

    // 6. No AI extras; collapsed diagnostics; ADB prerequisite alert.
    assert!(!html.contains("<footer"));
    assert!(!html.contains("tagline"));
    assert!(!html.contains("card-sub"));
    assert!(!html.contains("devicesSub"));
    assert!(!html.contains("audioSub"));
    assert!(!html.contains("monitorHint"));
    let diag_pos = html
        .find("<details id=\"diagnostics\"")
        .expect("diagnostics");
    let diag_tag_end = html[diag_pos..].find('>').unwrap() + diag_pos;
    assert!(!html[diag_pos..diag_tag_end].contains(" open"));
    let status_pos = html.find("id=\"statusTitle\"").expect("status title");
    let logs_pos = html.find("id=\"logList\"").expect("log list");
    assert!(diag_pos < status_pos && status_pos < logs_pos);
    for needle in [
        "id=\"adbAlert\"",
        "id=\"adbCommand\"",
        "id=\"adbCopyBtn\"",
        "navigator.clipboard",
        "adb_missing",
        "adb_unauthorized",
        "install_command",
        "install_commands",
        "alternatives",
        "docs_url",
        "adb_docs_url",
        "function adbContext",
    ] {
        assert!(html.contains(needle), "ADB alert contract missing {needle}");
    }
    assert!(!html.to_lowercase().contains("sudo"));

    // 7. i18n, bidi, ASCII digits, accessibility and title/brand contract.
    assert!(!html.chars().any(|c| {
        ('\u{0660}'..='\u{0669}').contains(&c) || ('\u{06F0}'..='\u{06F9}').contains(&c)
    }));
    assert!(!html.contains("ميكروفون"));
    assert!(html.contains("<title>صوت+ — هاتفك لاقط صوت لحاسوبك</title>"));
    assert!(html.contains("brand: \"صوت+\""));
    assert!(html.contains("document.documentElement.dir = lang === \"ar\" ? \"rtl\" : \"ltr\""));
    assert!(html.contains("direction: ltr;"));
    assert!(html.contains("unicode-bidi: isolate;"));
    for cmd in ["sawt web", "sawt daemon", "sawt doctor"] {
        assert!(
            html.contains(&format!(r"\u2066{cmd}\u2069")),
            "command not isolated: {cmd}"
        );
    }
    assert!(!html.contains("toLocaleString(lang)"));
    assert!(!html.contains("ar-EG"));
    assert!(!html.contains("toLocaleTimeString"));
    assert!(html.contains("function formatLogTime"));
    assert_eq!(html.matches("aria-modal=\"true\"").count(), 3);
    assert!(html.contains("role=\"alertdialog\""));
    assert!(html.contains("event.key !== \"Escape\""));
    assert!(html.contains("event.target === $(\"deviceDialog\")"));
    assert!(html.contains("event.target === $(\"settingsDialog\")"));
    assert!(html.contains("event.target === $(\"shutdownDialog\")"));
}

#[test]
fn static_serving_matches_go_headers_types_head_and_spa() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-static");
    let (_d, handle, port) = start_test_server(base_cfg(), TOKEN);

    for path in ["/", "/index.html", "/some/deep/route", "/route?lang=ar"] {
        let r = http_request(port, "GET", path, &[], None);
        assert_eq!(r.status, 200, "{path}");
        assert_eq!(r.body, INDEX_HTML, "{path}");
        assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
        assert_eq!(r.header("content-length"), Some("179062"));
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
        assert_eq!(r.header("content-security-policy"), Some(CSP));
        assert_eq!(r.header("accept-ranges"), Some("bytes"));
    }

    let r = http_request(port, "GET", "/favicon.svg", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, FAVICON_SVG);
    assert_eq!(r.header("content-type"), Some("image/svg+xml"));
    assert_eq!(r.header("content-length"), Some("947"));
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(r.header("referrer-policy"), Some("no-referrer"));
    assert_eq!(r.header("content-security-policy"), Some(CSP));

    let r = http_request(port, "HEAD", "/", &[], None);
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    assert_eq!(r.header("content-length"), Some("179062"));
    assert_eq!(r.header("content-type"), Some("text/html; charset=utf-8"));
    assert_eq!(r.header("content-security-policy"), Some(CSP));

    let r = http_request(port, "HEAD", "/favicon.svg", &[], None);
    assert_eq!(r.status, 200);
    assert!(r.body.is_empty());
    assert_eq!(r.header("content-length"), Some("947"));
    assert_eq!(r.header("content-type"), Some("image/svg+xml"));

    // Go's handleStatic does not reject non-GET/HEAD methods (405 only where
    // the individual API handlers return it); POST still needs JSON.
    let r = http_request(port, "DELETE", "/", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, INDEX_HTML);
    let r = http_request(
        port,
        "POST",
        "/",
        &[("Content-Type", "application/json")],
        Some(b"{}"),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.body, INDEX_HTML);
    let r = http_request(
        port,
        "POST",
        "/",
        &[("Content-Type", "text/plain")],
        Some(b"{}"),
    );
    assert_eq!(r.status, 415);

    // ServeFileFS rejects `..` path elements.
    let r = http_request(port, "GET", "/a/../b", &[], None);
    assert_eq!(r.status, 400);
    assert_eq!(r.text(), "invalid URL path\n");
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));

    handle.stop();
    drop(env);
}

#[test]
fn token_exchange_cookie_lang_and_401() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-token");
    let (_d, handle, port) = start_test_server(base_cfg(), TOKEN);

    // Root without token serves the UI.
    let r = http_request(port, "GET", "/", &[], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.body, INDEX_HTML);

    // Wrong URL token -> 401, no cookie, no token echoed.
    let r = http_request(port, "GET", "/?token=wrong-dummy-token", &[], None);
    assert_eq!(r.status, 401);
    assert_eq!(r.text(), "invalid API token; run: sawt web\n");
    assert_eq!(r.header("set-cookie"), None);
    assert!(!r.text().contains(TOKEN));

    // Correct token exchange -> 303 + HttpOnly Strict cookie, lang preserved.
    let r = http_request(
        port,
        "GET",
        &format!("/?token={TOKEN}&lang=ar+EG"),
        &[],
        None,
    );
    assert_eq!(r.status, 303);
    assert_eq!(r.header("location"), Some("/?lang=ar+EG"));
    assert_eq!(
        r.header("set-cookie"),
        Some(format!("sawt_api={TOKEN}; Path=/; HttpOnly; SameSite=Strict").as_str())
    );

    // Exchange without lang redirects to "/".
    let r = http_request(port, "GET", &format!("/?token={TOKEN}"), &[], None);
    assert_eq!(r.status, 303);
    assert_eq!(r.header("location"), Some("/"));

    // /api/* remains protected; cookie authorizes like the browser.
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
    let cookie = format!("sawt_api={TOKEN}");
    let r = http_request(port, "GET", "/api/status", &[("Cookie", &cookie)], None);
    assert_eq!(r.status, 200);
    assert_eq!(r.header("cache-control"), Some("no-store"));
    assert_eq!(r.json().get("state").unwrap().as_str(), Some("idle"));
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Cookie", "sawt_api=wrong-dummy-token")],
        None,
    );
    assert_eq!(r.status, 401);
    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &format!("Bearer {TOKEN}"))],
        None,
    );
    assert_eq!(r.status, 200);

    handle.stop();
    drop(env);
}

#[test]
fn api_token_never_leaks_into_logs_or_error_responses() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-noleak");
    let mut cfg = base_cfg();
    let phone_token = "phone-pairing-token-0123456789abcdef";
    cfg.devices.push(DeviceEntry {
        id: "dev1".into(),
        name: "Phone".into(),
        address: "192.0.2.10:8765".into(),
        token: phone_token.into(),
        cert_sha256: "ab".repeat(32),
    });
    let (d, handle, port) = start_test_server(cfg, TOKEN);
    let log_buf = Arc::new(Mutex::new(Vec::new()));
    d.set_log_output(Some(Box::new(SharedLog(Arc::clone(&log_buf)))));
    let cookie = format!("sawt_api={TOKEN}");

    // Exercise auth errors, token exchange, UI/API reads and logged actions.
    let wrong = http_request(port, "GET", "/?token=wrong-dummy-token", &[], None);
    assert_eq!(wrong.status, 401);
    assert!(!wrong.text().contains(TOKEN));
    let unauth = http_request(port, "GET", "/api/status", &[], None);
    assert_eq!(unauth.status, 401);
    assert!(!unauth.text().contains(TOKEN));

    let exchange = http_request(port, "GET", &format!("/?token={TOKEN}&lang=ar"), &[], None);
    assert_eq!(exchange.status, 303);
    // The required Set-Cookie carries the token; every other header/body must not.
    for (k, v) in &exchange.headers {
        if !k.eq_ignore_ascii_case("set-cookie") {
            assert!(!v.contains(TOKEN), "token leaked in header {k}: {v}");
        }
    }
    assert!(!exchange.text().contains(TOKEN));

    for (method, path, body) in [
        ("GET", "/api/status", None),
        ("GET", "/api/config", None),
        ("GET", "/api/saved", None),
        ("GET", "/api/logs", None),
        ("POST", "/api/gain", Some(br#"{"gain":2}"#.as_slice())),
        ("POST", "/api/mute", Some(br#"{"mute":true}"#.as_slice())),
        ("POST", "/api/disconnect", Some(b"{}".as_slice())),
    ] {
        let mut headers = vec![("Cookie", cookie.as_str())];
        if body.is_some() {
            headers.push(("Content-Type", "application/json"));
        }
        let r = http_request(port, method, path, &headers, body);
        assert!(
            r.status == 200 || r.status == 202,
            "{method} {path} -> {}",
            r.status
        );
        assert!(
            !r.text().contains(TOKEN),
            "API token leaked in response for {method} {path}"
        );
        assert!(
            !r.text().contains(phone_token),
            "pairing token leaked in response for {method} {path}"
        );
        for (k, v) in &r.headers {
            assert!(
                !v.contains(TOKEN),
                "API token leaked in header {k} for {method} {path}"
            );
        }
    }

    let logs_json = sawt_rust::daemon::logs_to_j(&d.logs()).compact();
    assert!(!logs_json.contains(TOKEN));
    assert!(!logs_json.contains(phone_token));
    for entry in d.logs() {
        assert!(!entry.message.contains(TOKEN));
        assert!(!entry.message.contains(phone_token));
    }
    let file_log = String::from_utf8(log_buf.lock().unwrap().clone()).unwrap();
    assert!(
        file_log.contains("gain set to 2.00x"),
        "log output missing action: {file_log}"
    );
    assert!(!file_log.contains(TOKEN));
    assert!(!file_log.contains(phone_token));

    handle.stop();
    drop(env);
}

#[test]
fn sse_chunked_and_ws_stream_work_with_cookie_auth() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-streams");
    let (d, handle, port) = start_test_server(base_cfg(), TOKEN);
    let cookie = format!("sawt_api={TOKEN}");
    let origin = format!("http://127.0.0.1:{port}");

    // Unauthorized SSE/WS are rejected by the existing /api/* middleware.
    let r = http_request(port, "GET", "/api/events", &[], None);
    assert_eq!(r.status, 401);
    let r = http_request(port, "GET", "/api/stream", &[], None);
    assert_eq!(r.status, 401);

    // Browser EventSource: cookie auth, chunked text/event-stream.
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let req = format!(
        "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nOrigin: {origin}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).unwrap();
    let head = read_headers(&mut stream).to_lowercase();
    assert!(head.starts_with("http/1.1 200 ok"), "{head}");
    assert!(head.contains("content-type: text/event-stream"), "{head}");
    assert!(head.contains("cache-control: no-cache"), "{head}");
    assert!(
        head.contains("transfer-encoding: chunked"),
        "SSE must be chunked: {head}"
    );
    let first_chunk = read_chunked_chunk(&mut stream).expect("initial SSE event");
    let first_text = String::from_utf8_lossy(&first_chunk);
    let data = first_text
        .trim()
        .strip_prefix("data: ")
        .expect("SSE data line");
    let ev = parse(data).unwrap();
    assert_eq!(ev.get("type").unwrap().as_str(), Some("status"));
    let st = ev.get("status").unwrap();
    for field in [
        "state",
        "device",
        "device_id",
        "address",
        "transport",
        "source",
        "rate",
        "channels",
        "frame_ms",
        "clients",
        "rtt_ms",
        "frames",
        "bytes",
        "dropped",
        "gain",
        "mute",
        "since",
        "last_frame_at",
        "active",
        "queue_depth",
        "queue_max_depth",
        "queue_capacity",
        "queue_dropped",
    ] {
        assert!(st.get(field).is_some(), "SSE status missing {field}");
    }
    assert_eq!(st.get("rate").unwrap().as_i64(), Some(48000));
    assert_eq!(st.get("channels").unwrap().as_i64(), Some(1));
    assert_eq!(st.get("frame_ms").unwrap().as_i64(), Some(20));

    // Cookie-authenticated action produces a log/status event the UI consumes.
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[("Cookie", &cookie), ("Content-Type", "application/json")],
        Some(br#"{"gain":2}"#),
    );
    assert_eq!(r.status, 200);
    stream
        .set_read_timeout(Some(Duration::from_millis(800)))
        .unwrap();
    let mut seen_log = false;
    let mut seen_gain = false;
    for _ in 0..8 {
        let Some(chunk) = read_chunked_chunk(&mut stream) else {
            break;
        };
        let text = String::from_utf8_lossy(&chunk);
        let Some(data) = text.trim().strip_prefix("data: ") else {
            continue;
        };
        let Ok(ev) = parse(data) else { continue };
        if ev.get("type").and_then(Value::as_str) == Some("log") {
            let log = ev.get("log").expect("log event payload");
            assert!(log.get("time").unwrap().as_str().is_some());
            assert!(log.get("level").unwrap().as_str().is_some());
            assert!(log.get("message").unwrap().as_str().is_some());
            seen_log = true;
        }
        if ev
            .get("status")
            .and_then(|s| s.get("gain"))
            .and_then(Value::as_f64)
            == Some(2.0)
        {
            seen_gain = true;
        }
        if seen_log && seen_gain {
            break;
        }
    }
    assert!(seen_log, "missing log SSE event after gain");
    assert!(seen_gain, "missing updated status SSE event");
    drop(stream);
    assert!(
        wait_until(Duration::from_secs(2), || handle.active_connections() == 0),
        "SSE connection did not close"
    );

    // Browser WebSocket monitor: cookie auth + same-origin -> binary PCM.
    let mut ws = TcpStream::connect(("127.0.0.1", port)).unwrap();
    ws.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let key = "dGhlIHNhbXBsZSBub25jZQ==";
    let req = format!(
        "GET /api/stream HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nOrigin: {origin}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    ws.write_all(req.as_bytes()).unwrap();
    let head = read_headers(&mut ws);
    assert!(head.starts_with("HTTP/1.1 101"), "{head}");
    assert!(
        head.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
        "{head}"
    );
    let frame: Vec<u8> = (0..1920).map(|i| (i % 251) as u8).collect();
    let mut pcm = frame;
    d.process_pcm(&mut pcm);
    let (op, payload) = read_server_frame(&mut ws);
    assert_eq!(op, 0x2);
    assert_eq!(payload, pcm);
    ws.write_all(&make_client_frame(0x8, &[])).unwrap();
    let (op, _) = read_server_frame(&mut ws);
    assert_eq!(op, 0x8);

    handle.stop();
    drop(env);
}

#[test]
fn ui_endpoint_json_shapes_match_browser_contract() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-shapes");
    let mut cfg = base_cfg();
    let phone_token = "phone-pairing-token-shape-0123456789abcdef";
    cfg.devices.push(DeviceEntry {
        id: "dev1".into(),
        name: "Shape Phone".into(),
        address: "192.0.2.20:8765".into(),
        token: phone_token.into(),
        cert_sha256: "cd".repeat(32),
    });
    let (d, handle, port) = start_test_server(cfg, TOKEN);
    let auth = format!("Bearer {TOKEN}");

    let r = http_request(
        port,
        "GET",
        "/api/status",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    let st = r.json();
    assert_eq!(st.get("state").unwrap().as_str(), Some("idle"));
    assert_eq!(st.get("rate").unwrap().as_i64(), Some(48000));
    assert_eq!(st.get("channels").unwrap().as_i64(), Some(1));
    assert_eq!(st.get("frame_ms").unwrap().as_i64(), Some(20));
    assert!(st.get("device").unwrap().as_str().is_some());
    assert!(st.get("device_id").unwrap().as_str().is_some());
    assert!(st.get("address").unwrap().as_str().is_some());
    assert!(st.get("transport").unwrap().as_str().is_some());
    assert!(st.get("source").unwrap().as_str().is_some());
    assert!(st.get("since").unwrap().as_str().is_some());
    assert!(st.get("last_frame_at").unwrap().as_str().is_some());
    assert!(st.get("clients").unwrap().as_i64().is_some());
    assert!(st.get("rtt_ms").unwrap().as_i64().is_some());
    assert!(st.get("frames").unwrap().as_i64().is_some());
    assert!(st.get("bytes").unwrap().as_i64().is_some());
    assert!(st.get("dropped").unwrap().as_i64().is_some());
    assert!(st.get("gain").unwrap().as_f64().is_some());
    assert!(st.get("mute").unwrap().as_bool().is_some());
    assert!(st.get("active").unwrap().as_bool().is_some());
    assert!(st.get("queue_depth").unwrap().as_i64().is_some());
    assert!(st.get("queue_max_depth").unwrap().as_i64().is_some());
    assert!(st.get("queue_capacity").unwrap().as_i64().is_some());
    assert!(st.get("queue_dropped").unwrap().as_i64().is_some());

    // /api/config: uppercase Go JSON fields, device Token stripped.
    let r = http_request(
        port,
        "GET",
        "/api/config",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    assert!(!r.text().contains(phone_token));
    let cfg_json = r.json();
    let audio = cfg_json.get("Audio").expect("Audio");
    for field in [
        "Rate",
        "Channels",
        "FrameMS",
        "Gain",
        "Mute",
        "KeepSource",
        "SourceName",
        "DeviceMatch",
        "Description",
        "PipeSize",
    ] {
        assert!(audio.get(field).is_some(), "Audio missing {field}");
    }
    let daemon = cfg_json.get("Daemon").expect("Daemon");
    assert!(daemon.get("WebAddr").unwrap().as_str().is_some());
    assert!(daemon.get("AutoConnect").unwrap().as_bool().is_some());
    assert!(daemon.get("AutoTransport").is_none());
    assert!(!r.text().contains("AutoTransport"));
    assert!(daemon.get("LaunchApp").unwrap().as_bool().is_some());
    assert!(daemon.get("Reconnect").unwrap().as_bool().is_some());
    assert!(cfg_json
        .get("UI")
        .unwrap()
        .get("Theme")
        .unwrap()
        .as_str()
        .is_some());
    let devices = as_array(cfg_json.get("Devices").unwrap());
    assert_eq!(devices.len(), 1);
    let dev = &devices[0];
    assert_eq!(dev.get("ID").unwrap().as_str(), Some("dev1"));
    assert_eq!(dev.get("Name").unwrap().as_str(), Some("Shape Phone"));
    assert_eq!(
        dev.get("Address").unwrap().as_str(),
        Some("192.0.2.20:8765")
    );
    assert_eq!(dev.get("Token").unwrap().as_str(), Some(""));
    assert!(dev.get("CertSHA256").unwrap().as_str().is_some());

    // UI settings PUT round-trips and keeps saved devices; a legacy
    // AutoTransport field is ignored and never exposed or saved.
    let put_body = r#"{"Audio":{"Rate":48000,"Channels":1,"FrameMS":20,"Gain":1.0,"Mute":false,"KeepSource":true,"SourceName":"sawt-plus","DeviceMatch":"CABLE Input","Description":"Android Microphone","PipeSize":8192},"Daemon":{"WebAddr":"127.0.0.1:1","AutoConnect":false,"AutoTransport":"usb","LaunchApp":true,"Reconnect":false},"UI":{"Theme":"light"},"Devices":[]}"#;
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
    let updated = r.json();
    assert!(updated
        .get("Daemon")
        .unwrap()
        .get("AutoTransport")
        .is_none());
    assert!(!r.text().contains("AutoTransport"), "{}", r.text());
    assert_eq!(
        updated
            .get("Daemon")
            .unwrap()
            .get("LaunchApp")
            .unwrap()
            .as_bool(),
        Some(true)
    );
    assert_eq!(
        updated.get("UI").unwrap().get("Theme").unwrap().as_str(),
        Some("light")
    );
    assert_eq!(as_array(updated.get("Devices").unwrap()).len(), 1);
    assert_eq!(d.config().devices.len(), 1);
    assert_eq!(d.config().devices[0].token, phone_token);

    // /api/saved: exact UI fields, no pairing token.
    let r = http_request(port, "GET", "/api/saved", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    assert!(!r.text().contains(phone_token));
    let saved = as_array(r.json().get("devices").unwrap()).to_vec();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].get("id").unwrap().as_str(), Some("dev1"));
    assert_eq!(saved[0].get("name").unwrap().as_str(), Some("Shape Phone"));
    assert_eq!(
        saved[0].get("address").unwrap().as_str(),
        Some("192.0.2.20:8765")
    );
    assert!(saved[0].get("active").unwrap().as_bool().is_some());

    // /api/devices?timeout=... always returns a devices array (+ optional error).
    let r = http_request(
        port,
        "GET",
        "/api/devices?timeout=1ms",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    let dev_resp = r.json();
    assert!(matches!(dev_resp.get("devices").unwrap(), Value::Array(_)));
    if let Some(err) = dev_resp.get("error") {
        assert!(err.as_str().is_some());
    }

    // /api/logs array entries have time/level/message read by renderLogs.
    let r = http_request(
        port,
        "POST",
        "/api/gain",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"gain":1.25}"#),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.json().get("ok").unwrap().as_bool(), Some(true));
    let r = http_request(port, "GET", "/api/logs", &[("Authorization", &auth)], None);
    assert_eq!(r.status, 200);
    let logs = as_array(&r.json()).to_vec();
    let last = logs.last().expect("log entry");
    assert!(last.get("time").unwrap().as_str().is_some());
    assert!(last.get("level").unwrap().as_str().is_some());
    assert!(last.get("message").unwrap().as_str().is_some());

    // /api/autostart files read by renderSettings.
    let r = http_request(
        port,
        "GET",
        "/api/autostart",
        &[("Authorization", &auth)],
        None,
    );
    assert_eq!(r.status, 200);
    let at = r.json();
    assert!(at.get("enabled").unwrap().as_bool().is_some());
    assert!(at.get("layer").unwrap().as_str().is_some());
    assert!(at.get("detected").unwrap().as_str().is_some());
    assert!(at.get("path").unwrap().as_str().is_some());
    assert!(at.get("exec").unwrap().as_str().is_some());
    assert!(at.get("up_to_date").unwrap().as_bool().is_some());

    // Mutating endpoint shapes the UI reads: ok booleans and error strings.
    for (path, body) in [
        ("/api/mute", br#"{"mute":false}"#.as_slice()),
        ("/api/disconnect", b"{}".as_slice()),
    ] {
        let r = http_request(
            port,
            "POST",
            path,
            &[
                ("Authorization", &auth),
                ("Content-Type", "application/json"),
            ],
            Some(body),
        );
        assert_eq!(r.status, 200, "{path}");
        assert_eq!(r.json().get("ok").unwrap().as_bool(), Some(true));
    }
    let r = http_request(
        port,
        "POST",
        "/api/pair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"adb:SER1","code":"123456"}"#),
    );
    assert_eq!(r.status, 400);
    assert!(r.json().get("error").unwrap().as_str().is_some());
    let r = http_request(
        port,
        "POST",
        "/api/unpair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"192.0.2.99:8765"}"#),
    );
    assert_eq!(r.status, 400);
    assert!(r.json().get("error").unwrap().as_str().is_some());
    handle.stop();

    // Connect error shape with no saved device (avoid spawning a stream).
    let (_d2, handle2, port2) = start_test_server(base_cfg(), TOKEN);
    let r = http_request(
        port2,
        "POST",
        "/api/connect",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":""}"#),
    );
    assert_eq!(r.status, 400);
    assert!(r.json().get("error").unwrap().as_str().is_some());
    let r = http_request(
        port2,
        "POST",
        "/api/pair",
        &[
            ("Authorization", &auth),
            ("Content-Type", "application/json"),
        ],
        Some(br#"{"target":"","code":"123456"}"#),
    );
    assert_eq!(r.status, 400);
    assert!(r.json().get("error").unwrap().as_str().is_some());
    handle2.stop();
    drop(env);
}

#[test]
fn web_no_open_escapes_unsafe_token_and_exchange_succeeds() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let env = EnvGuard::new("web-cli-escape");
    // Non-URL-safe dummy token: '+' '&' '=' space and '%'.
    let token = "tok+&= space%0123456789abcdefghijklmnop";
    let encoded = "tok%2B%26%3D+space%250123456789abcdefghijklmnop";
    let (handle, port) = {
        let (_d, handle, port) = start_test_server(base_cfg(), token);
        (handle, port)
    };

    let config_dir = env.config_dir();
    fs::create_dir_all(&config_dir).unwrap();
    fs::write(
        config_dir.join("config.toml"),
        format!(
            "[audio]\n  source_name = \"sawt-plus-r3-web\"\n  description = \"Sawt+ R3 Web\"\n[daemon]\n  web_addr = \"127.0.0.1:{port}\"\n  auto_connect = false\n  launch_app = false\n  reconnect = false\n[ui]\n  theme = \"auto\"\n"
        ),
    )
    .unwrap();
    fs::write(config_dir.join("api.token"), format!("{token}\n")).unwrap();

    let out = Command::new(env!("CARGO_BIN_EXE_sawt"))
        .args(["web", "--no-open"])
        .env_clear()
        .env("PATH", env.tmp.path.join("bin"))
        .env("HOME", env.tmp.path.join("home"))
        .env("XDG_CONFIG_HOME", env.tmp.path.join("cfg"))
        .env("XDG_RUNTIME_DIR", env.tmp.path.join("rt"))
        .env("TZ", "UTC")
        .env("SAWT_NO_AUTOSTART", "1")
        .output()
        .expect("run sawt web --no-open");
    assert!(
        out.status.success(),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let printed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let expected = format!("http://127.0.0.1:{port}/?token={encoded}");
    assert_eq!(printed, expected);
    // Exchange the exact escaped URL token for the cookie.
    let r = http_request(
        port,
        "GET",
        &format!("/?token={encoded}&lang=ar"),
        &[],
        None,
    );
    assert_eq!(r.status, 303);
    assert_eq!(r.header("location"), Some("/?lang=ar"));
    assert_eq!(
        r.header("set-cookie"),
        Some(format!("sawt_api={token}; Path=/; HttpOnly; SameSite=Strict").as_str())
    );
    handle.stop();
    drop(env);
}
