//! Deterministic transport-preference transition matrix with a fake-adb
//! script/TCP stream and a local TLS mock phone. No physical phone or host
//! daemon is touched.

mod common;

use common::{free_local_port, generate_cert, FakeSink, TempDir};
use sawt_rust::audio::AudioSink;
use sawt_rust::daemon::{Daemon, DaemonOptions, State};
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const SERIAL: &str = "SERIALP";
const TOKEN: &str = "tok-saved-wifi";
const CELL_TIMEOUT: Duration = Duration::from_secs(3);
static TEST_LOCK: Mutex<()> = Mutex::new(());

const FAKE_ADB: &str = r#"#!/usr/bin/env python3
import os, sys, time
d = os.environ["FAKE_ADB_DIR"]
args = sys.argv[1:]
with open(os.path.join(d, "adb.log"), "a", encoding="utf-8") as f:
    f.write(" ".join(args) + "\n")
def state():
    try:
        with open(os.path.join(d, "state"), "r", encoding="utf-8") as f:
            return f.read().strip()
    except Exception:
        return "absent"
serial = os.environ.get("FAKE_ADB_SERIAL", "SERIALP")
if "track-devices" in args:
    last = None
    try:
        while True:
            st = state()
            if st == "present":
                payload = serial + "\tdevice\n"
            elif st == "unauthorized":
                payload = serial + "\tunauthorized\n"
            else:
                payload = ""
            if payload != last:
                sys.stdout.write("%04x" % len(payload) + payload)
                sys.stdout.flush()
                last = payload
            time.sleep(0.03)
    except BrokenPipeError:
        pass
    sys.exit(0)
if "wait-for-device" in args:
    while state() != "present":
        time.sleep(0.03)
    sys.exit(0)
if "devices" in args:
    print("List of devices attached")
    st = state()
    if st == "present":
        print(serial + "\tdevice product:x model:FakeModel device:y transport_id:1")
    elif st == "unauthorized":
        print(serial + "\tunauthorized product:x model:FakeModel device:y transport_id:1")
    sys.exit(0)
if "forward" in args and "--remove" in args:
    sys.exit(0)
if "forward" in args:
    with open(os.path.join(d, "port"), "r", encoding="utf-8") as f:
        print(f.read().strip())
    sys.exit(0)
if "dumpsys" in args:
    print("android.permission.RECORD_AUDIO: granted=true")
    print("android.permission.POST_NOTIFICATIONS: granted=true")
    sys.exit(0)
if "pidof" in args:
    print("1234")
    sys.exit(0)
sys.exit(0)
"#;

struct FakeAdb {
    present: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    tokens: Arc<Mutex<Vec<String>>>,
    accept_thread: Option<thread::JoinHandle<()>>,
}

impl FakeAdb {
    fn new(dir: &Path) -> Self {
        fs::create_dir_all(dir).unwrap();
        let script = dir.join("adb");
        fs::write(&script, FAKE_ADB).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        fs::write(dir.join("port"), format!("{port}\n")).unwrap();
        let _ = port;
        fs::write(dir.join("state"), "absent\n").unwrap();
        let present = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let tokens = Arc::new(Mutex::new(Vec::new()));
        let p = Arc::clone(&present);
        let s = Arc::clone(&stop);
        let tk = Arc::clone(&tokens);
        let accept_thread = thread::spawn(move || {
            while !s.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((conn, _)) => {
                        let p2 = Arc::clone(&p);
                        let s2 = Arc::clone(&s);
                        let tk2 = Arc::clone(&tk);
                        thread::spawn(move || handle_adb_conn(conn, p2, s2, tk2));
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            present,
            stop,
            tokens,
            accept_thread: Some(accept_thread),
        }
    }
}

impl Drop for FakeAdb {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(t) = self.accept_thread.take() {
            let _ = t.join();
        }
    }
}

fn handle_adb_conn(
    mut conn: TcpStream,
    present: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    tokens: Arc<Mutex<Vec<String>>>,
) {
    if !present.load(Ordering::SeqCst) {
        return;
    }
    let _ = conn.set_read_timeout(Some(Duration::from_millis(50)));
    let mut line = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        let mut b = [0u8; 1];
        match conn.read(&mut b) {
            Ok(1) => {
                line.push(b[0]);
                if b[0] == b'\n' {
                    break;
                }
            }
            Ok(_) => break,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut => {}
            Err(_) => return,
        }
    }
    if !line.is_empty() {
        tokens
            .lock()
            .unwrap()
            .push(String::from_utf8_lossy(&line).trim().to_string());
    }
    let _ = conn.set_write_timeout(Some(Duration::from_millis(100)));
    let frame = vec![0x41u8; 1920];
    while present.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
        if conn.write_all(&frame).is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[allow(clippy::zombie_processes)]
fn start_phone_at(dir: &Path, cert: &Path, key: &Path, port: u16) -> (Child, std::path::PathBuf) {
    fs::create_dir_all(dir).unwrap();
    let port_file = dir.join("phone-port.txt");
    let events = dir.join("phone-events.jsonl");
    let _ = fs::remove_file(&port_file);
    let _ = fs::remove_file(&events);
    let script = format!("{}/tests/mock_phone.py", env!("CARGO_MANIFEST_DIR"));
    let mut cmd = Command::new("python3");
    cmd.arg(script)
        .args([
            "--cert",
            cert.to_str().unwrap(),
            "--key",
            key.to_str().unwrap(),
            "--port-file",
            port_file.to_str().unwrap(),
            "--port",
            &port.to_string(),
            "--events",
            events.to_str().unwrap(),
            "--mode",
            "stream",
            "--expected-token",
            TOKEN,
            "--name",
            "Fake Phone",
            "--id",
            "fake-id",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let child = cmd.spawn().expect("spawn mock phone");
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Ok(text) = fs::read_to_string(&port_file) {
            if text.trim() == port.to_string() {
                thread::sleep(Duration::from_millis(40));
                return (child, events);
            }
        }
        thread::sleep(Duration::from_millis(15));
    }
    panic!("mock phone did not start on port {port}");
}

fn kill_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn write_config(dir: &Path, wifi_port: u16, fp: &str, mode: &str) {
    let cfg_dir = dir.join("cfg/sawt-plus");
    fs::create_dir_all(&cfg_dir).unwrap();
    let text = format!(
        "[audio]\n  source_name = \"fake-transport-sink\"\n[daemon]\n  web_addr = \"127.0.0.1:1\"\n  auto_connect = true\n  auto_transport = \"{mode}\"\n  launch_app = true\n  reconnect = true\n[ui]\n  theme = \"auto\"\n[[devices]]\n  id = \"fake-id\"\n  name = \"Fake Phone\"\n  address = \"127.0.0.1:{wifi_port}\"\n  token = \"{TOKEN}\"\n  cert_sha256 = \"{fp}\"\n"
    );
    fs::write(cfg_dir.join("config.toml"), text).unwrap();
}

fn set_state(adb_dir: &Path, adb: &FakeAdb, present: bool) {
    adb.present.store(present, Ordering::SeqCst);
    fs::write(
        adb_dir.join("state"),
        if present { "present\n" } else { "absent\n" },
    )
    .unwrap();
}

fn wait_transport_frames(
    d: &Daemon,
    baseline_frames: u64,
    transport: &str,
    timeout: Duration,
) -> Option<Duration> {
    let start = Instant::now();
    let deadline = start + timeout;
    while Instant::now() < deadline {
        let st = d.status();
        if st.transport == transport && st.state == State::Streaming && st.frames > baseline_frames
        {
            return Some(start.elapsed());
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

fn wait_until_duration<F: FnMut() -> bool>(timeout: Duration, mut f: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }
    f()
}

fn wait_any_stream(d: &Daemon, timeout: Duration) -> Option<(String, Duration)> {
    let start = Instant::now();
    let deadline = start + timeout;
    while Instant::now() < deadline {
        let st = d.status();
        if st.state == State::Streaming && st.frames > 0 {
            return Some((st.transport.clone(), start.elapsed()));
        }
        thread::sleep(Duration::from_millis(10));
    }
    None
}

struct CellResult {
    mode: &'static str,
    scenario: &'static str,
    value: String,
    ok: bool,
    detail: String,
}

fn fmt_ms(d: Option<Duration>) -> String {
    match d {
        Some(d) => format!("{}ms", d.as_millis()),
        None => "timeout".to_string(),
    }
}

fn run_cell(mode: &'static str, scenario: &'static str) -> CellResult {
    let tmp = TempDir::new(&format!("tp-{mode}-{scenario}"));
    let cert_dir = tmp.path.join("cert");
    fs::create_dir_all(&cert_dir).unwrap();
    let (cert, key, fp) = generate_cert(&cert_dir);

    let adb_dir = tmp.path.join("adb");
    let adb = FakeAdb::new(&adb_dir);
    std::env::set_var("FAKE_ADB_DIR", &adb_dir);
    std::env::set_var("FAKE_ADB_SERIAL", SERIAL);
    let orig_path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{orig_path}", adb_dir.to_string_lossy()));
    std::env::set_var("XDG_CONFIG_HOME", tmp.path.join("cfg"));

    let wifi_port = free_local_port();
    write_config(&tmp.path, wifi_port, &fp, mode);
    let mut phone: Option<(Child, std::path::PathBuf)> = None;
    let mut start_phone = |want: bool| {
        if want {
            phone = Some(start_phone_at(
                &tmp.path.join("phone"),
                &cert,
                &key,
                wifi_port,
            ));
        }
    };

    let cfg = sawt_rust::config::load().unwrap();
    let sink = FakeSink::new("fake-transport-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: true,
            source: Some(sink.clone() as Arc<dyn AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );

    let mut detail = String::new();
    let (value, ok) = match scenario {
        "start_cable" => {
            set_state(&adb_dir, &adb, true);
            start_phone(true);
            let t0 = Instant::now();
            d.start_auto_connect();
            let expected = if mode == "wifi" { "wifi" } else { "adb" };
            if let Some(ms) = wait_transport_frames(&d, 0, expected, CELL_TIMEOUT) {
                detail = format!("expected {expected}");
                (format!("{expected} {}", fmt_ms(Some(ms))), true)
            } else {
                let got = d.status();
                let first = wait_any_stream(&d, Duration::from_millis(100)).map(|x| x.0);
                detail = format!(
                    "expected {expected}, first={} state={:?} addr={} err={}",
                    first.unwrap_or_else(|| "none".into()),
                    got.state,
                    got.address,
                    got.error
                );
                let ms = t0.elapsed();
                (format!("{} timeout({}ms)", expected, ms.as_millis()), false)
            }
        }
        "unplug_to_wifi" => {
            set_state(&adb_dir, &adb, true);
            start_phone(true);
            if mode == "wifi" {
                d.start_auto_connect();
                if wait_transport_frames(&d, 0, "wifi", CELL_TIMEOUT).is_none() {
                    (("wifi start timeout".to_string()), false)
                } else {
                    let before = d.status().frames;
                    set_state(&adb_dir, &adb, false);
                    thread::sleep(Duration::from_millis(350));
                    let st = d.status();
                    let ok = st.transport == "wifi"
                        && st.state == State::Streaming
                        && st.frames > before;
                    (format!("wifi stays ({}ms)", if ok { 0 } else { -1 }), ok)
                }
            } else {
                // Establish the ADB stream as the pre-transition state.
                d.start_stream(&format!("adb:{SERIAL}")).unwrap();
                if wait_transport_frames(&d, 0, "adb", CELL_TIMEOUT).is_none() {
                    (("adb start timeout".to_string()), false)
                } else {
                    let before = d.status().frames;
                    let sub = d.subscribe();
                    set_state(&adb_dir, &adb, false);
                    if let Some(ms) = wait_transport_frames(&d, before, "wifi", CELL_TIMEOUT) {
                        let mut saw_reconnecting_event = false;
                        while let Ok(ev) = sub.try_recv() {
                            if ev.status.state == State::Reconnecting {
                                saw_reconnecting_event = true;
                            }
                        }
                        let events_path = phone.as_ref().map(|(_, p)| p.clone()).unwrap();
                        let evs: Vec<sawt_rust::json::Value> = fs::read_to_string(&events_path)
                            .unwrap_or_default()
                            .lines()
                            .filter_map(|l| sawt_rust::json::parse(l).ok())
                            .collect();
                        let hello_ok = evs.iter().any(|e| {
                            e.get("event").and_then(|v| v.as_str()) == Some("hello")
                                && e.get("token_ok").and_then(|v| v.as_bool()) == Some(true)
                        });
                        let paired = evs
                            .iter()
                            .any(|e| e.get("event").and_then(|v| v.as_str()) == Some("pair"));
                        let cfg = d.config();
                        let saved_same = cfg.devices.len() == 1
                            && cfg.devices[0].token == TOKEN
                            && cfg.devices[0].address.ends_with(&wifi_port.to_string());
                        let cleanup = wait_until_duration(Duration::from_millis(600), || {
                            fs::read_to_string(adb_dir.join("adb.log"))
                                .unwrap_or_default()
                                .contains("forward --remove")
                        });
                        let ok =
                            hello_ok && !paired && saved_same && cleanup && saw_reconnecting_event;
                        detail = format!(
                            "fallback saved-credentials-only; hello_ok={hello_ok} paired={paired} saved_same={saved_same} forward_cleaned={cleanup} reconnect_event={saw_reconnecting_event}"
                        );
                        (fmt_ms(Some(ms)), ok)
                    } else {
                        let st = d.status();
                        detail = format!(
                            "state={:?} transport={} err={} logs={:?}",
                            st.state,
                            st.transport,
                            st.error,
                            d.logs()
                                .iter()
                                .rev()
                                .take(5)
                                .map(|l| l.message.clone())
                                .collect::<Vec<_>>()
                        );
                        ("timeout".to_string(), false)
                    }
                }
            }
        }
        "replug_to_usb" => {
            set_state(&adb_dir, &adb, false);
            start_phone(true);
            d.start_auto_connect();
            if wait_transport_frames(&d, 0, "wifi", CELL_TIMEOUT).is_none() {
                let st = d.status();
                detail = format!(
                    "wifi pre-state failed: state={:?} err={}",
                    st.state, st.error
                );
                ("wifi start timeout".to_string(), false)
            } else if mode == "wifi" {
                let before = d.status().frames;
                set_state(&adb_dir, &adb, true);
                thread::sleep(Duration::from_millis(500));
                let st = d.status();
                let ok =
                    st.transport == "wifi" && st.frames > before && st.state == State::Streaming;
                (
                    if ok {
                        "wifi stays".to_string()
                    } else {
                        format!("switched to {}", st.transport)
                    },
                    ok,
                )
            } else {
                let before = d.status().frames;
                set_state(&adb_dir, &adb, true);
                if let Some(ms) = wait_transport_frames(&d, before, "adb", CELL_TIMEOUT) {
                    thread::sleep(Duration::from_millis(250));
                    let tokens = adb.tokens.lock().unwrap().clone();
                    let single = tokens.len() == 1 && tokens[0] == format!("TOKEN {TOKEN}");
                    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
                    detail = format!(
                        "USB takeover; tokens={tokens:?} single_stream={single} logs={logs:?}"
                    );
                    (fmt_ms(Some(ms)), single)
                } else {
                    let st = d.status();
                    detail = format!(
                        "state={:?} transport={} err={}",
                        st.state, st.transport, st.error
                    );
                    ("timeout".to_string(), false)
                }
            }
        }
        "wifi_unavailable_then_enabled" => {
            set_state(&adb_dir, &adb, true);
            // Wi-Fi port is closed (phone app service not running).
            if mode == "wifi" {
                d.start_auto_connect();
                thread::sleep(Duration::from_millis(600));
                let st = d.status();
                let calm = st.state != State::Error || st.error.is_empty();
                let before = st.frames;
                start_phone(true);
                if let Some(ms) = wait_transport_frames(&d, before, "wifi", CELL_TIMEOUT) {
                    detail = format!("calm_before={calm} initial_state={:?}", st.state);
                    (fmt_ms(Some(ms)), true)
                } else {
                    detail = format!("calm_before={calm} state={:?} err={}", st.state, st.error);
                    ("timeout".to_string(), false)
                }
            } else {
                d.start_auto_connect();
                if wait_transport_frames(&d, 0, "adb", CELL_TIMEOUT).is_none() {
                    (("adb start timeout".to_string()), false)
                } else {
                    set_state(&adb_dir, &adb, false);
                    let mut saw_error = false;
                    let mut states = Vec::new();
                    for _ in 0..12 {
                        thread::sleep(Duration::from_millis(50));
                        let st = d.status();
                        if st.state == State::Error && !st.error.is_empty() {
                            saw_error = true;
                        }
                        states.push(format!("{:?}", st.state));
                    }
                    let resuming = saw_error || !states.contains(&"Reconnecting".to_string());
                    let before = d.status().frames;
                    start_phone(true);
                    if let Some(ms) = wait_transport_frames(&d, before, "wifi", CELL_TIMEOUT) {
                        detail = format!("calm={}", !saw_error);
                        (fmt_ms(Some(ms)), !resuming && !saw_error)
                    } else {
                        let st = d.status();
                        detail = format!(
                            "calm={} states={:?} final={:?} err={}",
                            !saw_error, states, st.state, st.error
                        );
                        ("timeout".to_string(), false)
                    }
                }
            }
        }
        "start_no_cable_wifi" => {
            set_state(&adb_dir, &adb, false);
            start_phone(true);
            d.start_auto_connect();
            if let Some(ms) = wait_transport_frames(&d, 0, "wifi", CELL_TIMEOUT) {
                (fmt_ms(Some(ms)), true)
            } else {
                let st = d.status();
                detail = format!("state={:?} err={}", st.state, st.error);
                ("timeout".to_string(), false)
            }
        }
        _ => unreachable!(),
    };

    d.shutdown();
    if let Some((mut child, _)) = phone.take() {
        kill_child(&mut child);
    }
    CellResult {
        mode,
        scenario,
        value,
        ok,
        detail,
    }
}

#[test]
fn transport_preference_transition_matrix() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let scenarios = [
        "start_cable",
        "unplug_to_wifi",
        "replug_to_usb",
        "wifi_unavailable_then_enabled",
        "start_no_cable_wifi",
    ];
    let mut results = Vec::new();
    for mode in ["auto", "usb", "wifi"] {
        for scenario in scenarios {
            let r = run_cell(mode, scenario);
            println!(
                "MATRIX mode={} scenario={} value={} ok={} detail={}",
                r.mode, r.scenario, r.value, r.ok, r.detail
            );
            results.push(r);
        }
    }
    let failed: Vec<_> = results
        .iter()
        .filter(|r| !r.ok)
        .map(|r| format!("{}:{}={}", r.mode, r.scenario, r.value))
        .collect();
    assert!(failed.is_empty(), "transport matrix failures: {failed:?}");
}

#[test]
fn explicit_disconnect_and_cable_flicker_do_not_flap() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("tp-flicker");
    let cert_dir = tmp.path.join("cert");
    fs::create_dir_all(&cert_dir).unwrap();
    let (cert, key, fp) = generate_cert(&cert_dir);
    let adb_dir = tmp.path.join("adb");
    let adb = FakeAdb::new(&adb_dir);
    let orig_path = std::env::var("PATH").unwrap_or_default();
    std::env::set_var("PATH", format!("{}:{orig_path}", adb_dir.to_string_lossy()));
    std::env::set_var("FAKE_ADB_DIR", &adb_dir);
    std::env::set_var("FAKE_ADB_SERIAL", SERIAL);
    std::env::set_var("XDG_CONFIG_HOME", tmp.path.join("cfg"));
    let wifi_port = free_local_port();
    write_config(&tmp.path, wifi_port, &fp, "auto");
    let (mut phone, _events) = start_phone_at(&tmp.path.join("phone"), &cert, &key, wifi_port);
    let cfg = sawt_rust::config::load().unwrap();
    let sink = FakeSink::new("fake-transport-sink");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: true,
            source: Some(sink.clone() as Arc<dyn AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    set_state(&adb_dir, &adb, true);
    d.start_auto_connect();
    assert!(
        wait_transport_frames(&d, 0, "adb", CELL_TIMEOUT).is_some(),
        "startup ADB failed: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );

    // Brief cable flicker below the fallback debounce must not switch to Wi-Fi.
    for _ in 0..4 {
        set_state(&adb_dir, &adb, false);
        thread::sleep(Duration::from_millis(60));
        set_state(&adb_dir, &adb, true);
        thread::sleep(Duration::from_millis(90));
    }
    let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
    assert!(
        !logs.iter().any(|m| m.contains("switching to saved Wi-Fi")),
        "flicker caused a Wi-Fi fallback: {logs:?}"
    );
    let before = d.status().frames;
    assert!(
        wait_transport_frames(&d, before, "adb", CELL_TIMEOUT).is_some(),
        "ADB did not recover after flicker: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );

    // Explicit user disconnect stays disconnected (no automatic fallback).
    d.disconnect_user();
    let frames_at_disconnect = d.status().frames;
    thread::sleep(Duration::from_millis(700));
    let st = d.status();
    assert_eq!(st.state, State::Idle);
    assert_eq!(
        st.transport, "adb",
        "user disconnect must not switch transports"
    );
    assert_eq!(
        st.frames, frames_at_disconnect,
        "unexpected frames after user disconnect"
    );
    let frames_after_disconnect = st.frames;

    // A fresh physical plug event clears the explicit disconnect and reconnects.
    set_state(&adb_dir, &adb, false);
    thread::sleep(Duration::from_millis(250));
    set_state(&adb_dir, &adb, true);
    assert!(
        wait_transport_frames(&d, frames_after_disconnect, "adb", CELL_TIMEOUT).is_some(),
        "fresh cable event did not reconnect: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    d.shutdown();
    kill_child(&mut phone);
}
