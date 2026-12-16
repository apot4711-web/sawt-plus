mod common;

use common::*;
use sawt_rust::cancel::Cancel;
use sawt_rust::daemon::{Daemon, DaemonOptions};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn write_script(dir: &Path, body: &str) {
    fs::create_dir_all(dir).unwrap();
    let script = dir.join("adb");
    fs::write(&script, body).unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
}

const TRACK_FAKE_ADB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" track-devices "*)
    if [ "$FAKE_ADB_TRACK_MODE" = "exit" ]; then exit 0; fi
    echo $$ > "$FAKE_ADB_TRACK_PID"
    reported=""
    while :; do
      payload=""
      if [ -f "$FAKE_ADB_STATE" ]; then
        while IFS= read -r serial; do
          [ -n "$serial" ] && payload="${payload}${serial}	device
"
        done < "$FAKE_ADB_STATE"
      fi
      if [ "$payload" != "$reported" ]; then
        reported="$payload"
        len=$(printf '%s' "$payload" | wc -c)
        printf '%04x%s' "$len" "$payload"
      fi
      sleep 0.02
    done
    ;;
  *" forward tcp:0 "*)
    printf '%s\n' "$FAKE_ADB_PORT"
    ;;
  *" shell pidof "*)
    echo 1234
    ;;
  *" shell dumpsys package "*)
    echo "android.permission.RECORD_AUDIO: granted=true"
    echo "android.permission.POST_NOTIFICATIONS: granted=true"
    ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    if [ -f "$FAKE_ADB_STATE" ]; then
      while IFS= read -r serial; do
        [ -n "$serial" ] && printf '%s\tdevice product:x model:FakeModel device:y transport_id:1\n' "$serial"
      done < "$FAKE_ADB_STATE"
    fi
    ;;
  *) exit 0 ;;
esac
"#;

const RETRY_FAKE_ADB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" track-devices "*) sleep 5 ;;
  *" wait-for-device "*)
    while [ ! -f "$FAKE_ADB_STATE" ]; do sleep 0.05; done
    exit 0
    ;;
  *" forward tcp:0 "*) printf '%s\n' "$FAKE_ADB_PORT" ;;
  *" shell pidof "*) echo 1234 ;;
  *" shell dumpsys package "*)
    echo "android.permission.RECORD_AUDIO: granted=true"
    echo "android.permission.POST_NOTIFICATIONS: granted=true"
    ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    if [ -f "$FAKE_ADB_STATE" ]; then
      while IFS= read -r serial; do
        [ -n "$serial" ] && printf '%s\tdevice product:x model:FakeModel device:y transport_id:1\n' "$serial"
      done < "$FAKE_ADB_STATE"
    fi
    ;;
  *) exit 0 ;;
esac
"#;

const SERIAL_FAKE_ADB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
if mkdir "$FAKE_ADB_SER_LOCK" 2>/dev/null; then
  owned=1
else
  printf 'OVERLAP %s\n' "$*" >> "$FAKE_ADB_LOG"
  owned=0
fi
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
  *) ;;
esac
sleep 0.08
[ "$owned" = "1" ] && rmdir "$FAKE_ADB_SER_LOCK"
exit 0
"#;

const WAIT_FAKE_ADB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" wait-for-device "*) exec sleep 2 ;;
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
  *) exit 0 ;;
esac
"#;

const PRESENT_FAKE_ADB: &str = r#"#!/bin/sh
printf '%s\n' "$*" >> "$FAKE_ADB_LOG"
case " $* " in
  *" devices -l "*)
    printf 'List of devices attached\n'
    printf 'SER\tdevice product:x model:FakeModel device:y transport_id:1\n'
    ;;
  *) exit 0 ;;
esac
"#;

fn toml_config(source_audio: &str) -> String {
    format!(
        r#"[audio]
  source_name = "{source_audio}"
[daemon]
  web_addr = "127.0.0.1:8787"
  auto_connect = true
  auto_transport = "usb"
  launch_app = true
  reconnect = true
[ui]
  theme = "auto"
[[devices]]
  id = "paired"
  name = "Phone"
  address = "192.168.1.5:8765"
  token = "tok"
"#
    )
}

fn make_daemon(tmp: &Path, tag: &str) -> (Daemon, Arc<FakeSink>) {
    make_daemon_with(tmp, tag, true)
}

fn make_daemon_with(tmp: &Path, tag: &str, start_hotplug: bool) -> (Daemon, Arc<FakeSink>) {
    let cfg_home = tmp.join("xdg");
    let cfg_dir = cfg_home.join("sawt-plus");
    fs::create_dir_all(&cfg_dir).unwrap();
    fs::write(
        cfg_dir.join("config.toml"),
        toml_config(&format!("sawt-startup-{tag}")),
    )
    .unwrap();
    std::env::set_var("XDG_CONFIG_HOME", &cfg_home);
    let cfg = sawt_rust::config::load().unwrap();
    let sink = FakeSink::new("fake-startup");
    let d = Daemon::with_options(
        cfg,
        DaemonOptions {
            start_hotplug,
            source: Some(sink.clone() as Arc<dyn sawt_rust::audio::AudioSink>),
            mdns_hint: Some(String::new()),
        },
    );
    (d, sink)
}

struct FrameServer {
    port: u16,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl FrameServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut conn, _)) => {
                        let _ = conn.write_all(&vec![0x22u8; 1920]);
                        let _ = conn.set_read_timeout(Some(Duration::from_millis(50)));
                        let mut buf = [0u8; 64];
                        while !stop_thread.load(Ordering::SeqCst) {
                            match conn.read(&mut buf) {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(e)
                                    if e.kind() == std::io::ErrorKind::WouldBlock
                                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                                Err(_) => break,
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for FrameServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct RetryServer {
    port: u16,
    available: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    handle: Option<thread::JoinHandle<()>>,
}

impl RetryServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let available = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let available_thread = Arc::clone(&available);
        let stop_thread = Arc::clone(&stop);
        let handle = thread::spawn(move || {
            while !stop_thread.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((mut conn, _)) => {
                        // Consume the token line then close while the phone
                        // app service is "not listening".
                        let _ = conn.set_read_timeout(Some(Duration::from_millis(200)));
                        let mut tmp = [0u8; 64];
                        loop {
                            match conn.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(n) if tmp[..n].contains(&b'\n') => break,
                                Ok(_) => {}
                                Err(_) => break,
                            }
                        }
                        if !available_thread.load(Ordering::SeqCst) {
                            continue;
                        }
                        let _ = conn.write_all(&vec![0x44u8; 1920]);
                        let _ = conn.set_read_timeout(Some(Duration::from_millis(50)));
                        while !stop_thread.load(Ordering::SeqCst) {
                            match conn.read(&mut tmp) {
                                Ok(0) => break,
                                Ok(_) => {}
                                Err(e)
                                    if e.kind() == std::io::ErrorKind::WouldBlock
                                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                                Err(_) => break,
                            }
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            port,
            available,
            stop,
            handle: Some(handle),
        }
    }

    fn set_available(&self) {
        self.available.store(true, Ordering::SeqCst);
    }
}

impl Drop for RetryServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn count_calls(log_path: &Path, needle: &str) -> usize {
    fs::read_to_string(log_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains(needle))
        .count()
}

fn first_call_index(log_path: &Path, needle: &str) -> Option<usize> {
    fs::read_to_string(log_path)
        .ok()?
        .lines()
        .position(|l| l.contains(needle))
}

fn log_count_with_prefix(d: &Daemon, prefix: &str) -> usize {
    d.logs()
        .into_iter()
        .filter(|l| l.message.starts_with(prefix))
        .count()
}

fn setup_retry_env(tag: &str, state: &str) -> (TempDir, std::path::PathBuf, std::path::PathBuf) {
    let tmp = TempDir::new(tag);
    let bin_dir = tmp.path.join("bin");
    write_script(&bin_dir, RETRY_FAKE_ADB);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()));
    let log_path = tmp.path.join("adb.log");
    let state_path = tmp.path.join("state");
    fs::write(&state_path, state).unwrap();
    std::env::set_var("FAKE_ADB_LOG", &log_path);
    std::env::set_var("FAKE_ADB_STATE", &state_path);
    (tmp, log_path, state_path)
}

#[test]
fn service_not_ready_retries_without_adb_storm_and_picks_up() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, log_path, _state) = setup_retry_env("retry", "SERKEEP\n");
    let server = RetryServer::start();
    std::env::set_var("FAKE_ADB_PORT", server.port.to_string());
    let (d, sink) = make_daemon_with(&tmp.path, "retry", false);
    d.start_stream("adb:SERKEEP").unwrap();
    assert!(
        wait_until(Duration::from_secs(2), || {
            log_count_with_prefix(&d, "adb: adb stream:") >= 1
        }),
        "service-not-ready error not logged: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );

    // Hold the service-stopped state for ~2.5 s: no repeated setup commands.
    thread::sleep(Duration::from_millis(2500));
    assert_eq!(count_calls(&log_path, "wait-for-device"), 1);
    assert_eq!(count_calls(&log_path, "dumpsys package"), 1);
    assert_eq!(count_calls(&log_path, "shell pidof"), 1);
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);
    assert_eq!(count_calls(&log_path, "forward --remove"), 0);
    assert_eq!(
        log_count_with_prefix(&d, "adb: adb stream:"),
        1,
        "error log storm while service stopped: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );

    server.set_available();
    let t_available = Instant::now();
    assert!(
        wait_until(Duration::from_secs(2), || sink.frame_count() >= 1),
        "did not pick up once service started: {:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    assert!(
        t_available.elapsed() < Duration::from_secs(2),
        "pickup after service start took {:?}",
        t_available.elapsed()
    );
    assert!(wait_until(Duration::from_secs(1), || {
        d.status().state == sawt_rust::daemon::State::Streaming
    }));
    // Still only one setup despite the inner retries.
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);
    assert_eq!(count_calls(&log_path, "dumpsys package"), 1);

    d.disconnect();
    assert!(
        wait_until(Duration::from_secs(2), || {
            count_calls(&log_path, "forward --remove") >= 1
        }),
        "forward not removed on cancel: {}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    d.shutdown();
    assert_eq!(count_calls(&log_path, "forward --remove"), 1);
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);
    let _ = server;
}

#[test]
fn service_not_ready_shutdown_removes_forward() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, log_path, _state) = setup_retry_env("retry-shutdown", "SERKEEP\n");
    let server = RetryServer::start();
    std::env::set_var("FAKE_ADB_PORT", server.port.to_string());
    let (d, _sink) = make_daemon_with(&tmp.path, "retry-shutdown", false);
    d.start_stream("adb:SERKEEP").unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        log_count_with_prefix(&d, "adb: adb stream:") >= 1
    }));
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);
    assert_eq!(count_calls(&log_path, "forward --remove"), 0);
    d.shutdown();
    assert_eq!(count_calls(&log_path, "forward --remove"), 1);
    let _ = server;
}

#[test]
fn device_absent_breaks_to_wait_for_device_without_busy_loop() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp, log_path, state_path) = setup_retry_env("retry-absent", "SERKEEP\n");
    let server = RetryServer::start();
    std::env::set_var("FAKE_ADB_PORT", server.port.to_string());
    let (d, _sink) = make_daemon_with(&tmp.path, "retry-absent", false);
    d.start_stream("adb:SERKEEP").unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        log_count_with_prefix(&d, "adb: adb stream:") >= 1
    }));
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);

    fs::remove_file(&state_path).unwrap();
    // Periodic 5 s presence check sees the device absent, tears down the
    // forward, and the outer loop parks in wait-for-device.
    assert!(
        wait_until(Duration::from_secs(9), || {
            count_calls(&log_path, "wait-for-device") >= 2
        }),
        "outer wait-for-device did not run: {}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    assert!(wait_until(Duration::from_secs(2), || {
        count_calls(&log_path, "forward --remove") >= 1
    }));
    let waits = count_calls(&log_path, "wait-for-device");
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        count_calls(&log_path, "wait-for-device"),
        waits,
        "wait-for-device looped instead of blocking: {}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    assert_eq!(count_calls(&log_path, "forward tcp:0"), 1);
    assert_eq!(count_calls(&log_path, "dumpsys package"), 1);
    assert_eq!(count_calls(&log_path, "shell pidof"), 1);

    // Device returns: wait-for-device completes and full setup runs again.
    fs::write(&state_path, "SERKEEP\n").unwrap();
    assert!(
        wait_until(Duration::from_secs(4), || {
            count_calls(&log_path, "forward tcp:0") >= 2
        }),
        "setup did not re-run after device returned: {}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    d.shutdown();
    assert!(wait_until(Duration::from_secs(2), || {
        count_calls(&log_path, "forward --remove") >= 2
    }));
    let _ = server;
}

#[test]
fn track_devices_event_connect_no_busy_poll_and_child_cleanup() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("startup-event");
    let bin_dir = tmp.path.join("bin");
    write_script(&bin_dir, TRACK_FAKE_ADB);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()));
    let log_path = tmp.path.join("adb.log");
    let state_path = tmp.path.join("state");
    let pid_path = tmp.path.join("track.pid");
    std::env::set_var("FAKE_ADB_LOG", &log_path);
    std::env::set_var("FAKE_ADB_STATE", &state_path);
    std::env::set_var("FAKE_ADB_TRACK_PID", &pid_path);
    std::env::set_var("FAKE_ADB_TRACK_MODE", "loop");
    let _ = fs::remove_file(&state_path);
    let server = FrameServer::start();
    std::env::set_var("FAKE_ADB_PORT", server.port.to_string());

    let (d, sink) = make_daemon(&tmp.path, "event");
    // Tracker starts and initial scan runs immediately.
    assert!(
        wait_until(Duration::from_secs(2), || pid_path.exists()),
        "track-devices child did not start"
    );
    let track_pid: u32 = fs::read_to_string(&pid_path)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    assert!(wait_until(Duration::from_secs(2), || {
        count_calls(&log_path, "devices -l") >= 1
    }));
    let devices_idx = first_call_index(&log_path, "devices -l").expect("initial devices call");
    let track_idx = first_call_index(&log_path, "track-devices").expect("track-devices call");
    assert!(
        devices_idx < track_idx,
        "track-devices was spawned before the serialized initial devices scan:\n{}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );

    let t_plug = Instant::now();
    fs::write(&state_path, "SER_EVENT\n").unwrap();
    assert!(
        wait_until(Duration::from_secs(3), || sink.frame_count() >= 1),
        "event-driven hotplug did not connect: logs={:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    let elapsed = t_plug.elapsed();
    assert!(
        elapsed < Duration::from_millis(1500),
        "event-driven connect took {elapsed:?}, expected well under 3 s poll"
    );

    // While the tracker stays alive and the device list is unchanged, no
    // periodic `adb devices` processes may be spawned.
    let devices_after_connect = count_calls(&log_path, "devices -l");
    thread::sleep(Duration::from_millis(3200));
    assert_eq!(
        count_calls(&log_path, "devices -l"),
        devices_after_connect,
        "hotplug polled adb devices while track-devices was active"
    );

    d.shutdown();
    // Shutdown must kill and reap the tracking child.
    let gone = wait_until(Duration::from_secs(2), || {
        !Path::new(&format!("/proc/{track_pid}")).exists()
    });
    assert!(gone, "track-devices child {track_pid} survived shutdown");
    let _ = server;
}

#[test]
fn track_devices_exit_falls_back_to_polling() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("startup-fallback");
    let bin_dir = tmp.path.join("bin");
    write_script(&bin_dir, TRACK_FAKE_ADB);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()));
    let log_path = tmp.path.join("adb.log");
    let state_path = tmp.path.join("state");
    std::env::set_var("FAKE_ADB_LOG", &log_path);
    std::env::set_var("FAKE_ADB_STATE", &state_path);
    std::env::set_var("FAKE_ADB_TRACK_MODE", "exit");
    let _ = fs::remove_file(&state_path);
    let server = FrameServer::start();
    std::env::set_var("FAKE_ADB_PORT", server.port.to_string());

    let (d, sink) = make_daemon(&tmp.path, "fallback");
    assert!(wait_until(Duration::from_secs(1), || {
        count_calls(&log_path, "track-devices") >= 1
    }));
    assert!(wait_until(Duration::from_secs(2), || {
        count_calls(&log_path, "devices -l") >= 1
    }));
    let devices_idx = first_call_index(&log_path, "devices -l").expect("initial devices call");
    let track_idx = first_call_index(&log_path, "track-devices").expect("track-devices call");
    assert!(
        devices_idx < track_idx,
        "track-devices was spawned before the serialized initial devices scan:\n{}",
        fs::read_to_string(&log_path).unwrap_or_default()
    );
    thread::sleep(Duration::from_millis(50));
    let t_plug = Instant::now();
    fs::write(&state_path, "SER_FALLBACK\n").unwrap();
    assert!(
        wait_until(Duration::from_secs(5), || sink.frame_count() >= 1),
        "fallback polling did not connect: logs={:?}",
        d.logs().into_iter().map(|l| l.message).collect::<Vec<_>>()
    );
    let elapsed = t_plug.elapsed();
    assert!(
        elapsed > Duration::from_millis(2000) && elapsed < Duration::from_millis(4500),
        "fallback poll delay was {elapsed:?}; expected ~3 s poll"
    );
    assert!(count_calls(&log_path, "track-devices") == 1);
    d.shutdown();
    let _ = server;
}

#[test]
fn short_adb_calls_are_serialized_and_wait_does_not_block_them() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("startup-serial");
    let bin_dir = tmp.path.join("bin");
    let log_path = tmp.path.join("adb.log");
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()));
    std::env::set_var("FAKE_ADB_LOG", &log_path);
    std::env::set_var("FAKE_ADB_SER_LOCK", tmp.path.join("ser.lock"));

    write_script(&bin_dir, SERIAL_FAKE_ADB);
    let barrier = Arc::new(std::sync::Barrier::new(6));
    let mut handles = Vec::new();
    for _ in 0..6 {
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            barrier.wait();
            sawt_rust::adb::Manager::new("")
                .devices(Duration::from_secs(3), None)
                .unwrap()
        }));
    }
    for h in handles {
        assert_eq!(h.join().unwrap().len(), 1);
    }
    let log = fs::read_to_string(&log_path).unwrap_or_default();
    assert!(
        !log.contains("OVERLAP"),
        "short adb calls overlapped:\n{log}"
    );

    // A long-blocking wait-for-device only locks while spawning; a short
    // devices call must complete while it is still running.
    let _ = fs::remove_file(&log_path);
    write_script(&bin_dir, WAIT_FAKE_ADB);
    let cancel = Cancel::new();
    let wait_cancel = cancel.clone();
    let wait_thread =
        thread::spawn(move || sawt_rust::adb::Manager::new("SER").wait(Some(&wait_cancel)));
    assert!(wait_until(Duration::from_secs(2), || {
        count_calls(&log_path, "wait-for-device") >= 1
    }));
    let t_short = Instant::now();
    let devices = sawt_rust::adb::Manager::new("")
        .devices(Duration::from_secs(2), None)
        .unwrap();
    let short_elapsed = t_short.elapsed();
    assert_eq!(devices.len(), 1);
    assert!(
        short_elapsed < Duration::from_millis(700),
        "devices call blocked behind wait-for-device: {short_elapsed:?}"
    );
    let t_cancel = Instant::now();
    cancel.cancel();
    let wait_res = wait_thread.join().unwrap();
    assert!(wait_res.is_err(), "cancelled wait-for-device should fail");
    assert!(
        t_cancel.elapsed() < Duration::from_secs(1),
        "wait-for-device ignored cancellation: {:?}",
        t_cancel.elapsed()
    );
}

#[test]
fn devices_fresh_does_not_restart_server_when_device_is_present() {
    let _lock = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let tmp = TempDir::new("startup-norestart");
    let bin_dir = tmp.path.join("bin");
    let log_path = tmp.path.join("adb.log");
    write_script(&bin_dir, PRESENT_FAKE_ADB);
    std::env::set_var("PATH", format!("{}:/usr/bin:/bin", bin_dir.display()));
    std::env::set_var("FAKE_ADB_LOG", &log_path);
    let (devices, restarted, err) = sawt_rust::adb::devices_fresh(Duration::from_secs(2), None);
    assert!(err.is_none(), "unexpected error: {err:?}");
    assert!(!restarted);
    assert_eq!(devices.len(), 1);
    let log = fs::read_to_string(&log_path).unwrap_or_default();
    assert!(log.contains("devices -l"), "{log}");
    assert!(!log.contains("kill-server"), "unexpected restart:\n{log}");
    assert!(!log.contains("start-server"), "unexpected restart:\n{log}");
}
