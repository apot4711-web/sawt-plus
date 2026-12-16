mod common;

use common::*;
use sawt_rust::config::{Config, DeviceEntry};
use sawt_rust::daemon::{Daemon, DaemonOptions, State};
use std::fs;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

static MANUAL_LOCK: Mutex<()> = Mutex::new(());

struct ShutdownGuard(Daemon);
impl Drop for ShutdownGuard {
    fn drop(&mut self) {
        self.0.shutdown();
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

struct PcmAnalysis {
    bytes: usize,
    frames: usize,
    active_frames: usize,
    rms: f64,
    freq_hz: f64,
    silent_frames: usize,
    interior_silent_frames: usize,
    max_abs: i32,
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
    let mut crossings = 0u64;
    let mut prev_neg = false;
    for &s in &samples {
        let v = s as i32;
        sum_sq += (s as f64) * (s as f64);
        max_abs = max_abs.max(v.abs());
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
    }
}

fn write_manual_config(
    cfg_dir: &Path,
    source_name: &str,
    phone_addr: &str,
    fp: &str,
    auto_connect: bool,
) {
    fs::create_dir_all(cfg_dir).unwrap();
    let web_port = free_local_port();
    let body = format!(
        "[audio]\n  rate = 48000\n  channels = 1\n  frame_ms = 20\n  gain = 1.0\n  mute = false\n  keep_source = true\n  source_name = \"{source_name}\"\n  device_match = \"CABLE Input\"\n  description = \"Sawt R1 Manual Test\"\n  pipe_size = 8192\n[daemon]\n  web_addr = \"127.0.0.1:{web_port}\"\n  auto_connect = {auto_connect}\n  auto_transport = \"auto\"\n  launch_app = false\n  reconnect = false\n[ui]\n  theme = \"auto\"\n[[devices]]\n  id = \"manual\"\n  name = \"Manual Phone\"\n  address = \"{phone_addr}\"\n  token = \"manual-token\"\n  cert_sha256 = \"{fp}\"\n"
    );
    fs::write(cfg_dir.join("config.toml"), body).unwrap();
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

#[test]
#[ignore]
fn manual_pipewire_wss_verify_real_source_12s() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-verify");
    let source_name = format!("sawt-plus-rust-test-{}", std::process::id());
    let cfg_home = tmp.path.join("xdg-config");
    fs::create_dir_all(&cfg_home).unwrap();
    let old_cfg = std::env::var_os("XDG_CONFIG_HOME");
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home);
    cleanup_source_if_any(&source_name);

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
            "900",
        ],
    );
    let mut cfg = Config::new_default();
    cfg.audio.source_name = source_name.clone();
    cfg.audio.description = "Sawt R1 Manual Test".into();
    cfg.daemon.reconnect = false;
    cfg.daemon.auto_connect = false;
    cfg.devices.push(DeviceEntry {
        id: "manual".into(),
        name: "Manual Phone".into(),
        address: phone.addr(),
        token: "manual-token".into(),
        cert_sha256: fp.clone(),
    });
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug: false,
            source: None,
            mdns_hint: Some(String::new()),
        },
    );
    let _shutdown = ShutdownGuard(d.clone());
    d.start_stream(&phone.addr()).expect("start stream");
    assert!(
        wait_until(Duration::from_secs(6), || {
            d.status().state == State::Streaming
        }),
        "never reached streaming: {:?}",
        d.status()
    );
    let source_path = sawt_rust::config::runtime_dir().join(format!("{source_name}.fifo"));
    assert!(source_path.exists(), "FIFO not created: {source_path:?}");
    assert!(source_loaded(&source_name), "PipeWire module not loaded");

    let capture = tmp.path.join("capture.raw");
    let mut rec = Command::new("parecord")
        .args([
            "--raw",
            "--device",
            &source_name,
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            capture.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn parecord");

    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(12) {
        thread::sleep(Duration::from_millis(250));
    }
    let _ = rec.kill();
    let _ = rec.wait();
    let st = d.status();
    let writer = d.writer_snapshot().expect("real source writer stats");

    d.shutdown();
    drop(_shutdown);
    drop(phone);
    assert!(!source_loaded(&source_name), "module leaked after shutdown");
    assert!(
        !source_path.exists(),
        "FIFO leaked after shutdown: {source_path:?}"
    );
    let audio = analyze_pcm(&capture);
    println!(
        "MANUAL_VERIFY source={source_name} frames={} bytes={} dropped={} queue_dropped={} queue_depth={} writer_frames={} writer_bytes={} write_dropped={} write_timeouts={} capture_bytes={} capture_frames={} active_frames={} silent_frames={} interior_silent_frames={} rms={:.4} freq_hz={:.1} max_abs={}",
        st.frames,
        st.bytes,
        st.dropped,
        st.queue_dropped,
        st.queue_depth,
        writer.frames_written,
        writer.bytes_written,
        writer.write_dropped,
        writer.write_timeouts,
        audio.bytes,
        audio.frames,
        audio.active_frames,
        audio.silent_frames,
        audio.interior_silent_frames,
        audio.rms,
        audio.freq_hz,
        audio.max_abs
    );
    assert!(st.frames > 400, "too few frames received: {}", st.frames);
    assert_eq!(st.dropped, 0, "printed bytes/drops must be zero");
    assert_eq!(st.queue_dropped, 0);
    assert_eq!(writer.write_dropped, 0);
    assert_eq!(writer.write_timeouts, 0);
    assert!(writer.frames_written > 0);
    assert!(
        writer.frames_written + 8 >= st.frames,
        "writer fell behind: written={} received={}",
        writer.frames_written,
        st.frames
    );
    assert!(
        audio.active_frames > 400,
        "capture too short: {}",
        audio.active_frames
    );
    assert!(
        audio.interior_silent_frames < audio.frames / 10,
        "capture has interior silent frames: {}/{}",
        audio.interior_silent_frames,
        audio.frames
    );
    assert!(
        (420.0..=460.0).contains(&audio.freq_hz),
        "captured tone frequency off: {} Hz",
        audio.freq_hz
    );

    cleanup_source_if_any(&source_name);
    match old_cfg {
        Some(v) => std::env::set_var("XDG_CONFIG_HOME", v),
        None => std::env::remove_var("XDG_CONFIG_HOME"),
    }
}

fn sample_process_60s(pid: u32, seconds: u64) -> (Vec<u64>, Vec<f64>, f64) {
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
        let rss = read_vm_rss_kb(pid).unwrap_or(0);
        rss_samples.push(rss);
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

fn stats_min_max(values: &[f64]) -> (f64, f64) {
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    (
        if min.is_finite() { min } else { 0.0 },
        if max.is_finite() { max } else { 0.0 },
    )
}

#[test]
#[ignore]
fn manual_pipewire_binary_60s_rss_cpu() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-bin60");
    let source_name = format!("sawt-plus-rust-test-{}", std::process::id());
    cleanup_source_if_any(&source_name);
    let cfg_home = tmp.path.join("xdg-config");
    let bin_dir = tmp.path.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let pactl = sawt_rust::proc::look_path("pactl").expect("pactl");
    std::os::unix::fs::symlink(pactl, bin_dir.join("pactl")).unwrap();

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
    let cfg_dir = cfg_home.join("sawt-plus");
    write_manual_config(&cfg_dir, &source_name, &phone.addr(), &fp, true);

    let bin = env!("CARGO_BIN_EXE_sawt");
    let mut child: Child = Command::new(bin)
        .arg("daemon")
        .env("XDG_CONFIG_HOME", &cfg_home)
        .env("PATH", &bin_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sawt daemon");
    let log_path = cfg_dir.join("daemon.log");
    assert!(
        wait_until(Duration::from_secs(6), || {
            fs::read_to_string(&log_path)
                .map(|s| s.contains("streaming from Manual Phone"))
                .unwrap_or(false)
        }),
        "daemon did not stream; log={:?}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    assert!(wait_until(Duration::from_secs(2), || source_loaded(
        &source_name
    )));
    thread::sleep(Duration::from_millis(300));

    let capture = tmp.path.join("capture-60s.raw");
    let mut rec = Command::new("parecord")
        .args([
            "--raw",
            "--device",
            &source_name,
            "--format=s16le",
            "--rate=48000",
            "--channels=1",
            capture.to_str().unwrap(),
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn parecord");

    let pid = child.id();
    let (rss, cpu, mean_cpu) = sample_process_60s(pid, 60);
    let _ = rec.kill();
    let _ = rec.wait();

    signal_term(pid);
    assert!(
        wait_until(Duration::from_secs(5), || {
            child.try_wait().ok().flatten().is_some()
        }),
        "daemon did not exit on SIGTERM"
    );
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));

    let log = fs::read_to_string(&log_path).unwrap();
    assert!(
        log.contains("streaming from Manual Phone (48000 Hz, 1 ch)"),
        "log missing streaming line: {log}"
    );
    assert!(!log.contains("ERROR"), "daemon logged errors: {log}");
    assert!(
        !source_loaded(&source_name),
        "module leaked after daemon exit"
    );
    let fifo = sawt_rust::config::runtime_dir().join(format!("{source_name}.fifo"));
    assert!(!fifo.exists(), "FIFO leaked after daemon exit: {fifo:?}");
    let audio = analyze_pcm(&capture);
    let rss_f: Vec<f64> = rss.iter().map(|&v| v as f64).collect();
    let rss_mean = rss_f.iter().sum::<f64>() / rss_f.len() as f64;
    let rss_min = rss_f.iter().copied().fold(f64::INFINITY, f64::min);
    let rss_max = rss_f.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (cpu_min, cpu_max) = stats_min_max(&cpu);
    println!(
        "MANUAL_BINARY_60S source={source_name} rss_mean_kb={rss_mean:.0} rss_min_kb={rss_min:.0} rss_max_kb={rss_max:.0} cpu_mean_pct={mean_cpu:.2} cpu_min_pct={cpu_min:.2} cpu_max_pct={cpu_max:.2} samples={} capture_bytes={} capture_frames={} active_frames={} silent_frames={} interior_silent_frames={} rms={:.4} freq_hz={:.1} log_bytes={} daemon_log={}",
        rss.len(),
        audio.bytes,
        audio.frames,
        audio.active_frames,
        audio.silent_frames,
        audio.interior_silent_frames,
        audio.rms,
        audio.freq_hz,
        log.len(),
        log_path.display()
    );
    assert_eq!(status.code(), Some(0));
    assert!(
        audio.active_frames > 2500,
        "capture too short: {}",
        audio.active_frames
    );
    assert!(
        audio.interior_silent_frames < audio.frames / 10,
        "capture has interior silent frames: {}/{}",
        audio.interior_silent_frames,
        audio.frames
    );
    assert!(
        (420.0..=460.0).contains(&audio.freq_hz),
        "tone freq off: {}",
        audio.freq_hz
    );
    cleanup_source_if_any(&source_name);
    drop(phone);
}

#[test]
#[ignore]
fn manual_idle_binary_30s_rss_cpu() {
    let _guard = MANUAL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("manual-idle");
    let source_name = format!("sawt-plus-rust-test-{}", std::process::id());
    cleanup_source_if_any(&source_name);
    let cfg_home = tmp.path.join("xdg-config");
    let bin_dir = tmp.path.join("bin");
    fs::create_dir_all(&bin_dir).unwrap();
    let pactl = sawt_rust::proc::look_path("pactl").expect("pactl");
    std::os::unix::fs::symlink(pactl, bin_dir.join("pactl")).unwrap();
    let cfg_dir = cfg_home.join("sawt-plus");
    write_manual_config(
        &cfg_dir,
        &source_name,
        "127.0.0.1:1",
        &"a".repeat(64),
        false,
    );
    let bin = env!("CARGO_BIN_EXE_sawt");
    let mut child: Child = Command::new(bin)
        .arg("daemon")
        .env("XDG_CONFIG_HOME", &cfg_home)
        .env("PATH", &bin_dir)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn sawt daemon");
    let log_path = cfg_dir.join("daemon.log");
    assert!(wait_until(Duration::from_secs(4), || {
        fs::read_to_string(&log_path)
            .map(|s| s.contains("sawt 2.3.2 started"))
            .unwrap_or(false)
    }));
    let pid = child.id();
    let (rss, cpu, mean_cpu) = sample_process_60s(pid, 30);
    signal_term(pid);
    assert!(wait_until(Duration::from_secs(5), || {
        child.try_wait().ok().flatten().is_some()
    }));
    let status = child.wait().unwrap();
    let rss_f: Vec<f64> = rss.iter().map(|&v| v as f64).collect();
    let rss_mean = rss_f.iter().sum::<f64>() / rss_f.len() as f64;
    let rss_min = rss_f.iter().copied().fold(f64::INFINITY, f64::min);
    let rss_max = rss_f.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let (cpu_min, cpu_max) = stats_min_max(&cpu);
    println!(
        "MANUAL_IDLE_30S source={source_name} rss_mean_kb={rss_mean:.0} rss_min_kb={rss_min:.0} rss_max_kb={rss_max:.0} cpu_mean_pct={mean_cpu:.2} cpu_min_pct={cpu_min:.2} cpu_max_pct={cpu_max:.2} samples={} exit={:?}",
        rss.len(),
        status.code()
    );
    assert_eq!(status.code(), Some(0));
    assert!(!source_loaded(&source_name));
    cleanup_source_if_any(&source_name);
}
