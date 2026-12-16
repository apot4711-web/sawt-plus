#![allow(dead_code)]
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use sawt_rust::audio::{AudioSink, SourceStats};
use sawt_rust::json;
use sawt_rust::queue::QueueStats;

pub struct TempDir {
    pub path: PathBuf,
}

impl TempDir {
    pub fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "sawt-r1-test-{tag}-{}-{n}-{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn openssl_fingerprint(cert: &Path) -> String {
    let out = Command::new("openssl")
        .args([
            "x509",
            "-in",
            cert.to_str().unwrap(),
            "-noout",
            "-fingerprint",
            "-sha256",
        ])
        .output()
        .expect("run openssl x509");
    assert!(
        out.status.success(),
        "openssl x509 failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    let value = text.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
    value.replace(':', "").to_lowercase()
}

pub fn generate_cert(dir: &Path) -> (PathBuf, PathBuf, String) {
    let cert = dir.join("cert.pem");
    let key = dir.join("key.pem");
    let status = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-subj",
            "/CN=sawt-test",
            "-keyout",
            key.to_str().unwrap(),
            "-out",
            cert.to_str().unwrap(),
            "-days",
            "1",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("run openssl req");
    assert!(status.success(), "openssl req failed");
    let fp = openssl_fingerprint(&cert);
    assert_eq!(fp.len(), 64);
    (cert, key, fp)
}

pub struct MockPhone {
    pub child: Child,
    pub port: u16,
    pub events: PathBuf,
}

impl MockPhone {
    pub fn addr(&self) -> String {
        format!("127.0.0.1:{}", self.port)
    }

    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    pub fn event_list(&self) -> Vec<json::Value> {
        let Ok(text) = fs::read_to_string(&self.events) else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| json::parse(line).ok())
            .collect()
    }

    pub fn has_event(&self, name: &str) -> bool {
        self.event_list()
            .iter()
            .any(|v| v.get("event").and_then(|e| e.as_str()) == Some(name))
    }

    pub fn event(&self, name: &str) -> Option<json::Value> {
        self.event_list()
            .into_iter()
            .find(|v| v.get("event").and_then(|e| e.as_str()) == Some(name))
    }
}

impl Drop for MockPhone {
    fn drop(&mut self) {
        self.kill();
    }
}

#[allow(clippy::zombie_processes)] // MockPhone owns the child and kills/waits in Drop
pub fn start_mock_phone(
    dir: &Path,
    cert: &Path,
    key: &Path,
    mode: &str,
    extra: &[&str],
) -> MockPhone {
    static MOCK_COUNTER: AtomicU64 = AtomicU64::new(0);
    let unique = format!(
        "{mode}-{}-{}-{}",
        std::process::id(),
        MOCK_COUNTER.fetch_add(1, Ordering::Relaxed),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let port_file = dir.join(format!("port-{unique}.txt"));
    let events = dir.join(format!("events-{unique}.jsonl"));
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
            "--events",
            events.to_str().unwrap(),
            "--mode",
            mode,
        ])
        .args(extra)
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    let child = cmd.spawn().expect("spawn mock_phone.py");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(text) = fs::read_to_string(&port_file) {
            if let Ok(port) = text.trim().parse::<u16>() {
                return MockPhone {
                    child,
                    port,
                    events,
                };
            }
        }
        if Instant::now() >= deadline {
            let mut child = child;
            let _ = child.kill();
            let _ = child.wait();
            panic!("mock phone did not write port file");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub struct FakeSink {
    pub frames: Mutex<Vec<Vec<u8>>>,
    pub closed: AtomicU64,
    pub name: String,
}

impl FakeSink {
    pub fn new(name: &str) -> Arc<Self> {
        Arc::new(Self {
            frames: Mutex::new(Vec::new()),
            closed: AtomicU64::new(0),
            name: name.to_string(),
        })
    }

    pub fn frame_count(&self) -> usize {
        self.frames.lock().unwrap().len()
    }
}

impl AudioSink for FakeSink {
    fn write(&self, pcm: &[u8]) {
        self.frames.lock().unwrap().push(pcm.to_vec());
    }

    fn stats(&self) -> SourceStats {
        SourceStats {
            written: self
                .frames
                .lock()
                .unwrap()
                .iter()
                .map(|f| f.len() as u64)
                .sum(),
            dropped: 0,
            readers: 1,
        }
    }

    fn queue_stats(&self) -> QueueStats {
        QueueStats {
            depth: 0,
            max_depth: 0,
            capacity: 8,
            dropped: 0,
            oldest: None,
            newest: None,
            oldest_wall: None,
            newest_wall: None,
        }
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn close(&self) -> Result<(), String> {
        self.closed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

pub fn free_local_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

pub fn set_xdg_config(dir: &Path) {
    std::env::set_var("XDG_CONFIG_HOME", dir);
}

pub fn wait_until<F: FnMut() -> bool>(timeout: Duration, mut f: F) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

pub fn signal_term(pid: u32) {
    extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    // Safe: sends SIGTERM to a child process we spawned.
    unsafe {
        kill(pid as i32, 15);
    }
}
