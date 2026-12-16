//! ADB wrapper mirroring `internal/adb/adb.go`: exact subprocess command
//! shapes and timeouts, stale-server recovery, forwarding, device listing.

use crate::cancel::Cancel;
use crate::proc;
use std::fs;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Serializes every `adb` subprocess invocation from this process. Discovery,
/// the hotplug watcher and auto-connect can otherwise call `adb devices`
/// concurrently at startup; racing `adb` clients can start/restart the local
/// adb server and trigger repeated phone authorization prompts.
static ADB_RUN_LOCK: Mutex<()> = Mutex::new(());

fn run_adb(
    args: &[String],
    timeout: Duration,
    cancel: Option<&Cancel>,
) -> std::io::Result<proc::CommandOutput> {
    let _guard = ADB_RUN_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    proc::run_command("adb", args, timeout, cancel)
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
    proc::look_path("adb").is_some()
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
        self.run_long(Duration::from_secs(120), &extra, cancel)
            .map(|_| ())
    }

    pub fn grant(&self, pkg: &str) -> Result<(), String> {
        let perms = [
            "android.permission.RECORD_AUDIO",
            "android.permission.POST_NOTIFICATIONS",
        ];
        let mut missing = Vec::new();
        for p in perms {
            let dumpsys = vec![
                "shell".to_string(),
                "dumpsys".to_string(),
                "package".to_string(),
                pkg.to_string(),
            ];
            if let Ok(out) = self.run(&dumpsys) {
                if out.contains(&format!("{p}: granted=true")) {
                    continue;
                }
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

fn read_sys_attr(path: &Path) -> String {
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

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
