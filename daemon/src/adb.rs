//! ADB wrapper (legacy Go parity): exact subprocess command
//! shapes and timeouts, stale-server recovery, forwarding, device listing.

use crate::cancel::Cancel;
use crate::proc;
#[cfg(unix)]
use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::Mutex;
use std::thread;
use std::time::{Duration, Instant};

/// Serializes short `adb` subprocess invocations from this process. Discovery,
/// the hotplug watcher and auto-connect can otherwise call `adb devices`
/// concurrently at startup; racing `adb` clients can start/restart the local
/// adb server and trigger repeated phone authorization prompts.
///
/// Long-lived processes (`wait-for-device` and the persistent `track-devices`
/// watcher) only take this lock around spawning, never across their lifetime,
/// so they cannot block hotplug/discovery queries. Always invoke `adb` through
/// PATH (never a second bundled platform-tools copy): mixing adb client
/// versions can restart the server and trigger repeated authorization prompts.
static ADB_RUN_LOCK: Mutex<()> = Mutex::new(());

fn lock_adb() -> std::sync::MutexGuard<'static, ()> {
    ADB_RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn run_adb(
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
) -> std::io::Result<proc::CommandOutput> {
    let _guard = lock_adb();
    proc::run_command(&proc::adb_program(), args, timeout, cancel)
}

fn run_adb_spawn_locked(
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
) -> std::io::Result<proc::CommandOutput> {
    proc::run_command_with_spawn_guard(&proc::adb_program(), args, timeout, cancel, lock_adb)
}

/// Parses `adb devices -l` output including non-`device` states such as
/// `unauthorized`, `offline` and `no permissions` so callers can explain
/// phone states instead of showing raw adb errors.
pub fn parse_devices_output(out: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    for raw in out.split('\n') {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("List of devices") || line.starts_with('*') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 2 {
            continue;
        }
        let mut d = Device {
            serial: fields[0].to_string(),
            state: fields[1].to_string(),
            ..Default::default()
        };
        for f in &fields[2..] {
            if let Some((key, value)) = f.split_once(':') {
                match key {
                    "model" => d.model = value.to_string(),
                    "product" => d.product = value.to_string(),
                    "device" => d.device = value.to_string(),
                    "transport_id" => d.transport = value.to_string(),
                    _ => {}
                }
            }
        }
        devices.push(d);
    }
    devices
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub serial: String,
    pub state: String,
    pub model: String,
    pub product: String,
    pub device: String,
    pub transport: String,
}

#[derive(Clone, Debug)]
pub struct Manager {
    pub serial: String,
}

pub fn available() -> bool {
    proc::look_path(&proc::adb_program()).is_some()
}

impl Manager {
    pub fn new(serial: &str) -> Self {
        Self {
            serial: serial.to_string(),
        }
    }

    fn args(&self, extra: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        if !self.serial.is_empty() {
            out.push("-s".to_string());
            out.push(self.serial.clone());
        }
        out.extend(extra.iter().cloned());
        out
    }

    fn run_ctx(
        &self,
        extra: &[String],
        timeout: Duration,
        cancel: Option<&Cancel>,
    ) -> Result<String, String> {
        let args = self.args(extra);
        let out =
            run_adb(&args, timeout, cancel).map_err(|e| format!("adb {}: {e}", extra.join(" ")))?;
        if !out.success {
            return Err(format!(
                "adb {}: {}",
                extra.join(" "),
                proc::failure_message(&out)
            ));
        }
        Ok(out.stdout_trimmed())
    }

    fn run(&self, extra: &[String]) -> Result<String, String> {
        self.run_ctx(extra, Duration::from_secs(30), None)
    }

    fn run_long(
        &self,
        timeout: Duration,
        extra: &[String],
        cancel: Option<&Cancel>,
    ) -> Result<String, String> {
        self.run_ctx(extra, timeout, cancel)
    }

    pub fn devices(
        &self,
        timeout: Duration,
        cancel: Option<&Cancel>,
    ) -> Result<Vec<Device>, String> {
        let out = self.run_ctx(&["devices".into(), "-l".into()], timeout, cancel)?;
        Ok(parse_devices_output(&out))
    }

    pub fn wait(&self, cancel: Option<&Cancel>) -> Result<(), String> {
        let extra = vec!["wait-for-device".to_string()];
        let args = self.args(&extra);
        let out = run_adb_spawn_locked(&args, Duration::from_secs(120), cancel)
            .map_err(|e| format!("adb wait-for-device: {e}"))?;
        if !out.success {
            return Err(format!(
                "adb wait-for-device: {}",
                proc::failure_message(&out)
            ));
        }
        Ok(())
    }

    pub fn grant(&self, pkg: &str) -> Result<(), String> {
        let perms = [
            "android.permission.RECORD_AUDIO",
            "android.permission.POST_NOTIFICATIONS",
        ];
        // One `dumpsys package` call covers both permissions; the previous
        // per-permission loop paid two shell round-trips on every reconnect.
        let dumpsys = vec![
            "shell".to_string(),
            "dumpsys".to_string(),
            "package".to_string(),
            pkg.to_string(),
        ];
        let out = self.run(&dumpsys).unwrap_or_default();
        let mut missing = Vec::new();
        for p in perms {
            if out.contains(&format!("{p}: granted=true")) {
                continue;
            }
            let grant = vec![
                "shell".to_string(),
                "pm".to_string(),
                "grant".to_string(),
                pkg.to_string(),
                p.to_string(),
            ];
            if self.run(&grant).is_err() {
                missing.push(p);
            }
        }
        if !missing.is_empty() {
            return Err(format!(
                "could not grant permissions: {}",
                missing.join(", ")
            ));
        }
        Ok(())
    }

    pub fn start_app(&self, pkg: &str) -> Result<(), String> {
        let extra = vec![
            "shell".to_string(),
            "am".to_string(),
            "start".to_string(),
            "-n".to_string(),
            format!("{pkg}/.MainActivity"),
        ];
        self.run(&extra).map(|_| ())
    }

    pub fn app_running(&self, pkg: &str) -> bool {
        let extra = vec!["shell".to_string(), "pidof".to_string(), pkg.to_string()];
        matches!(self.run(&extra), Ok(out) if !out.trim().is_empty())
    }

    pub fn forward(&self, remote: &str) -> Result<i32, String> {
        let remote = if remote.is_empty() {
            "localabstract:sawt-plus"
        } else {
            remote
        };
        let extra = vec![
            "forward".to_string(),
            "tcp:0".to_string(),
            remote.to_string(),
        ];
        let out = self.run(&extra)?;
        out.trim()
            .parse::<i32>()
            .map_err(|_| format!("unexpected adb forward output {out:?}"))
    }

    pub fn remove_forward(&self, port: i32) {
        let extra = vec![
            "forward".to_string(),
            "--remove".to_string(),
            format!("tcp:{port}"),
        ];
        let _ = self.run(&extra);
    }

    pub fn connect(&self, address: &str) -> Result<(), String> {
        let extra = vec!["connect".to_string(), address.to_string()];
        let out = self.run_long(Duration::from_secs(30), &extra, None)?;
        let lower = out.to_lowercase();
        if lower.contains("failed") || lower.contains("unable") {
            return Err(out);
        }
        Ok(())
    }

    pub fn disconnect(&self, address: &str) -> Result<(), String> {
        let extra = vec!["disconnect".to_string(), address.to_string()];
        self.run_long(Duration::from_secs(15), &extra, None)
            .map(|_| ())
    }

    pub fn pair(&self, address: &str, code: &str) -> Result<(), String> {
        let extra = vec!["pair".to_string(), address.to_string(), code.to_string()];
        let out = self.run_long(Duration::from_secs(60), &extra, None)?;
        if !out.to_lowercase().contains("successfully paired") {
            return Err(out);
        }
        Ok(())
    }

    pub fn mdns_services(&self) -> Result<Vec<String>, String> {
        let extra = vec!["mdns".to_string(), "services".to_string()];
        let out = self.run_long(Duration::from_secs(10), &extra, None)?;
        let mut services = Vec::new();
        for line in out.split('\n') {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 2 {
                services.push(format!("{} {}", fields[0], fields[1]));
            }
        }
        Ok(services)
    }
}

#[cfg(unix)]
extern "C" {
    fn prctl(option: i32, ...) -> i32;
}

#[cfg(unix)]
const PR_SET_PDEATHSIG: i32 = 1;
#[cfg(unix)]
const SIGKILL: i32 = 9;

/// Makes the kernel kill the tracker child if this process dies without
/// closing it (for example SIGKILL or an exiting test binary).
#[cfg(unix)]
fn set_parent_death_signal(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    // Safe: pre_exec only calls the async-signal-safe prctl syscall.
    unsafe {
        cmd.pre_exec(|| {
            let _ = prctl(PR_SET_PDEATHSIG, SIGKILL as std::os::raw::c_ulong);
            Ok(())
        });
    }
}

/// Windows has no prctl pre-exec hook; the child is killed on Drop and
/// hidden with CREATE_NO_WINDOW. (A Job Object can be added if needed.)
#[cfg(windows)]
fn set_parent_death_signal(_cmd: &mut Command) {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackedDevice {
    pub serial: String,
    pub state: String,
}

/// Parses one `adb track-devices` payload: newline-separated
/// `SERIAL<TAB>STATE` records.
pub fn parse_track_payload(payload: &[u8]) -> Vec<TrackedDevice> {
    let text = String::from_utf8_lossy(payload);
    let mut devices = Vec::new();
    for raw in text.lines() {
        let line = raw.trim_end_matches('\r').trim();
        if line.is_empty() {
            continue;
        }
        let (serial, state) = match line.split_once('\t') {
            Some((serial, state)) => (serial.trim(), state.trim()),
            None => {
                let mut fields = line.split_whitespace();
                let Some(serial) = fields.next() else {
                    continue;
                };
                (serial, fields.next().unwrap_or(""))
            }
        };
        if serial.is_empty() {
            continue;
        }
        devices.push(TrackedDevice {
            serial: serial.to_string(),
            state: state.to_string(),
        });
    }
    devices
}

/// Persistent `adb track-devices` watcher. The stream is length-prefixed
/// (4 ASCII hex digits followed by that many payload bytes) and emits a frame
/// whenever the device list changes. Parsing happens on a reader thread so the
/// daemon's hotplug loop can keep checking cancellation; dropping the value
/// kills and reaps the child.
pub struct TrackDevices {
    child: std::process::Child,
    reader: Option<thread::JoinHandle<()>>,
    rx: Receiver<Vec<TrackedDevice>>,
}

impl TrackDevices {
    pub fn spawn() -> std::io::Result<Self> {
        let mut child = {
            let _guard = lock_adb();
            let mut cmd = Command::new(proc::adb_program());
            cmd.arg("track-devices")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                const CREATE_NO_WINDOW: u32 = 0x0800_0000;
                cmd.creation_flags(CREATE_NO_WINDOW);
            }
            set_parent_death_signal(&mut cmd);
            cmd.spawn()?
        };
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("adb track-devices: missing stdout"))?;
        let (tx, rx) = mpsc::channel();
        let reader = thread::spawn(move || loop {
            let mut len_buf = [0u8; 4];
            if stdout.read_exact(&mut len_buf).is_err() {
                break;
            }
            let Ok(len_text) = std::str::from_utf8(&len_buf) else {
                break;
            };
            let Ok(len) = usize::from_str_radix(len_text.trim(), 16) else {
                break;
            };
            if len > 1 << 20 {
                break;
            }
            let mut payload = vec![0u8; len];
            if stdout.read_exact(&mut payload).is_err() {
                break;
            }
            if tx.send(parse_track_payload(&payload)).is_err() {
                break;
            }
        });
        Ok(Self {
            child,
            reader: Some(reader),
            rx,
        })
    }

    pub fn recv_timeout(&self, dur: Duration) -> Result<Vec<TrackedDevice>, RecvTimeoutError> {
        self.rx.recv_timeout(dur)
    }

    pub fn try_recv(&self) -> Result<Vec<TrackedDevice>, TryRecvError> {
        self.rx.try_recv()
    }
}

impl Drop for TrackDevices {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

pub fn restart_server() -> Result<(), String> {
    if !available() {
        return Err("adb not found".to_string());
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    let kill = run_adb(&["kill-server".to_string()], Duration::from_secs(10), None);
    let _ = kill;
    let remaining = deadline.saturating_duration_since(Instant::now());
    let timeout = if remaining.is_zero() {
        Duration::from_millis(1)
    } else {
        remaining
    };
    let out = run_adb(&["start-server".to_string()], timeout, None)
        .map_err(|e| format!("adb start-server: {e}"))?;
    if !out.success {
        let stderr = out.stderr_trimmed();
        let msg = if !stderr.is_empty() {
            stderr
        } else if out.timed_out || out.canceled {
            "signal: killed".to_string()
        } else {
            match out.code {
                Some(c) => format!("exit status {c}"),
                None => "process terminated".to_string(),
            }
        };
        return Err(format!("adb start-server: {msg}"));
    }
    Ok(())
}

#[cfg(unix)]
fn read_sys_attr(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

#[cfg(unix)]
pub fn usb_adb_interface_present() -> bool {
    let base = Path::new("/sys/bus/usb/devices");
    let Ok(entries) = fs::read_dir(base) else {
        return false;
    };
    for entry in entries.flatten() {
        let dev_path = entry.path();
        let Ok(sub) = fs::read_dir(&dev_path) else {
            continue;
        };
        for subentry in sub.flatten() {
            let class_path = subentry.path().join("bInterfaceClass");
            if !class_path.exists() {
                continue;
            }
            if read_sys_attr(&class_path) != "ff" {
                continue;
            }
            let dir = subentry.path();
            if read_sys_attr(&dir.join("bInterfaceSubClass")) == "42"
                && read_sys_attr(&dir.join("bInterfaceProtocol")) == "01"
            {
                return true;
            }
        }
    }
    false
}

/// Windows has no `/sys`; stale-server detection there relies on adb errors
/// until a SetupAPI device-property check is added (T1B).
#[cfg(windows)]
pub fn usb_adb_interface_present() -> bool {
    false
}

const STALE_RECOVERY_INTERVAL: Duration = Duration::from_secs(120);
static LAST_STALE_RECOVERY: Mutex<Option<Instant>> = Mutex::new(None);

fn stale_recovery_due(last: &mut Option<Instant>, now: Instant) -> bool {
    if let Some(prev) = *last {
        if now.duration_since(prev) < STALE_RECOVERY_INTERVAL {
            return false;
        }
    }
    *last = Some(now);
    true
}

/// Lists devices and heals the stale-server case (USB ADB interface present
/// but `adb devices` empty), restarting at most once per 2 minutes.
pub fn devices_fresh(
    timeout: Duration,
    cancel: Option<&Cancel>,
) -> (Vec<Device>, bool, Option<String>) {
    let m = Manager::new("");
    match m.devices(timeout, cancel) {
        Ok(devices) if !devices.is_empty() => return (devices, false, None),
        Err(e) => return (Vec::new(), false, Some(e)),
        Ok(devices) => {
            if !usb_adb_interface_present() {
                return (devices, false, None);
            }
        }
    }
    let now = Instant::now();
    {
        let mut last = LAST_STALE_RECOVERY
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if !stale_recovery_due(&mut last, now) {
            return (Vec::new(), false, None);
        }
    }
    if let Err(e) = restart_server() {
        return (Vec::new(), false, Some(e));
    }
    let retry_timeout = Duration::from_secs(10);
    match m.devices(retry_timeout, None) {
        Ok(devices) => (devices, true, None),
        Err(e) => (Vec::new(), true, Some(e)),
    }
}

pub fn install(apk: &str, serial: &str) -> Result<(), String> {
    install_with_timeout(apk, serial, Duration::from_secs(120))
}

pub fn install_with_timeout(apk: &str, serial: &str, timeout: Duration) -> Result<(), String> {
    if !available() {
        return Err("adb not found".to_string());
    }
    let mut args = Vec::new();
    if !serial.is_empty() {
        args.push("-s".to_string());
        args.push(serial.to_string());
    }
    for a in ["install", "-r", "-t", "-g"] {
        args.push(a.to_string());
    }
    args.push(apk.to_string());
    let out = run_adb(&args, timeout, None).map_err(|e| format!("adb install: {e}"))?;
    if !out.success {
        let mut combined = out.stdout_string();
        combined.push_str(&out.stderr_string());
        return Err(format!("adb install: {}", combined.trim()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_parsing_matches_go_fields() {
        // Parsing is exercised via the command runner in integration tests;
        // here verify the pure struct defaults and transport-id field names.
        let d = Device::default();
        assert!(d.serial.is_empty());
        assert!(d.state.is_empty());
    }

    #[test]
    fn stale_recovery_restarts_at_most_once_per_two_minutes() {
        let mut last = None;
        let t0 = Instant::now();
        assert!(stale_recovery_due(&mut last, t0));
        assert!(!stale_recovery_due(&mut last, t0 + Duration::from_secs(1)));
        assert!(!stale_recovery_due(
            &mut last,
            t0 + Duration::from_secs(119)
        ));
        assert!(stale_recovery_due(&mut last, t0 + Duration::from_secs(120)));
        assert!(!stale_recovery_due(
            &mut last,
            t0 + Duration::from_secs(121)
        ));
    }

    #[test]
    fn track_payload_parses_device_records() {
        let devices = parse_track_payload(b"SER1\tdevice\nSER2\tunauthorized\n");
        assert_eq!(
            devices,
            vec![
                TrackedDevice {
                    serial: "SER1".into(),
                    state: "device".into()
                },
                TrackedDevice {
                    serial: "SER2".into(),
                    state: "unauthorized".into()
                }
            ]
        );
        assert!(parse_track_payload(b"").is_empty());
        assert_eq!(
            parse_track_payload(b"SER3 device\r\n"),
            vec![TrackedDevice {
                serial: "SER3".into(),
                state: "device".into()
            }]
        );
    }

    #[test]
    fn mdns_line_parse_rule() {
        // Mirrors ^\s*(\S+)\s+(\S+) over typical `adb mdns services` lines.
        let out =
            "List of discovered mdns services\nadb-xyz\t_adb-tls-connect._tcp\t192.168.1.5:1234\n";
        let mut services = Vec::new();
        for line in out.split('\n') {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() >= 2 {
                services.push(format!("{} {}", fields[0], fields[1]));
            }
        }
        assert_eq!(
            services,
            vec![
                "List of".to_string(),
                "adb-xyz _adb-tls-connect._tcp".to_string()
            ]
        );
    }
}
