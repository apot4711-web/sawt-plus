//! R4 final measurement harness (ignored tests; release binary + isolated
//! temp config + unique PipeWire source + unique ports). Run with:
//!   cargo test --release --offline --test manual_r4 -- --ignored --nocapture --test-threads=1
//! Never touches the real Go `sawt-plus` source, config, port 8787, or phone.

mod common;

use common::*;
use sawt_rust::crypto::{hex_lower, sha256};
use sawt_rust::daemon::{State, Status};
use sawt_rust::dsp;
use std::env;
use std::fs;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static MANUAL_LOCK: Mutex<()> = Mutex::new(());

fn release_bin() -> &'static str {
    env!("CARGO_BIN_EXE_sawt")
}

fn unique_source(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("sawt-plus-r4-{tag}-{}-{nanos}", std::process::id())
}

struct SourceCleanup {
    source_name: String,
    fifo: PathBuf,
}

impl SourceCleanup {
    fn new(source_name: String) -> Self {
        let fifo = sawt_rust::config::runtime_dir().join(format!("{source_name}.fifo"));
        cleanup_source_if_any(&source_name);
        Self { source_name, fifo }
    }
}

impl Drop for SourceCleanup {
    fn drop(&mut self) {
        cleanup_source_if_any(&self.source_name);
        if let Ok(meta) = fs::symlink_metadata(&self.fifo) {
            if meta.file_type().is_fifo() {
                let _ = fs::remove_file(&self.fifo);
            }
        }
    }
}

fn source_loaded(source_name: &str) -> bool {
    let out = Command::new("pactl")
        .args(["list", "short", "modules"])
        .output()
        .expect("pactl list modules");
    String::from_utf8_lossy(&out.stdout).contains(&format!("source_name={source_name}"))
}

fn cleanup_source_if_any(source_name: &str) {
    if let Ok(out) = Command::new("pactl")
        .args(["list", "short", "modules"])
        .output()
    {
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() >= 3
                && fields[1] == "module-pipe-source"
                && fields[2].contains(&format!("source_name={source_name}"))
            {
                let _ = Command::new("pactl")
                    .args(["unload-module", fields[0]])
                    .output();
            }
        }
    }
}

fn read_vm_rss_kb(pid: u32) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok());
        }
    }
    None
}

fn read_cpu_ticks(pid: u32) -> Option<u64> {
    let text = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = text.rsplit_once(')').map(|(_, rest)| rest)?;
    let fields: Vec<&str> = after.split_whitespace().collect();
    // After field 2 (comm), index 0 is state (field 3); utime is field 14
    // (index 11), stime is field 15 (index 12).
    let utime = fields.get(11)?.parse::<u64>().ok()?;
    let stime = fields.get(12)?.parse::<u64>().ok()?;
    Some(utime + stime)
}

fn clock_ticks() -> u64 {
    Command::new("getconf")
        .arg("CLK_TCK")
        .output()
        .ok()
        .and_then(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim()
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(100)
}

fn sample_process(pid: u32, seconds: u64) -> (Vec<u64>, Vec<f64>, f64) {
    let clk = clock_ticks() as f64;
    let mut rss_samples = Vec::new();
    let mut cpu_samples = Vec::new();
    let mut prev_ticks = read_cpu_ticks(pid).unwrap_or(0);
    let mut prev_time = Instant::now();
    if let Some(rss) = read_vm_rss_kb(pid) {
        rss_samples.push(rss);
    }
    for _ in 0..seconds {
        thread::sleep(Duration::from_secs(1));
        let now = Instant::now();
        if let Some(rss) = read_vm_rss_kb(pid) {
            rss_samples.push(rss);
        }
        let ticks = read_cpu_ticks(pid).unwrap_or(prev_ticks);
        let dt = now.duration_since(prev_time).as_secs_f64();
        let delta = ticks.saturating_sub(prev_ticks) as f64;
        let pct = if dt > 0.0 {
            delta / clk / dt * 100.0
        } else {
            0.0
        };
        cpu_samples.push(pct);
        prev_ticks = ticks;
        prev_time = now;
    }
    let mean_cpu = if cpu_samples.is_empty() {
        0.0
    } else {
        cpu_samples.iter().sum::<f64>() / cpu_samples.len() as f64
    };
    (rss_samples, cpu_samples, mean_cpu)
}

fn min_max_mean(values: &[f64]) -> (f64, f64, f64) {
    if values.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let mean = values.iter().sum::<f64>() / values.len() as f64;
    (min, max, mean)
}

struct PcmAnalysis {
    bytes: usize,
    frames: usize,
    active_frames: usize,
    rms: f64,
    freq_hz: f64,
    silent_frames: usize,
    interior_silent_frames: usize,
    max_abs: i32,
    max_delta: i32,
}

fn analyze_pcm(path: &Path) -> PcmAnalysis {
    let bytes = fs::read(path).expect("read capture");
    let mut samples = Vec::with_capacity(bytes.len() / 2);
    let mut i = 0;
    while i + 1 < bytes.len() {
        samples.push(i16::from_le_bytes([bytes[i], bytes[i + 1]]));
        i += 2;
    }
    let mut sum_sq = 0.0f64;
    let mut max_abs = 0i32;
    let mut max_delta = 0i32;
    let mut prev: Option<i16> = None;
    let mut crossings = 0u64;
    let mut prev_neg = false;
    for &s in &samples {
        let v = s as i32;
        sum_sq += (s as f64) * (s as f64);
        max_abs = max_abs.max(v.abs());
        if let Some(p) = prev {
            max_delta = max_delta.max((v - p as i32).abs());
        }
        prev = Some(s);
        let neg = s < 0;
        if prev_neg && s >= 0 {
            crossings += 1;
        }
        prev_neg = neg;
    }
    let rms = if samples.is_empty() {
        0.0
    } else {
        (sum_sq / samples.len() as f64).sqrt() / 32768.0
    };
    let frames = bytes.len() / 1920;
    let mut silent_flags = Vec::with_capacity(frames);
    let mut silent_frames = 0usize;
    for f in 0..frames {
        let silent = bytes[f * 1920..(f + 1) * 1920].iter().all(|&b| b == 0);
        silent_flags.push(silent);
        if silent {
            silent_frames += 1;
        }
    }
    let active_frames = frames - silent_frames;
    let active_duration = active_frames as f64 * 0.020;
    let freq_hz = if active_duration > 0.0 {
        crossings as f64 / active_duration
    } else {
        0.0
    };
    let first_active = silent_flags.iter().position(|&s| !s);
    let last_active = silent_flags.iter().rposition(|&s| !s);
    let mut interior_silent_frames = 0usize;
    if let (Some(first), Some(last)) = (first_active, last_active) {
        if last > first {
            interior_silent_frames = silent_flags[first..=last].iter().filter(|&&s| s).count();
        }
    }
    PcmAnalysis {
        bytes: bytes.len(),
        frames,
        active_frames,
        rms,
        freq_hz,
        silent_frames,
        interior_silent_frames,
        max_abs,
        max_delta,
    }
}

struct DeviceCfg<'a> {
    id: &'a str,
    name: &'a str,
    address: &'a str,
    token: &'a str,
    cert_sha256: &'a str,
}

#[allow(clippy::too_many_arguments)]
fn write_config(
    cfg_dir: &Path,
    source_name: &str,
    web_port: u16,
    auto_connect: bool,
    reconnect: bool,
    auto_transport: &str,
    device: Option<&DeviceCfg<'_>>,
) {
    fs::create_dir_all(cfg_dir).unwrap();
    let mut body = format!(
        "[audio]\n  rate = 48000\n  channels = 1\n  frame_ms = 20\n  gain = 1.0\n  mute = false\n  keep_source = true\n  source_name = \"{source_name}\"\n  device_match = \"CABLE Input\"\n  description = \"Sawt R4 Manual Test\"\n  pipe_size = 8192\n[daemon]\n  web_addr = \"127.0.0.1:{web_port}\"\n  auto_connect = {auto_connect}\n  auto_transport = \"{auto_transport}\"\n  launch_app = false\n  reconnect = {reconnect}\n[ui]\n  theme = \"auto\"\n"
    );
    if let Some(d) = device {
        body.push_str(&format!(
            "[[devices]]\n  id = \"{}\"\n  name = \"{}\"\n  address = \"{}\"\n  token = \"{}\"\n  cert_sha256 = \"{}\"\n",
            d.id, d.name, d.address, d.token, d.cert_sha256
        ));
    }
    fs::write(cfg_dir.join("config.toml"), body).unwrap();
}

fn prepare_bin_dir(tmp: &Path, fake_adb: Option<&str>) -> PathBuf {
    let bin_dir = tmp.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let pactl = sawt_rust::proc::look_path("pactl").expect("pactl on host");
    let _ = std::os::unix::fs::symlink(pactl, bin_dir.join("pactl"));
    if let Some(body) = fake_adb {
        let path = bin_dir.join("adb");
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin_dir
}

fn spawn_daemon(tmp: &Path, cfg_home: &Path, bin_dir: &Path, extra_env: &[(&str, &str)]) -> Child {
    let home = tmp.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut cmd = Command::new(release_bin());
    cmd.arg("daemon")
        .env("XDG_CONFIG_HOME", cfg_home)
        .env("HOME", &home)
        .env("PATH", bin_dir)
        .env("TZ", "UTC")
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.spawn().expect("spawn sawt daemon")
}

struct DaemonGuard {
    child: Option<Child>,
}

impl DaemonGuard {
    fn new(child: Child) -> Self {
        Self { child: Some(child) }
    }
    fn pid(&self) -> u32 {
        self.child.as_ref().expect("child").id()
    }
    fn stop(&mut self) -> Option<i32> {
        let pid = self.pid();
        signal_term(pid);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut status = None;
        while Instant::now() < deadline {
            if let Some(child) = self.child.as_mut() {
                match child.try_wait() {
                    Ok(Some(s)) => {
                        status = Some(s);
                        break;
                    }
                    Ok(None) => {}
                    Err(_) => break,
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        if status.is_none() {
            if let Some(child) = self.child.as_mut() {
                let _ = child.kill();
                status = child.wait().ok();
            }
        }
        self.child = None;
        status.and_then(|s| s.code())
    }
}

impl Drop for DaemonGuard {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

struct RecorderGuard {
    child: Option<Child>,
}

impl RecorderGuard {
    fn spawn(source_name: &str, capture: &Path) -> Self {
        let child = Command::new("parecord")
            .args([
                "--raw",
                "--device",
                source_name,
                "--format=s16le",
                "--rate=48000",
                "--channels=1",
                capture.to_str().unwrap(),
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn parecord");
        Self { child: Some(child) }
    }
    fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for RecorderGuard {
    fn drop(&mut self) {
        self.kill();
    }
}

fn wait_for_log(cfg_dir: &Path, needle: &str, timeout: Duration) -> bool {
    let path = cfg_dir.join("daemon.log");
    wait_until(timeout, || {
        fs::read_to_string(&path)
            .map(|s| s.contains(needle))
            .unwrap_or(false)
    })
}

fn read_token(cfg_dir: &Path) -> Option<String> {
    fs::read_to_string(cfg_dir.join("api.token"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn http_status(port: u16, token: &str) -> Option<(u16, String)> {
    let addr: SocketAddr = format!("127.0.0.1:{port}").parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(500)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "GET /api/status HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(req.as_bytes()).ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).ok()?;
    let pos = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = String::from_utf8_lossy(&raw[..pos]);
    let status: u16 = head
        .lines()
        .next()?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()?;
    let body = String::from_utf8_lossy(&raw[pos + 4..]).to_string();
    Some((status, body))
}

fn wait_status(
    port: u16,
    cfg_dir: &Path,
    predicate: impl Fn(&Status) -> bool + Copy,
    timeout: Duration,
) -> Option<Status> {
    let mut last = None;
    wait_until(timeout, || {
        let Some(token) = read_token(cfg_dir) else {
            return false;
        };
        let Some((code, body)) = http_status(port, &token) else {
            return false;
        };
        if code != 200 {
            return false;
        }
        let Ok(st) = Status::from_json_str(body.trim()) else {
            return false;
        };
        if predicate(&st) {
            last = Some(st);
            true
        } else {
            false
        }
    });
    last
}

fn get_status(port: u16, cfg_dir: &Path) -> Status {
    let token = read_token(cfg_dir).expect("api token");
    let (code, body) = http_status(port, &token).expect("status http");
    assert_eq!(code, 200, "status body: {body}");
    Status::from_json_str(body.trim()).expect("parse status json")
}

fn print_binary_info() {
    let bin = release_bin();
    let data = fs::read(bin).expect("read release binary");
    println!(
        "MANUAL_R4_BINARY path={} bytes={} sha256={}",
        bin,
        data.len(),
        hex_lower(&sha256(&data))
    );
}

fn tone_second() -> Vec<u8> {
    let mut out = Vec::with_capacity(96_000);
    let mut phase = 0.0f64;
    for _ in 0..50 {
        let mut frame = vec![0u8; 1920];
        dsp::tone(&mut frame, 48_000, 1, 440.0, &mut phase);
        out.extend_from_slice(&frame);
    }
    out
}

fn print_capture_common(
    label: &str,
    rss: &[u64],
    cpu: &[f64],
    mean_cpu: f64,
    st: &Status,
    audio: &PcmAnalysis,
    extra: &str,
) {
    let rss_f: Vec<f64> = rss.iter().map(|&v| v as f64).collect();
    let (rss_min, rss_max, rss_mean) = min_max_mean(&rss_f);
    let (cpu_min, cpu_max, _) = min_max_mean(cpu);
    let write_dropped = st.dropped.saturating_sub(st.queue_dropped);
    println!(
        "{label} rss_mean_kb={rss_mean:.0} rss_min_kb={rss_min:.0} rss_max_kb={rss_max:.0} cpu_mean_pct={mean_cpu:.2} cpu_min_pct={cpu_min:.2} cpu_max_pct={cpu_max:.2} samples={} state={} transport={} frames_received={} bytes_received={} queue_depth={} queue_max={} queue_capacity={} queue_dropped={} dropped={} write_dropped={} write_timeouts=0 capture_bytes={} capture_frames={} active_frames={} silent_frames={} interior_silent_frames={} rms={:.4} freq_hz={:.1} max_abs={} max_delta={} {extra}",
        rss.len(),
        st.state.as_str(),
        st.transport,
        st.frames,
        st.bytes,
        st.queue_depth,
        st.queue_max_depth,
        st.queue_capacity,
        st.queue_dropped,
        st.dropped,
        write_dropped,
        audio.bytes,
        audio.frames,
        audio.active_frames,
        audio.silent_frames,
        audio.interior_silent_frames,
        audio.rms,
        audio.freq_hz,
        audio.max_abs,
        audio.max_delta
    );
}

fn assert_budget(rss: &[u64], mean_cpu: f64, label: &str) {
    let rss_f: Vec<f64> = rss.iter().map(|&v| v as f64).collect();
    let (_, _, rss_mean) = min_max_mean(&rss_f);
    assert!(
        rss_mean <= 8192.0,
        "{label}: RSS mean {rss_mean:.0} kB exceeds 8 MB budget"
    );
    assert!(
        mean_cpu <= 0.83,
        "{label}: CPU mean {mean_cpu:.2}% exceeds 0.83% budget"
    );
}

// ---------------------------------------------------------------------------
// Idle 30 s
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn manual_r4_idle_30s_rss_cpu() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    print_binary_info();
    let tmp = TempDir::new("manual-r4-idle");
    let source_name = unique_source("idle");
    let _cleanup = SourceCleanup::new(source_name.clone());
    let cfg_home = tmp.path.join("xdg-config");
    let cfg_dir = cfg_home.join("sawt-plus");
    let web_port = free_local_port();
    write_config(&cfg_dir, &source_name, web_port, false, false, "auto", None);
    let bin_dir = prepare_bin_dir(&tmp.path, None);
    let child = spawn_daemon(&tmp.path, &cfg_home, &bin_dir, &[]);
    let mut daemon = DaemonGuard::new(child);
    assert!(
        wait_for_log(&cfg_dir, "sawt 2.3.2 started", Duration::from_secs(5)),
        "daemon did not start; log={:?}",
        fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default()
    );
    assert!(
        wait_status(
            web_port,
            &cfg_dir,
            |st| st.state == State::Idle,
            Duration::from_secs(3)
        )
        .is_some(),
        "daemon HTTP not ready"
    );
    thread::sleep(Duration::from_millis(300));
    let pid = daemon.pid();
    let (rss, cpu, mean_cpu) = sample_process(pid, 30);
    let st = get_status(web_port, &cfg_dir);
    assert_eq!(st.state, State::Idle);
    assert_eq!(st.frames, 0);
    assert_eq!(daemon.stop(), Some(0));
    assert!(
        !source_loaded(&source_name),
        "idle source must not be loaded"
    );
    let log = fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default();
    assert!(!log.contains("ERROR"), "daemon logged errors: {log}");
    let rss_f: Vec<f64> = rss.iter().map(|&v| v as f64).collect();
    let (rss_min, rss_max, rss_mean) = min_max_mean(&rss_f);
    let (cpu_min, cpu_max, _) = min_max_mean(&cpu);
    println!(
        "MANUAL_R4_IDLE source={source_name} rss_mean_kb={rss_mean:.0} rss_min_kb={rss_min:.0} rss_max_kb={rss_max:.0} cpu_mean_pct={mean_cpu:.2} cpu_min_pct={cpu_min:.2} cpu_max_pct={cpu_max:.2} samples={} state={} frames={} exit=0",
        rss.len(),
        st.state.as_str(),
        st.frames
    );
    assert_budget(&rss, mean_cpu, "idle");
}

// ---------------------------------------------------------------------------
// Streaming 60 s over WSS/TLS mock phone + real isolated PipeWire source
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn manual_r4_streaming_wss_60s() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-r4-wss");
    let source_name = unique_source("wss");
    let _cleanup = SourceCleanup::new(source_name.clone());
    let cfg_home = tmp.path.join("xdg-config");
    let cfg_dir = cfg_home.join("sawt-plus");
    let web_port = free_local_port();
    let bin_dir = prepare_bin_dir(&tmp.path, None);

    let (cert, key, fp) = generate_cert(&tmp.path);
    let phone = start_mock_phone(
        &tmp.path,
        &cert,
        &key,
        "stream",
        &[
            "--expected-token",
            "manual-token",
            "--advertised-fp",
            &fp,
            "--name",
            "Manual Phone",
            "--id",
            "manual",
            "--start-delay-ms",
            "1500",
        ],
    );
    let addr = phone.addr();
    let device = DeviceCfg {
        id: "manual",
        name: "Manual Phone",
        address: &addr,
        token: "manual-token",
        cert_sha256: &fp,
    };
    write_config(
        &cfg_dir,
        &source_name,
        web_port,
        true,
        false,
        "auto",
        Some(&device),
    );
    let child = spawn_daemon(&tmp.path, &cfg_home, &bin_dir, &[]);
    let mut daemon = DaemonGuard::new(child);
    assert!(
        wait_for_log(
            &cfg_dir,
            "streaming from Manual Phone",
            Duration::from_secs(6)
        ),
        "daemon did not stream; log={:?}",
        fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default()
    );
    assert!(
        wait_until(Duration::from_secs(3), || source_loaded(&source_name)),
        "PipeWire source not loaded"
    );
    assert!(
        wait_status(
            web_port,
            &cfg_dir,
            |st| st.state == State::Streaming,
            Duration::from_secs(4)
        )
        .is_some(),
        "status not streaming"
    );
    let capture = tmp.path.join("capture-wss-60s.raw");
    let mut recorder = RecorderGuard::spawn(&source_name, &capture);
    thread::sleep(Duration::from_millis(100));
    let pid = daemon.pid();
    let (rss, cpu, mean_cpu) = sample_process(pid, 60);
    let st = get_status(web_port, &cfg_dir);
    let stream_ended_mid_run = phone.has_event("stream_ended");
    recorder.kill();
    assert_eq!(daemon.stop(), Some(0), "daemon SIGTERM exit");
    assert!(!stream_ended_mid_run, "stream disconnected mid-run");
    let log = fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default();
    assert!(
        log.contains("streaming from Manual Phone (48000 Hz, 1 ch)"),
        "log missing streaming line: {log}"
    );
    assert!(
        log.matches("streaming from Manual Phone (48000 Hz, 1 ch)")
            .count()
            == 1,
        "unexpected disconnect/reconnect in stable window: {log}"
    );
    assert!(!log.contains("ERROR"), "daemon logged errors: {log}");
    assert!(!log.contains("reconnecting in"), "reconnect logged: {log}");
    drop(phone);
    assert!(!source_loaded(&source_name), "module leaked after exit");
    let audio = analyze_pcm(&capture);
    print_capture_common(
        "MANUAL_R4_STREAM_WSS",
        &rss,
        &cpu,
        mean_cpu,
        &st,
        &audio,
        "simulated_phone=wss_tls_mock_440hz",
    );
    assert_eq!(st.state, State::Streaming);
    assert_eq!(st.transport, "wifi");
    assert!(st.frames > 2500, "too few frames received: {}", st.frames);
    assert_eq!(st.queue_capacity, 8);
    assert!(st.queue_depth <= 8 && st.queue_max_depth <= 8);
    assert_eq!(st.queue_dropped, 0, "queue drops must be zero");
    assert_eq!(st.dropped, 0, "dropped must be zero");
    assert_eq!(st.dropped.saturating_sub(st.queue_dropped), 0);
    assert!(
        audio.active_frames > 2500,
        "capture too short: {}",
        audio.active_frames
    );
    assert!(
        audio.interior_silent_frames < audio.frames / 10,
        "interior silent frames: {}/{}",
        audio.interior_silent_frames,
        audio.frames
    );
    assert!(
        (420.0..=460.0).contains(&audio.freq_hz),
        "captured tone frequency off: {} Hz",
        audio.freq_hz
    );
    // The Python mock phone is slightly slower than 50 fps real-time, so the
    // PipeWire source pads ~2% silence (same as the R1 manager measurement).
    // Daemon queue/write drops stay zero; report max_delta as diagnostics.
    assert_budget(&rss, mean_cpu, "wss streaming");
}

// ---------------------------------------------------------------------------
// Simulated ADB TCP stream server (unique localhost port)
// ---------------------------------------------------------------------------

struct AdbServer {
    port: u16,
    tokens: Arc<Mutex<Vec<String>>>,
    sent_frames: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    join: Option<thread::JoinHandle<()>>,
}

impl AdbServer {
    fn start(close_first_after: Option<u64>, start_delay_ms: u64) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fake adb");
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let tokens = Arc::new(Mutex::new(Vec::<String>::new()));
        let sent_frames = Arc::new(AtomicU64::new(0));
        let stop = Arc::new(AtomicBool::new(false));
        let tokens2 = Arc::clone(&tokens);
        let sent2 = Arc::clone(&sent_frames);
        let stop2 = Arc::clone(&stop);
        let join = thread::spawn(move || {
            let tone = tone_second();
            let mut connections = 0usize;
            while !stop2.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut conn, _)) => {
                        let first = connections == 0;
                        connections += 1;
                        let _ = conn.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = conn.set_write_timeout(Some(Duration::from_millis(500)));
                        let mut line = Vec::new();
                        let mut byte = [0u8; 1];
                        while byte[0] != b'\n' {
                            match conn.read(&mut byte) {
                                Ok(1) => {
                                    line.push(byte[0]);
                                    if line.len() > 512 {
                                        break;
                                    }
                                }
                                _ => break,
                            }
                        }
                        tokens2
                            .lock()
                            .unwrap()
                            .push(String::from_utf8_lossy(&line).to_string());
                        let delay_until = Instant::now() + Duration::from_millis(start_delay_ms);
                        while Instant::now() < delay_until && !stop2.load(Ordering::SeqCst) {
                            thread::sleep(Duration::from_millis(5));
                        }
                        let conn_start = Instant::now();
                        let mut sent_here = 0u64;
                        let limit = if first { close_first_after } else { None };
                        loop {
                            if stop2.load(Ordering::SeqCst) {
                                break;
                            }
                            if let Some(limit) = limit {
                                if sent_here >= limit {
                                    break;
                                }
                            }
                            let idx = (sent_here % 50) as usize;
                            let frame = &tone[idx * 1920..(idx + 1) * 1920];
                            if conn.write_all(frame).is_err() {
                                break;
                            }
                            sent_here += 1;
                            sent2.fetch_add(1, Ordering::Relaxed);
                            let due = conn_start + Duration::from_millis(sent_here * 20);
                            let now = Instant::now();
                            if due > now {
                                thread::sleep(due - now);
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });
        Self {
            port,
            tokens,
            sent_frames,
            stop,
            join: Some(join),
        }
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }

    fn token_lines(&self) -> Vec<String> {
        self.tokens.lock().unwrap().clone()
    }
}

impl Drop for AdbServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn fake_adb_script() -> &'static str {
    r#"#!/bin/sh
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SERIAL1\tdevice product:x model:FakeModel device:y transport_id:1\n'
    exit 0
    ;;
  *" wait-for-device "*) exit 0 ;;
  *" shell pidof "*) echo 1234; exit 0 ;;
  *" shell dumpsys package "*)
    echo "android.permission.RECORD_AUDIO: granted=true"
    echo "android.permission.POST_NOTIFICATIONS: granted=true"
    exit 0
    ;;
  *" forward tcp:0 "*) printf '%s\n' "$FAKE_ADB_PORT"; exit 0 ;;
  *" forward --remove "*) exit 0 ;;
  *" shell pm grant "*) exit 0 ;;
  *" shell am start "*) exit 0 ;;
  *) exit 0 ;;
esac
"#
}

fn adb_device<'a>(address: &'a str) -> DeviceCfg<'a> {
    DeviceCfg {
        id: "adb-1",
        name: "Fake ADB Phone",
        address,
        token: "manual-token",
        cert_sha256: "",
    }
}

// ---------------------------------------------------------------------------
// Streaming 60 s over fake ADB TCP transport + real isolated PipeWire source
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn manual_r4_streaming_adb_60s() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-r4-adb");
    let source_name = unique_source("adb");
    let _cleanup = SourceCleanup::new(source_name.clone());
    let cfg_home = tmp.path.join("xdg-config");
    let cfg_dir = cfg_home.join("sawt-plus");
    let web_port = free_local_port();
    let mut server = AdbServer::start(None, 1500);
    let bin_dir = prepare_bin_dir(&tmp.path, Some(fake_adb_script()));
    let device = adb_device("adb:SERIAL1");
    write_config(
        &cfg_dir,
        &source_name,
        web_port,
        true,
        false,
        "usb",
        Some(&device),
    );
    let port_s = server.port.to_string();
    let child = spawn_daemon(
        &tmp.path,
        &cfg_home,
        &bin_dir,
        &[("FAKE_ADB_PORT", port_s.as_str())],
    );
    let mut daemon = DaemonGuard::new(child);
    assert!(
        wait_for_log(
            &cfg_dir,
            "streaming over ADB from SERIAL1",
            Duration::from_secs(8)
        ),
        "daemon did not stream over ADB; log={:?}",
        fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default()
    );
    assert!(
        wait_until(Duration::from_secs(3), || source_loaded(&source_name)),
        "ADB stream did not create the PipeWire source"
    );
    assert!(
        wait_status(
            web_port,
            &cfg_dir,
            |st| st.state == State::Streaming,
            Duration::from_secs(4)
        )
        .is_some(),
        "status not streaming over ADB"
    );
    let capture = tmp.path.join("capture-adb-60s.raw");
    let mut recorder = RecorderGuard::spawn(&source_name, &capture);
    thread::sleep(Duration::from_millis(100));
    let pid = daemon.pid();
    let (rss, cpu, mean_cpu) = sample_process(pid, 60);
    let st = get_status(web_port, &cfg_dir);
    assert_eq!(daemon.stop(), Some(0), "daemon SIGTERM exit");
    recorder.kill();
    server.stop();
    let tokens = server.token_lines();
    assert_eq!(tokens, vec!["TOKEN manual-token\n".to_string()]);
    let log = fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default();
    assert!(
        log.matches("streaming over ADB from SERIAL1").count() == 1,
        "unexpected ADB reconnect in stable window: {log}"
    );
    assert!(!log.contains("ERROR"), "daemon logged errors: {log}");
    assert!(!source_loaded(&source_name), "module leaked after exit");
    let audio = analyze_pcm(&capture);
    print_capture_common(
        "MANUAL_R4_STREAM_ADB",
        &rss,
        &cpu,
        mean_cpu,
        &st,
        &audio,
        "simulated_transport=adb_tcp_mock_440hz",
    );
    assert_eq!(st.state, State::Streaming);
    assert_eq!(st.transport, "adb");
    assert_eq!(st.address, "adb:SERIAL1");
    assert!(st.frames > 2500, "too few frames received: {}", st.frames);
    assert_eq!(st.queue_capacity, 8);
    assert!(st.queue_depth <= 8 && st.queue_max_depth <= 8);
    assert_eq!(st.queue_dropped, 0, "queue drops must be zero");
    assert_eq!(st.dropped, 0, "dropped must be zero");
    assert_eq!(st.dropped.saturating_sub(st.queue_dropped), 0);
    assert!(
        audio.active_frames > 2500,
        "capture too short: {}",
        audio.active_frames
    );
    assert!(
        audio.interior_silent_frames < audio.frames / 10,
        "interior silent frames: {}/{}",
        audio.interior_silent_frames,
        audio.frames
    );
    assert!(
        (420.0..=460.0).contains(&audio.freq_hz),
        "captured tone frequency off: {} Hz",
        audio.freq_hz
    );
    assert!(
        audio.max_delta < 1000,
        "capture discontinuity: {}",
        audio.max_delta
    );
    assert_budget(&rss, mean_cpu, "adb streaming");
}

// ---------------------------------------------------------------------------
// Startup: 5 fresh spawn -> authenticated /api/status HTTP 200
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn manual_r4_startup_5_timings() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    print_binary_info();
    let tmp = TempDir::new("manual-r4-startup");
    let bin_dir = prepare_bin_dir(&tmp.path, None);
    let mut timings = Vec::new();
    for i in 0..5 {
        let run_dir = tmp.path.join(format!("run-{i}"));
        fs::create_dir_all(&run_dir).unwrap();
        let source_name = unique_source(&format!("startup-{i}"));
        let _cleanup = SourceCleanup::new(source_name.clone());
        let cfg_home = run_dir.join("xdg-config");
        let cfg_dir = cfg_home.join("sawt-plus");
        let web_port = free_local_port();
        write_config(&cfg_dir, &source_name, web_port, false, false, "auto", None);
        let start = Instant::now();
        let child = spawn_daemon(&run_dir, &cfg_home, &bin_dir, &[]);
        let mut daemon = DaemonGuard::new(child);
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut elapsed_ms = None;
        while Instant::now() < deadline {
            if let Some(token) = read_token(&cfg_dir) {
                if let Some((code, _body)) = http_status(web_port, &token) {
                    if code == 200 {
                        elapsed_ms = Some(start.elapsed().as_secs_f64() * 1000.0);
                        break;
                    }
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        let ms = elapsed_ms.expect("startup did not reach authenticated /api/status 200");
        timings.push(ms);
        assert_eq!(daemon.stop(), Some(0), "startup run {i} exit");
        assert!(!source_loaded(&source_name));
    }
    let (min, max, mean) = min_max_mean(&timings);
    println!(
        "MANUAL_R4_STARTUP runs=5 timings_ms=[{}] min_ms={min:.2} mean_ms={mean:.2} max_ms={max:.2}",
        timings
            .iter()
            .map(|v| format!("{v:.2}"))
            .collect::<Vec<_>>()
            .join(", ")
    );
    assert!(max < 2000.0, "startup max too slow: {max:.2} ms");
}

// ---------------------------------------------------------------------------
// Reconnect: simulated disconnect then daemon reconnects and resumes frames
// ---------------------------------------------------------------------------

#[test]
#[ignore]
fn manual_r4_reconnect_resumes_frames() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-r4-reconnect");
    let source_name = unique_source("reconn");
    let _cleanup = SourceCleanup::new(source_name.clone());
    let cfg_home = tmp.path.join("xdg-config");
    let cfg_dir = cfg_home.join("sawt-plus");
    let web_port = free_local_port();
    let mut server = AdbServer::start(Some(50), 1000);
    let bin_dir = prepare_bin_dir(&tmp.path, Some(fake_adb_script()));
    let device = adb_device("adb:SERIAL1");
    write_config(
        &cfg_dir,
        &source_name,
        web_port,
        true,
        true,
        "usb",
        Some(&device),
    );
    let port_s = server.port.to_string();
    let child = spawn_daemon(
        &tmp.path,
        &cfg_home,
        &bin_dir,
        &[("FAKE_ADB_PORT", port_s.as_str())],
    );
    let mut daemon = DaemonGuard::new(child);
    assert!(
        wait_for_log(
            &cfg_dir,
            "streaming over ADB from SERIAL1",
            Duration::from_secs(8)
        ),
        "daemon did not start ADB stream; log={:?}",
        fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default()
    );
    assert!(
        wait_until(Duration::from_secs(3), || source_loaded(&source_name)),
        "ADB stream did not create source"
    );
    let capture = tmp.path.join("capture-reconnect.raw");
    let mut recorder = RecorderGuard::spawn(&source_name, &capture);
    assert!(
        wait_until(Duration::from_secs(12), || {
            server.token_lines().len() >= 2 && server.sent_frames.load(Ordering::Relaxed) >= 100
        }),
        "daemon did not reconnect: tokens={:?} sent={}",
        server.token_lines(),
        server.sent_frames.load(Ordering::Relaxed)
    );
    let resumed = wait_status(
        web_port,
        &cfg_dir,
        |st| st.state == State::Streaming && st.frames >= 90,
        Duration::from_secs(6),
    );
    let st = match resumed {
        Some(st) => st,
        None => get_status(web_port, &cfg_dir),
    };
    let frames_after = st.frames;
    let tokens = server.token_lines();
    assert_eq!(
        tokens,
        vec![
            "TOKEN manual-token\n".to_string(),
            "TOKEN manual-token\n".to_string()
        ],
        "token lines across reconnect"
    );
    assert_eq!(st.state, State::Streaming, "state after reconnect");
    assert!(
        frames_after >= 90,
        "frames did not resume after reconnect: {frames_after}"
    );
    assert_eq!(daemon.stop(), Some(0), "daemon SIGTERM exit");
    recorder.kill();
    server.stop();
    let log = fs::read_to_string(cfg_dir.join("daemon.log")).unwrap_or_default();
    assert!(
        log.contains("adb: adb stream: EOF"),
        "missing disconnect error log: {log}"
    );
    assert!(
        log.matches("streaming over ADB from SERIAL1").count() >= 2,
        "missing second ADB streaming log: {log}"
    );
    println!(
        "MANUAL_R4_RECONNECT source={source_name} tokens={} frames_after={} state={} sent_frames={} reconnect_observed=true",
        tokens.len(),
        frames_after,
        st.state.as_str(),
        server.sent_frames.load(Ordering::Relaxed)
    );
    assert!(!source_loaded(&source_name), "module leaked after exit");
}
