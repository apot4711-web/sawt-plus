//! Daemon state machine (legacy Go parity): discovery,
//! pairing, Wi-Fi/WSS reconnect + rediscovery, USB/ADB transport + hotplug,
//! audio pipeline, status/JSON, event bus, logs and config persistence.

use crate::adb;
use crate::audio::{AudioDiagnostics, AudioSink, WriterSnapshot};
use crate::cancel::Cancel;
use crate::config::{self, Config, DeviceEntry};
use crate::discovery;
use crate::discovery::Device as DiscoveryDevice;
use crate::dsp;
use crate::powersave;
use crate::protocol::{self, Message};
use crate::timefmt;
use crate::tls;
use crate::ws::{self, WsConn, WsMessage};
use crate::USER_AGENT;
use std::collections::HashMap;
use std::fs::File;
use std::io::Write;
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

pub const ERR_PAIR_REQUIRED: &str = "device requires pairing";
pub const ERR_NO_DEVICE: &str = "no device selected";
pub const ERR_CLOSED: &str = "daemon is shut down";

const ACTIVE_WINDOW: Duration = Duration::from_secs(3);
const STATUS_PUSH_INTERVAL: Duration = Duration::from_millis(500);
const WS_HANDSHAKE_READ_BYTES: usize = 64 * 1024;
const WS_READ_LIMIT_FACTOR: i64 = 4;
const MAX_WS_READ_BYTES: i64 = 256 * 1024;
const PAIR_BASE_BACKOFF: Duration = Duration::from_secs(2);
const PAIR_MAX_BACKOFF: Duration = Duration::from_secs(60);
const PAIR_MAX_FAILS: usize = 8;
const PAIR_LOCKOUT: Duration = Duration::from_secs(5 * 60);
const ADB_HOTPLUG_INTERVAL: Duration = Duration::from_secs(3);
const ADB_HOTPLUG_INITIAL_DELAY: Duration = Duration::from_millis(150);
const ADB_HOTPLUG_POLL_SLICE: Duration = Duration::from_millis(100);
const ADB_RECONNECT_BASE_BACKOFF: Duration = Duration::from_secs(1);
const ADB_RECONNECT_MAX_BACKOFF: Duration = Duration::from_secs(2);
const ADB_RECONNECT_RESET_AFTER: Duration = Duration::from_secs(5);
const ADB_SERVICE_RETRY_BASE: Duration = Duration::from_millis(250);
const ADB_SERVICE_RETRY_MAX: Duration = Duration::from_secs(1);
const ADB_PRESENCE_CHECK_INTERVAL: Duration = Duration::from_secs(5);
const WIFI_RECONNECT_BASE_BACKOFF: Duration = Duration::from_millis(500);
const WIFI_RECONNECT_MAX_BACKOFF: Duration = Duration::from_secs(2);
const TRANSPORT_FALLBACK_DEBOUNCE: Duration = Duration::from_millis(150);
const TRANSPORT_TAKEOVER_DEBOUNCE: Duration = Duration::from_millis(250);
const TRANSPORT_SWITCH_MIN_DWELL: Duration = Duration::from_millis(800);
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);

fn clamp_retry_after(d: Duration) -> Duration {
    d.min(MAX_RETRY_AFTER)
}

fn retry_after_from_secs(secs: i64) -> Duration {
    if secs <= 0 {
        Duration::ZERO
    } else {
        Duration::from_secs((secs as u64).min(MAX_RETRY_AFTER.as_secs()))
    }
}

/// Automatic rediscovery cadence for a saved Wi-Fi stream: try once right
/// after the first failed connection, then every 10 consecutive failures.
fn wifi_rediscover_due(failures: usize) -> bool {
    failures == 1 || (failures >= 10 && failures.is_multiple_of(10))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Discovering,
    Pairing,
    Connecting,
    Streaming,
    Reconnecting,
    Error,
}

enum AdbStreamOutcome {
    /// The connection delivered audio/data and ended, or setup/connect failed;
    /// return to the outer reconnect loop so setup runs again.
    Ended(Result<(), String>),
    /// The local forward accepted the TCP connection but the remote closed or
    /// failed before sending any audio: the phone app service is not ready yet.
    NotReady(String),
}

struct AdbForwardGuard<'a> {
    manager: &'a adb::Manager,
    port: i32,
}

impl Drop for AdbForwardGuard<'_> {
    fn drop(&mut self) {
        self.manager.remove_forward(self.port);
    }
}

fn is_adb_conn_reset(err: &std::io::Error) -> bool {
    matches!(
        err.kind(),
        std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
            | std::io::ErrorKind::BrokenPipe
    )
}

/// True for faults that need user action (missing adb, permission/auth/TLS
/// errors, protocol/security failures) and must stay a red Error state. Transient
/// stream ends and unreachable saved phones use the calm Reconnecting state.
fn error_needs_action(err: &str) -> bool {
    let l = err.to_ascii_lowercase();
    const REAL: &[&str] = &[
        "tls:",
        "tls handshake",
        "certificate",
        "fingerprint",
        "read limit",
        "unexpected handshake",
        "device error:",
        "adb: adb not found",
        "adb not found",
        "unauthorized",
        "no permissions",
        "permission denied",
        "udev",
        "device offline",
        "adb auth:",
        "protocol error",
        "invalid api token",
    ];
    REAL.iter().any(|p| l.contains(p))
}

impl State {
    pub fn as_str(&self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Discovering => "discovering",
            State::Pairing => "pairing",
            State::Connecting => "connecting",
            State::Streaming => "streaming",
            State::Reconnecting => "reconnecting",
            State::Error => "error",
        }
    }
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: SystemTime,
    pub level: String,
    pub message: String,
}

#[derive(Clone, Debug)]
pub struct Status {
    pub state: State,
    pub device: String,
    pub device_id: String,
    pub address: String,
    pub transport: String,
    pub source: String,
    pub rate: i32,
    pub channels: i32,
    pub frame_ms: i32,
    pub clients: i32,
    pub rtt_ms: i64,
    pub frames: u64,
    pub bytes: u64,
    pub dropped: u64,
    pub gain: f64,
    pub mute: bool,
    pub since: SystemTime,
    pub last_frame_at: Option<SystemTime>,
    pub active: bool,
    pub error: String,
    pub queue_depth: usize,
    pub queue_max_depth: usize,
    pub queue_capacity: usize,
    pub queue_dropped: u64,
    pub queue_oldest_at: Option<SystemTime>,
    pub queue_newest_at: Option<SystemTime>,
    pub queue_oldest_age_ms: Option<i64>,
    pub queue_newest_age_ms: Option<i64>,
    pub audio_engine: Option<AudioDiagnostics>,
}

impl Status {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        let mut fields: Vec<(String, J)> = Vec::with_capacity(30);
        let mut add = |k: &str, v: J| fields.push((k.to_string(), v));
        add("state", J::str(self.state.as_str()));
        add("device", J::str(&self.device));
        add("device_id", J::str(&self.device_id));
        add("address", J::str(&self.address));
        add("transport", J::str(&self.transport));
        add("source", J::str(&self.source));
        add("rate", J::Int(self.rate as i64));
        add("channels", J::Int(self.channels as i64));
        add("frame_ms", J::Int(self.frame_ms as i64));
        add("clients", J::Int(self.clients as i64));
        add("rtt_ms", J::Int(self.rtt_ms));
        add("frames", J::UInt(self.frames));
        add("bytes", J::UInt(self.bytes));
        add("dropped", J::UInt(self.dropped));
        add("gain", J::Float(self.gain));
        add("mute", J::Bool(self.mute));
        add("since", J::str(timefmt::format_rfc3339_nano(self.since)));
        let last_frame = self
            .last_frame_at
            .map(timefmt::format_rfc3339_nano)
            .unwrap_or_else(|| timefmt::GO_ZERO_TIME.to_string());
        add("last_frame_at", J::str(last_frame));
        add("active", J::Bool(self.active));
        if !self.error.is_empty() {
            add("error", J::str(&self.error));
        }
        add("queue_depth", J::UInt(self.queue_depth as u64));
        add("queue_max_depth", J::UInt(self.queue_max_depth as u64));
        add("queue_capacity", J::UInt(self.queue_capacity as u64));
        add("queue_dropped", J::UInt(self.queue_dropped));
        if let Some(at) = self.queue_oldest_at {
            add("queue_oldest_at", J::str(timefmt::format_rfc3339_nano(at)));
        }
        if let Some(at) = self.queue_newest_at {
            add("queue_newest_at", J::str(timefmt::format_rfc3339_nano(at)));
        }
        if let Some(ms) = self.queue_oldest_age_ms {
            add("queue_oldest_age_ms", J::Int(ms));
        }
        if let Some(ms) = self.queue_newest_age_ms {
            add("queue_newest_age_ms", J::Int(ms));
        }
        if let Some(diag) = &self.audio_engine {
            add("audio_engine", diag.to_j());
        }
        J::Obj(fields)
    }

    pub fn to_json(&self) -> String {
        self.to_j().compact()
    }

    pub fn to_pretty_json(&self) -> String {
        self.to_j().pretty()
    }
}

impl LogEntry {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            (
                "time".to_string(),
                J::str(timefmt::format_rfc3339_nano(self.time)),
            ),
            ("level".to_string(), J::str(&self.level)),
            ("message".to_string(), J::str(&self.message)),
        ])
    }
}

pub fn logs_to_j(logs: &[LogEntry]) -> crate::json::J {
    crate::json::J::Arr(logs.iter().map(LogEntry::to_j).collect())
}

impl Status {
    pub fn from_json_value(v: &crate::json::Value) -> Result<Status, String> {
        use crate::json::Value;
        let obj = v;
        let is_null = matches!(obj, Value::Null);
        if !is_null && !matches!(obj, Value::Object(_)) {
            return Err("daemon status is not a JSON object".to_string());
        }
        let s = |key: &str| -> String {
            obj.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let i = |key: &str| -> i64 { obj.get(key).and_then(Value::as_i64).unwrap_or(0) };
        let u = |key: &str| -> u64 {
            obj.get(key)
                .and_then(|x| x.as_u64().or_else(|| x.as_i64().map(|v| v.max(0) as u64)))
                .unwrap_or(0)
        };
        let b = |key: &str| -> bool { obj.get(key).and_then(Value::as_bool).unwrap_or(false) };
        let f = |key: &str| -> f64 { obj.get(key).and_then(Value::as_f64).unwrap_or(0.0) };
        let state_str = s("state");
        let state = match state_str.as_str() {
            "idle" => State::Idle,
            "discovering" => State::Discovering,
            "pairing" => State::Pairing,
            "connecting" => State::Connecting,
            "streaming" => State::Streaming,
            "reconnecting" => State::Reconnecting,
            "error" => State::Error,
            _ => State::Idle,
        };
        let since = obj
            .get("since")
            .and_then(Value::as_str)
            .and_then(timefmt::parse_rfc3339_nano)
            .unwrap_or(std::time::UNIX_EPOCH);
        let last_frame_at = obj
            .get("last_frame_at")
            .and_then(Value::as_str)
            .filter(|t| *t != timefmt::GO_ZERO_TIME)
            .and_then(timefmt::parse_rfc3339_nano);
        let queue_oldest_at = obj
            .get("queue_oldest_at")
            .and_then(Value::as_str)
            .and_then(timefmt::parse_rfc3339_nano);
        let queue_newest_at = obj
            .get("queue_newest_at")
            .and_then(Value::as_str)
            .and_then(timefmt::parse_rfc3339_nano);
        let opt_i64 = |key: &str| -> Option<i64> {
            obj.get(key)
                .filter(|v| !matches!(v, Value::Null))
                .and_then(|v| v.as_i64())
        };
        let st = Status {
            state,
            device: s("device"),
            device_id: s("device_id"),
            address: s("address"),
            transport: s("transport"),
            source: s("source"),
            rate: i("rate") as i32,
            channels: i("channels") as i32,
            frame_ms: i("frame_ms") as i32,
            clients: i("clients") as i32,
            rtt_ms: i("rtt_ms"),
            frames: u("frames"),
            bytes: u("bytes"),
            dropped: u("dropped"),
            gain: f("gain"),
            mute: b("mute"),
            since,
            last_frame_at,
            active: b("active"),
            error: s("error"),
            queue_depth: u("queue_depth") as usize,
            queue_max_depth: u("queue_max_depth") as usize,
            queue_capacity: u("queue_capacity") as usize,
            queue_dropped: u("queue_dropped"),
            queue_oldest_at,
            queue_newest_at,
            queue_oldest_age_ms: opt_i64("queue_oldest_age_ms"),
            queue_newest_age_ms: opt_i64("queue_newest_age_ms"),
            audio_engine: obj
                .get("audio_engine")
                .and_then(AudioDiagnostics::from_json_value),
        };
        if st.rate == 0 && st.channels == 0 && st.frame_ms == 0 {
            // Preserve zero values from a server as-is (the CLI only formats
            // them); no normalization on the client side.
        }
        Ok(st)
    }

    pub fn from_json_str(text: &str) -> Result<Status, String> {
        let v = crate::json::parse(text)?;
        Status::from_json_value(&v)
    }
}

impl LogEntry {
    pub fn from_json_value(v: &crate::json::Value) -> Result<LogEntry, String> {
        let time = v
            .get("time")
            .and_then(crate::json::Value::as_str)
            .and_then(timefmt::parse_rfc3339_nano)
            .unwrap_or(std::time::UNIX_EPOCH);
        Ok(LogEntry {
            time,
            level: v
                .get("level")
                .and_then(crate::json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
            message: v
                .get("message")
                .and_then(crate::json::Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
    }
}

#[derive(Clone, Debug)]
pub struct SavedDevice {
    pub id: String,
    pub name: String,
    pub address: String,
    pub active: bool,
}

impl SavedDevice {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        J::Obj(vec![
            ("id".to_string(), J::str(&self.id)),
            ("name".to_string(), J::str(&self.name)),
            ("address".to_string(), J::str(&self.address)),
            ("active".to_string(), J::Bool(self.active)),
        ])
    }
}

#[derive(Clone, Debug)]
pub struct Event {
    pub kind: String,
    pub status: Status,
    pub log: Option<LogEntry>,
    pub devices: Option<Vec<DiscoveryDevice>>,
}

impl Event {
    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        let mut fields = vec![
            ("type".to_string(), J::str(&self.kind)),
            ("status".to_string(), self.status.to_j()),
        ];
        if let Some(log) = &self.log {
            fields.push(("log".to_string(), log.to_j()));
        }
        if let Some(devices) = &self.devices {
            // Go's `json:"devices,omitempty"` omits an empty slice.
            if !devices.is_empty() {
                fields.push((
                    "devices".to_string(),
                    J::Arr(devices.iter().map(|d| d.to_j()).collect()),
                ));
            }
        }
        J::Obj(fields)
    }

    pub fn to_json(&self) -> String {
        self.to_j().compact()
    }
}

#[derive(Clone, Debug)]
struct PairThrottleState {
    fails: usize,
    backoff: Duration,
    blocked_until: Option<Instant>,
}

#[derive(Clone)]
struct StatusState {
    state: State,
    device: String,
    device_id: String,
    address: String,
    transport: String,
    source: String,
    rate: i32,
    channels: i32,
    frame_ms: i32,
    clients: i32,
    since: SystemTime,
    last_frame_at: Option<SystemTime>,
    error: String,
    last_status_broadcast: Option<Instant>,
}

struct Lifecycle {
    closed: bool,
    threads: Vec<JoinHandle<()>>,
}

#[derive(Default)]
struct TransportMonitor {
    absent_adb_since: Option<Instant>,
    present_usb: Option<(String, Instant)>,
}

impl TransportMonitor {
    fn reset(&mut self) {
        self.absent_adb_since = None;
        self.present_usb = None;
    }
}

struct Inner {
    cfg: RwLock<Config>,
    status: Mutex<StatusState>,
    source: Mutex<Option<Arc<dyn AudioSink>>>,
    logs: Mutex<Vec<LogEntry>>,
    pair_throttle: Mutex<HashMap<String, PairThrottleState>>,
    subs: Mutex<HashMap<u64, SyncSender<Event>>>,
    feeds: Mutex<HashMap<u64, SyncSender<Vec<u8>>>>,
    next_sub_id: AtomicU64,
    stream_cancel: Mutex<Option<Cancel>>,
    stream_mu: Mutex<()>,
    lifecycle: Mutex<Lifecycle>,
    base_cancel: Cancel,
    frames: AtomicU64,
    bytes: AtomicU64,
    dropped: AtomicU64,
    rtt: AtomicI64,
    last_target: Mutex<String>,
    last_wifi_target: Mutex<String>,
    last_transport_switch: Mutex<Option<Instant>>,
    failed_adb_serial: Mutex<Option<String>>,
    user_disconnected: AtomicBool,
    log_out: Mutex<Option<Box<dyn Write + Send>>>,
    adb_running_hint: AtomicBool,
    adb_no_launch_hint: AtomicBool,
    power_save_warned: AtomicBool,
    mdns_hint_override: Option<String>,
    #[cfg(test)]
    rediscover_hook: Mutex<Option<RediscoverHook>>,
    #[cfg_attr(windows, allow(dead_code))]
    source_init_mu: Mutex<()>,
}

#[cfg(test)]
type RediscoverHook =
    Box<dyn FnMut(Instant, &Cancel) -> (Vec<DiscoveryDevice>, Option<String>) + Send>;

/// Options mostly for deterministic tests (production `Daemon::new` uses
/// `start_hotplug: true`, no source override, mDNS hint enabled).
pub struct DaemonOptions {
    pub start_hotplug: bool,
    pub source: Option<Arc<dyn AudioSink>>,
    /// None = real mDNS hint browse; Some(s) overrides ("" = no hint).
    pub mdns_hint: Option<String>,
}

impl Default for DaemonOptions {
    fn default() -> Self {
        Self {
            start_hotplug: true,
            source: None,
            mdns_hint: None,
        }
    }
}

#[derive(Clone)]
pub struct Daemon {
    inner: Arc<Inner>,
}

pub struct EventReceiver {
    rx: Receiver<Event>,
    id: u64,
    inner: Arc<Inner>,
}

impl EventReceiver {
    pub fn try_recv(&self) -> Result<Event, TryRecvError> {
        self.rx.try_recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Event, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }

    pub fn cancel(mut self) {
        self.unregister();
    }

    fn unregister(&mut self) {
        if self.id != 0 {
            let id = self.id;
            self.id = 0;
            self.inner
                .subs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    }
}

impl Drop for EventReceiver {
    fn drop(&mut self) {
        self.unregister();
    }
}

pub struct FeedReceiver {
    rx: Receiver<Vec<u8>>,
    id: u64,
    inner: Arc<Inner>,
}

impl FeedReceiver {
    pub fn try_recv(&self) -> Result<Vec<u8>, TryRecvError> {
        self.rx.try_recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<Vec<u8>, RecvTimeoutError> {
        self.rx.recv_timeout(timeout)
    }

    pub fn cancel(mut self) {
        self.unregister();
    }

    fn unregister(&mut self) {
        if self.id != 0 {
            let id = self.id;
            self.id = 0;
            self.inner
                .feeds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id);
        }
    }
}

impl Drop for FeedReceiver {
    fn drop(&mut self) {
        self.unregister();
    }
}

impl Daemon {
    pub fn new(cfg: Config) -> Self {
        Self::with_options(cfg, DaemonOptions::default())
    }

    pub fn with_options(cfg: Config, options: DaemonOptions) -> Self {
        let now = SystemTime::now();
        let state = StatusState {
            state: State::Idle,
            device: String::new(),
            device_id: String::new(),
            address: String::new(),
            transport: String::new(),
            source: cfg.audio.source_name.clone(),
            rate: cfg.audio.rate,
            channels: cfg.audio.channels,
            frame_ms: cfg.audio.frame_ms,
            clients: 0,
            since: now,
            last_frame_at: None,
            error: String::new(),
            last_status_broadcast: None,
        };
        let inner = Arc::new(Inner {
            cfg: RwLock::new(cfg),
            status: Mutex::new(state),
            source: Mutex::new(options.source),
            logs: Mutex::new(Vec::new()),
            pair_throttle: Mutex::new(HashMap::new()),
            subs: Mutex::new(HashMap::new()),
            feeds: Mutex::new(HashMap::new()),
            next_sub_id: AtomicU64::new(1),
            stream_cancel: Mutex::new(None),
            stream_mu: Mutex::new(()),
            lifecycle: Mutex::new(Lifecycle {
                closed: false,
                threads: Vec::new(),
            }),
            base_cancel: Cancel::new(),
            frames: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            dropped: AtomicU64::new(0),
            rtt: AtomicI64::new(0),
            last_target: Mutex::new(String::new()),
            last_wifi_target: Mutex::new(String::new()),
            last_transport_switch: Mutex::new(None),
            failed_adb_serial: Mutex::new(None),
            user_disconnected: AtomicBool::new(false),
            log_out: Mutex::new(None),
            adb_running_hint: AtomicBool::new(false),
            adb_no_launch_hint: AtomicBool::new(false),
            power_save_warned: AtomicBool::new(false),
            mdns_hint_override: options.mdns_hint,
            #[cfg(test)]
            rediscover_hook: Mutex::new(None),
            source_init_mu: Mutex::new(()),
        });
        let d = Daemon { inner };
        if options.start_hotplug && adb::available() {
            let base = d.inner.base_cancel.clone();
            let spawned = d.spawn_tracked(move |d| d.adb_hotplug_loop(base));
            let _ = spawned;
        }
        d
    }

    pub fn base_cancel(&self) -> Cancel {
        self.inner.base_cancel.clone()
    }

    /// Replaces/installs a source (used by tests and the manual harness).
    pub fn set_source(&self, source: Arc<dyn AudioSink>) {
        *self.inner.source.lock().unwrap_or_else(|e| e.into_inner()) = Some(source);
    }

    fn reap_finished_threads(&self) {
        let mut finished = Vec::new();
        {
            let mut lc = self
                .inner
                .lifecycle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let mut keep = Vec::with_capacity(lc.threads.len());
            for handle in lc.threads.drain(..) {
                if handle.is_finished() {
                    finished.push(handle);
                } else {
                    keep.push(handle);
                }
            }
            lc.threads = keep;
        }
        for handle in finished {
            let _ = handle.join();
        }
    }

    #[cfg(test)]
    fn tracked_thread_count(&self) -> usize {
        self.inner
            .lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .threads
            .len()
    }

    fn spawn_tracked<F>(&self, f: F) -> bool
    where
        F: FnOnce(Daemon) + Send + 'static,
    {
        self.reap_finished_threads();
        let mut lc = self
            .inner
            .lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if lc.closed {
            return false;
        }
        let d = self.clone();
        let handle = thread::spawn(move || f(d));
        lc.threads.push(handle);
        true
    }

    pub fn config(&self) -> Config {
        self.inner.inner_cfg()
    }

    pub fn config_path(&self) -> PathBuf {
        config::path()
    }

    pub fn save_config(&self) -> Result<(), String> {
        let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
        cfg.save()
    }

    pub fn status(&self) -> Status {
        let (gain, mute) = {
            let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
            (cfg.audio.gain, cfg.audio.mute)
        };
        let base = {
            let st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.clone()
        };
        let src = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let mut s = Status {
            state: base.state,
            device: base.device,
            device_id: base.device_id,
            address: base.address,
            transport: base.transport,
            source: base.source,
            rate: base.rate,
            channels: base.channels,
            frame_ms: base.frame_ms,
            clients: base.clients,
            rtt_ms: self.inner.rtt.load(Ordering::Relaxed),
            frames: self.inner.frames.load(Ordering::Relaxed),
            bytes: self.inner.bytes.load(Ordering::Relaxed),
            dropped: self.inner.dropped.load(Ordering::Relaxed),
            gain,
            mute,
            since: base.since,
            last_frame_at: base.last_frame_at,
            active: false,
            error: base.error,
            queue_depth: 0,
            queue_max_depth: 0,
            queue_capacity: 0,
            queue_dropped: 0,
            queue_oldest_at: None,
            queue_newest_at: None,
            queue_oldest_age_ms: None,
            queue_newest_age_ms: None,
            audio_engine: None,
        };
        let now_wall = SystemTime::now();
        let now_inst = Instant::now();
        if let Some(src) = src {
            let stats = src.stats();
            s.dropped = s.dropped.saturating_add(stats.dropped);
            let qs = src.queue_stats();
            s.queue_depth = qs.depth;
            s.queue_max_depth = qs.max_depth;
            s.queue_capacity = qs.capacity;
            s.queue_dropped = qs.dropped;
            if let Some(wall) = qs.oldest_wall {
                s.queue_oldest_at = Some(wall);
                s.queue_oldest_age_ms = qs.oldest_age_ms(now_inst).map(|v| v as i64);
            }
            if let Some(wall) = qs.newest_wall {
                s.queue_newest_at = Some(wall);
                s.queue_newest_age_ms = qs.newest_age_ms(now_inst).map(|v| v as i64);
            }
            s.audio_engine = src.diagnostics();
        }
        s.active = s
            .last_frame_at
            .is_some_and(|at| now_wall.duration_since(at).unwrap_or_default() <= ACTIVE_WINDOW);
        s
    }

    pub fn logs(&self) -> Vec<LogEntry> {
        self.inner
            .logs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_log_output(&self, output: Option<Box<dyn Write + Send>>) {
        *self.inner.log_out.lock().unwrap_or_else(|e| e.into_inner()) = output;
    }

    fn write_log_line(&self, entry: &LogEntry) {
        let line = format!(
            "{} {:<5} {}\n",
            timefmt::format_log_time(entry.time),
            entry.level.to_uppercase(),
            entry.message
        );
        let mut guard = self.inner.log_out.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(w) = guard.as_mut() {
            if w.write_all(line.as_bytes()).is_err() {
                *guard = None;
            }
        }
    }

    pub fn log(&self, level: &str, message: impl Into<String>) {
        let entry = LogEntry {
            time: SystemTime::now(),
            level: level.to_string(),
            message: message.into(),
        };
        {
            let mut logs = self.inner.logs.lock().unwrap_or_else(|e| e.into_inner());
            logs.push(entry.clone());
            if logs.len() > 300 {
                let drain = logs.len() - 300;
                logs.drain(..drain);
            }
        }
        self.write_log_line(&entry);
        self.broadcast(Event {
            kind: "log".to_string(),
            status: self.status(),
            log: Some(entry),
            devices: None,
        });
    }

    fn broadcast(&self, ev: Event) {
        let subs = self.inner.subs.lock().unwrap_or_else(|e| e.into_inner());
        for sender in subs.values() {
            let _ = sender.try_send(ev.clone());
        }
    }

    fn broadcast_status(&self) {
        let now = Instant::now();
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.last_status_broadcast = Some(now);
        }
        let status = self.status();
        self.broadcast(Event {
            kind: "status".to_string(),
            status,
            log: None,
            devices: None,
        });
    }

    fn broadcast_status_throttled(&self) {
        let recent = {
            let st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.last_status_broadcast
                .is_some_and(|at| at.elapsed() < STATUS_PUSH_INTERVAL)
        };
        if recent {
            return;
        }
        self.broadcast_status();
    }

    pub fn subscribe(&self) -> EventReceiver {
        let (tx, rx) = mpsc::sync_channel(64);
        let id = self.inner.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let closed = self
            .inner
            .lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed;
        if !closed {
            self.inner
                .subs
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, tx);
        }
        EventReceiver {
            rx,
            id: if closed { 0 } else { id },
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn feed(&self) -> FeedReceiver {
        let (tx, rx) = mpsc::sync_channel(16);
        let id = self.inner.next_sub_id.fetch_add(1, Ordering::Relaxed);
        let closed = self
            .inner
            .lifecycle
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .closed;
        if !closed {
            self.inner
                .feeds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, tx);
        }
        FeedReceiver {
            rx,
            id: if closed { 0 } else { id },
            inner: Arc::clone(&self.inner),
        }
    }

    fn broadcast_pcm(&self, pcm: &[u8]) {
        let feeds = self.inner.feeds.lock().unwrap_or_else(|e| e.into_inner());
        for sender in feeds.values() {
            let frame = pcm.to_vec();
            if sender.try_send(frame).is_err() {
                self.inner.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    pub fn set_state(&self, state: State, err: Option<String>) {
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.state = state;
            st.since = SystemTime::now();
            st.error = err.unwrap_or_default();
        }
        self.broadcast_status();
    }

    pub fn saved_devices(&self) -> Vec<SavedDevice> {
        let st = self.status();
        let active_addr = config::normalize_address(&st.address);
        let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
        cfg.devices
            .iter()
            .map(|dev| {
                let active = st.active
                    && ((!dev.id.is_empty() && dev.id == st.device_id)
                        || (!active_addr.is_empty()
                            && config::normalize_address(&dev.address) == active_addr));
                SavedDevice {
                    id: dev.id.clone(),
                    name: dev.name.clone(),
                    address: dev.address.clone(),
                    active,
                }
            })
            .collect()
    }

    pub fn resolve_device(&self, target: &str) -> Result<(DeviceEntry, String), String> {
        let mut target = target.to_string();
        if target.is_empty() {
            target = self
                .inner
                .last_target
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
        }
        if target.is_empty() {
            let saved = self.saved_devices();
            if saved.len() == 1 {
                target = saved[0].address.clone();
            }
        }
        if target.is_empty() {
            return Err(ERR_NO_DEVICE.to_string());
        }
        if target.starts_with("adb:") || target == "adb" {
            let serial = target.strip_prefix("adb:").unwrap_or(&target);
            return Ok((
                DeviceEntry {
                    id: target.clone(),
                    name: format!("ADB {serial}"),
                    address: target,
                    ..Default::default()
                },
                "adb".to_string(),
            ));
        }
        let addr = config::normalize_address(&target);
        let found = {
            let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
            cfg.find_device(&target)
                .or_else(|| cfg.find_device(&addr))
                .cloned()
        };
        let Some(mut entry) = found else {
            return Ok((
                DeviceEntry {
                    address: addr,
                    ..Default::default()
                },
                "wifi".to_string(),
            ));
        };
        if target.contains(':') {
            entry.address = addr;
        }
        Ok((entry, "wifi".to_string()))
    }

    pub fn start_stream(&self, target: &str) -> Result<(), String> {
        self.start_stream_inner(target)
    }

    fn start_stream_inner(&self, target: &str) -> Result<(), String> {
        let (entry, transport) = self.resolve_device(target)?;
        let _stream_guard = self
            .inner
            .stream_mu
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        self.disconnect();
        {
            let lc = self
                .inner
                .lifecycle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if lc.closed {
                return Err(ERR_CLOSED.to_string());
            }
        }
        let cancel = Cancel::new();
        {
            *self
                .inner
                .last_target
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = entry.address.clone();
            if transport != "adb" {
                *self
                    .inner
                    .last_wifi_target
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) = entry.address.clone();
            }
            self.inner.user_disconnected.store(false, Ordering::SeqCst);
            if transport != "adb" {
                let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
                st.device = entry.name.clone();
                st.device_id = entry.id.clone();
                st.address = entry.address.clone();
                st.transport = "wifi".to_string();
            }
        }
        *self
            .inner
            .stream_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(cancel.clone());
        let spawned = if transport == "adb" {
            let c = cancel.clone();
            let serial = entry.address.clone();
            self.spawn_tracked(move |d| d.adb_loop(c, &serial))
        } else {
            let c = cancel.clone();
            let e = entry.clone();
            self.spawn_tracked(move |d| d.wifi_loop(c, e))
        };
        if !spawned {
            self.take_stream_cancel().cancel();
            return Err(ERR_CLOSED.to_string());
        }
        Ok(())
    }

    fn take_stream_cancel(&self) -> Cancel {
        self.inner
            .stream_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .unwrap_or_default()
    }

    pub fn disconnect(&self) {
        let cancel = self
            .inner
            .stream_cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(c) = cancel {
            c.cancel();
        }
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.last_frame_at = None;
        }
        self.reap_finished_threads();
        self.set_state(State::Idle, None);
    }

    pub fn disconnect_user(&self) {
        self.inner.user_disconnected.store(true, Ordering::SeqCst);
        self.disconnect();
    }

    pub fn process_pcm(&self, pcm: &mut [u8]) {
        if pcm.is_empty() {
            return;
        }
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.last_frame_at = Some(SystemTime::now());
        }
        let (gain, mute) = {
            let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
            (cfg.audio.gain, cfg.audio.mute)
        };
        let src = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if mute {
            for b in pcm.iter_mut() {
                *b = 0;
            }
        } else {
            dsp::apply_gain(pcm, gain);
        }
        if let Some(src) = src {
            src.write(pcm);
        }
        self.broadcast_pcm(pcm);
        self.inner.frames.fetch_add(1, Ordering::Relaxed);
        self.inner
            .bytes
            .fetch_add(pcm.len() as u64, Ordering::Relaxed);
        self.broadcast_status_throttled();
    }

    pub fn handle_control(&self, msg: &Message) {
        match msg.msg_type.as_str() {
            "pong" => {
                if msg.t > 0 {
                    let rtt = timefmt::now_unix_millis() - msg.t;
                    if rtt >= 0 {
                        self.inner.rtt.store(rtt, Ordering::Relaxed);
                    }
                }
            }
            "stats" => {
                if msg.rtt_ms > 0 {
                    self.inner.rtt.store(msg.rtt_ms, Ordering::Relaxed);
                }
                if msg.clients >= 0 {
                    let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
                    st.clients = msg.clients;
                }
                self.broadcast_status();
            }
            "error" if !msg.error.is_empty() => {
                self.log("error", format!("device: {}", msg.error));
            }
            _ => {}
        }
    }

    pub fn set_gain(&self, gain: f64) {
        let gain = gain.clamp(0.0, 8.0);
        {
            let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
            cfg.audio.gain = gain;
        }
        self.log("info", format!("gain set to {gain:.2}x"));
        self.broadcast_status();
    }

    pub fn set_mute(&self, mute: bool) {
        {
            let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
            cfg.audio.mute = mute;
        }
        if mute {
            self.log("info", "microphone muted");
        } else {
            self.log("info", "microphone unmuted");
        }
        self.broadcast_status();
    }

    pub fn update_config(&self, incoming: Config) -> Result<(), String> {
        let mut incoming = incoming;
        incoming.devices.clear();
        let audio_omitted = incoming.audio == config::AudioConfig::default();
        incoming.normalize();
        let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
        if audio_omitted {
            incoming.audio = cfg.audio.clone();
        }
        if incoming.daemon.web_addr != cfg.daemon.web_addr {
            return Err("web_addr cannot be changed while the daemon is running; edit config.toml and restart the daemon".to_string());
        }
        cfg.audio = incoming.audio;
        cfg.daemon.auto_connect = incoming.daemon.auto_connect;
        cfg.daemon.launch_app = incoming.daemon.launch_app;
        cfg.daemon.reconnect = incoming.daemon.reconnect;
        cfg.ui = incoming.ui;
        cfg.save()
    }

    fn ensure_source(&self) -> Result<Arc<dyn AudioSink>, String> {
        if let Some(existing) = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(existing);
        }
        let _guard = self
            .inner
            .source_init_mu
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            return Ok(existing);
        }
        let cfg = self
            .inner
            .cfg
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .audio
            .clone();
        let src_dyn = crate::audio::create_source(&cfg)?;
        src_dyn.start()?;
        {
            let mut slot = self.inner.source.lock().unwrap_or_else(|e| e.into_inner());
            if slot.is_none() {
                *slot = Some(Arc::clone(&src_dyn));
                let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
                st.source = src_dyn.name().to_string();
                st.rate = cfg.rate;
                st.channels = cfg.channels;
                st.frame_ms = cfg.frame_ms;
            }
        }
        self.log("info", format!("audio source ready: {}", src_dyn.name()));
        Ok(src_dyn)
    }

    fn close_source(&self) {
        let src = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(src) = src {
            if let Err(e) = src.close() {
                self.log("warn", format!("close source: {e}"));
            }
        }
    }

    pub fn writer_snapshot(&self) -> Option<WriterSnapshot> {
        let src = self
            .inner
            .source
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()?;
        src.writer_snapshot()
    }

    fn set_connecting_if_needed(&self) {
        let state = self
            .inner
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state;
        if state != State::Reconnecting {
            self.set_state(State::Connecting, None);
        }
    }

    fn set_reconnecting(&self) {
        let (state, has_error) = {
            let st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            (st.state, !st.error.is_empty())
        };
        if state != State::Reconnecting || has_error {
            self.set_state(State::Reconnecting, None);
        }
    }

    fn wifi_loop(&self, cancel: Cancel, mut entry: DeviceEntry) {
        let mut backoff = WIFI_RECONNECT_BASE_BACKOFF;
        let mut failures: usize = 0;
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let res = self.stream_wifi(&cancel, &entry);
            if cancel.is_cancelled() {
                return;
            }
            let reconnect = self
                .inner
                .cfg
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .daemon
                .reconnect;
            match res {
                Err(ref err) if err == ERR_PAIR_REQUIRED => {
                    self.log(
                        "warn",
                        format!(
                            "pairing required for {}; use the pair command",
                            entry.address
                        ),
                    );
                    self.set_state(State::Pairing, Some(ERR_PAIR_REQUIRED.to_string()));
                    return;
                }
                Err(err) => {
                    failures += 1;
                    if reconnect && !error_needs_action(&err) {
                        self.log("info", err.clone());
                        self.set_reconnecting();
                    } else {
                        self.log("error", err.clone());
                        self.set_state(State::Error, Some(err));
                    }
                }
                Ok(()) => failures = 0,
            }
            if !reconnect {
                return;
            }
            if wifi_rediscover_due(failures) {
                let should_log = failures.is_multiple_of(10);
                if self.rediscover(&cancel, &mut entry, should_log) {
                    failures = 0;
                    backoff = WIFI_RECONNECT_BASE_BACKOFF;
                    continue;
                }
                if failures == 10 {
                    let who =
                        first_non_empty(&[entry.name.as_str(), entry.id.as_str(), "the phone"]);
                    self.log(
                        "warn",
                        format!(
                            "cannot reach {} at {} and the automatic lookup found no match; check that the phone shows \"Start service\" as running and is on this network",
                            who, entry.address
                        ),
                    );
                }
            }
            self.log(
                "info",
                format!("reconnecting in {}", timefmt::format_go_duration(backoff)),
            );
            if cancel.sleep(backoff) {
                return;
            }
            backoff = backoff.saturating_mul(2).min(WIFI_RECONNECT_MAX_BACKOFF);
        }
    }

    fn stream_wifi(&self, cancel: &Cancel, entry: &DeviceEntry) -> Result<(), String> {
        self.set_connecting_if_needed();
        if !self.inner.power_save_warned.swap(true, Ordering::SeqCst) {
            let warning = powersave::wifi_power_save_warning();
            if !warning.is_empty() {
                self.log("warn", warning);
            }
        }
        let addr = entry.address.clone();
        let (mut ws_conn, observed_fp) = ws::dial_wss(&addr, &entry.cert_sha256, cancel)
            .map_err(|e| format!("connect to {addr}: {e}"))?;
        ws_conn.set_read_limit(WS_HANDSHAKE_READ_BYTES);

        let hello = protocol::encode(&protocol::hello(&entry.token, USER_AGENT))
            .map_err(|e| format!("encode hello: {e}"))?;
        ws_conn
            .send_text(&hello, Duration::from_secs(10), cancel)
            .map_err(|e| format!("send hello: {e}"))?;

        let msg = self.read_control(&mut ws_conn, Duration::from_secs(10), cancel)?;
        match msg.msg_type.as_str() {
            "pair_required" => {
                tls::check_advertised_fp(&msg.cert_sha256, &observed_fp)?;
                return Err(ERR_PAIR_REQUIRED.to_string());
            }
            "error" => {
                return Err(format!("device error: {}", msg.error));
            }
            "ready" => {}
            other => {
                return Err(format!("unexpected handshake message {other:?}"));
            }
        }
        tls::check_advertised_fp(&msg.cert_sha256, &observed_fp)?;

        let mut updated = entry.clone();
        updated.name = first_non_empty(&[&msg.name, &entry.name, &addr]).to_string();
        updated.id = first_non_empty(&[&msg.id, &entry.id]).to_string();
        updated.address = addr.clone();
        if updated.cert_sha256.is_empty() {
            updated.cert_sha256 = observed_fp.clone();
            let who = first_non_empty(&[&updated.name, &addr]);
            self.log("info", format!("pinned TLS certificate for {who}"));
        }

        let (rate, channels, frame_ms, save_err) = {
            let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
            cfg.upsert_device(updated.clone());
            let mut rate = msg.rate;
            let mut channels = msg.channels;
            let mut frame_ms = msg.frame_ms;
            if rate <= 0 {
                rate = cfg.audio.rate;
            }
            if channels <= 0 {
                channels = cfg.audio.channels;
            }
            if frame_ms <= 0 {
                frame_ms = cfg.audio.frame_ms;
            }
            cfg.audio.rate = rate;
            cfg.audio.channels = channels;
            cfg.audio.frame_ms = frame_ms;
            (rate, channels, frame_ms, cfg.save())
        };
        if let Err(e) = save_err {
            self.log("warn", format!("save config: {e}"));
        }

        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.device = updated.name.clone();
            st.device_id = updated.id.clone();
            st.address = updated.address.clone();
            st.transport = "wifi".to_string();
            st.clients = first_non_zero(&[msg.clients, 1]);
            st.rate = rate;
            st.channels = channels;
            st.frame_ms = frame_ms;
        }

        let frame_bytes = (rate as i64) * (frame_ms as i64) / 1000 * (channels as i64) * 2;
        let mut limit = frame_bytes * WS_READ_LIMIT_FACTOR;
        if limit <= 0 || limit > MAX_WS_READ_BYTES {
            limit = MAX_WS_READ_BYTES;
        }
        ws_conn.set_read_limit(limit as usize);

        self.ensure_source()?;
        self.set_state(State::Streaming, None);
        self.log(
            "info",
            format!(
                "streaming from {} ({} Hz, {} ch)",
                updated.name, rate, channels
            ),
        );

        // Integrated ping timer + read deadline (Go: pingLoop goroutine every
        // 2s with a 2s write deadline; readStream read deadline 30s refreshed
        // on every message).
        let mut read_deadline = Instant::now() + Duration::from_secs(30);
        let mut next_ping = Instant::now() + Duration::from_secs(2);
        loop {
            if cancel.is_cancelled() {
                return Ok(());
            }
            let now = Instant::now();
            if now >= read_deadline {
                return Err("stream closed: i/o timeout".to_string());
            }
            if now >= next_ping {
                let ping = protocol::encode(&protocol::ping(timefmt::now_unix_millis()))
                    .unwrap_or_else(|_| "{\"type\":\"ping\"}".to_string());
                if let Err(e) = ws_conn.send_text(&ping, Duration::from_secs(2), cancel) {
                    if cancel.is_cancelled() {
                        return Ok(());
                    }
                    return Err(format!("stream closed: send ping: {e}"));
                }
                next_ping = now + Duration::from_secs(2);
            }
            let wait = read_deadline
                .min(next_ping)
                .saturating_duration_since(Instant::now());
            let wait = if wait.is_zero() {
                Duration::from_millis(1)
            } else {
                wait
            };
            match ws_conn.poll(wait, cancel) {
                Ok(Some(message)) => {
                    read_deadline = Instant::now() + Duration::from_secs(30);
                    match message {
                        WsMessage::Binary(mut data) => self.process_pcm(&mut data),
                        WsMessage::Text(data) => {
                            if let Ok(m) = protocol::decode(&data) {
                                self.handle_control(&m);
                            }
                        }
                    }
                }
                Ok(None) => continue,
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Ok(());
                    }
                    return Err(format!("stream closed: {e}"));
                }
            }
        }
    }

    fn read_control(
        &self,
        ws: &mut WsConn,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<Message, String> {
        let deadline = Instant::now() + timeout;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("read handshake: i/o timeout".to_string());
            }
            match ws.poll(remaining, cancel) {
                Ok(Some(WsMessage::Text(data))) => {
                    return protocol::decode(&data);
                }
                Ok(Some(WsMessage::Binary(_))) => continue,
                Ok(None) => return Err("read handshake: i/o timeout".to_string()),
                Err(e) => {
                    if cancel.is_cancelled() {
                        return Err(format!("read handshake: {e}"));
                    }
                    return Err(format!("read handshake: {e}"));
                }
            }
        }
    }

    fn fingerprint_hint_from_devices(devices: &[DiscoveryDevice], addr: &str) -> String {
        for dev in devices {
            if dev.address == addr && tls::valid_fingerprint(&dev.cert_sha256) {
                return dev.cert_sha256.clone();
            }
        }
        String::new()
    }

    fn mdns_fingerprint_hint(&self, addr: &str, cancel: &Cancel) -> String {
        if let Some(hint) = &self.inner.mdns_hint_override {
            return hint.clone();
        }
        let (devices, err) = discovery::browse_mdns(Duration::from_secs(2), cancel);
        if err.is_some() && devices.is_empty() {
            return String::new();
        }
        Self::fingerprint_hint_from_devices(&devices, addr)
    }

    pub fn pair_note(&self, addr: &str, ok: bool, retry_after: Duration) {
        let retry_after = clamp_retry_after(retry_after);
        let mut map = self
            .inner
            .pair_throttle
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if ok {
            map.remove(addr);
            return;
        }
        let st = map.entry(addr.to_string()).or_insert(PairThrottleState {
            fails: 0,
            backoff: Duration::ZERO,
            blocked_until: None,
        });
        st.fails += 1;
        let now = Instant::now();
        if st.fails >= PAIR_MAX_FAILS {
            st.blocked_until = Some(now.checked_add(PAIR_LOCKOUT).unwrap_or(now));
            return;
        }
        if st.backoff.is_zero() {
            st.backoff = PAIR_BASE_BACKOFF;
        } else {
            st.backoff = st.backoff.saturating_mul(2).min(PAIR_MAX_BACKOFF);
        }
        let mut blocked = now.checked_add(st.backoff).unwrap_or(now);
        if !retry_after.is_zero() {
            if let Some(retry_until) = now.checked_add(retry_after) {
                if retry_until > blocked {
                    blocked = retry_until;
                }
            }
        }
        st.blocked_until = Some(blocked);
    }

    pub fn pair_wait(&self, addr: &str) -> Result<Duration, String> {
        let map = self
            .inner
            .pair_throttle
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Some(st) = map.get(addr) else {
            return Ok(Duration::ZERO);
        };
        let Some(until) = st.blocked_until else {
            return Ok(Duration::ZERO);
        };
        let now = Instant::now();
        if until > now {
            let wait = until.saturating_duration_since(now);
            if st.fails >= PAIR_MAX_FAILS {
                return Err(format!(
                    "too many failed pairing attempts for {addr}; wait {}, then try again with a fresh code from the phone",
                    timefmt::format_go_duration(timefmt::round_to_second(wait))
                ));
            }
            return Ok(wait);
        }
        Ok(Duration::ZERO)
    }

    pub fn pair(&self, target: &str, code: &str, cancel: &Cancel) -> Result<DeviceEntry, String> {
        let (entry, transport) = self.resolve_device(target)?;
        if transport == "adb" {
            return Err(
                "ADB devices do not use pairing codes; run: sawt adb pair HOST:PORT CODE"
                    .to_string(),
            );
        }
        self.disconnect();
        let addr = entry.address.clone();
        let key = config::normalize_address(&addr);
        match self.pair_wait(&key) {
            Err(err) => {
                self.set_state(State::Error, Some(err.clone()));
                self.log("warn", format!("pairing throttled: {err}"));
                return Err(err);
            }
            Ok(wait) if !wait.is_zero() => {
                self.log(
                    "info",
                    format!(
                        "pairing with {addr} throttled after failed attempts, waiting {}",
                        timefmt::format_go_duration(timefmt::round_to_second(wait))
                    ),
                );
                if cancel.sleep(wait) {
                    self.set_state(State::Error, Some("context canceled".to_string()));
                    return Err("context canceled".to_string());
                }
            }
            Ok(_) => {}
        }
        self.set_state(State::Pairing, None);
        self.log("info", format!("pairing with {addr}"));

        let expect_fp = self.mdns_fingerprint_hint(&addr, cancel);
        let (mut ws_conn, observed_fp) = match ws::dial_wss(&addr, &expect_fp, cancel) {
            Ok(v) => v,
            Err(err) => {
                self.set_state(State::Error, Some(err.clone()));
                self.log("warn", format!("pairing failed: {err}"));
                return Err(format!("connect to {addr}: {err}"));
            }
        };
        let pair_msg =
            protocol::encode(&protocol::pair(code, USER_AGENT)).map_err(|e| e.to_string())?;
        if let Err(err) = ws_conn.send_text(&pair_msg, Duration::from_secs(15), cancel) {
            self.log("warn", format!("pairing failed: {err}"));
            return Err(err);
        }

        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                let err = "i/o timeout".to_string();
                self.set_state(State::Error, Some(err.clone()));
                self.log("warn", format!("pairing failed: {err}"));
                return Err(format!("pairing failed: {err}"));
            }
            let reply = match ws_conn.poll(remaining, cancel) {
                Ok(Some(WsMessage::Text(data))) => match protocol::decode(&data) {
                    Ok(m) => m,
                    Err(_) => continue,
                },
                Ok(Some(WsMessage::Binary(_))) => continue,
                Ok(None) => {
                    let err = "i/o timeout".to_string();
                    self.set_state(State::Error, Some(err.clone()));
                    self.log("warn", format!("pairing failed: {err}"));
                    return Err(format!("pairing failed: {err}"));
                }
                Err(err) => {
                    self.set_state(State::Error, Some(err.clone()));
                    self.log("warn", format!("pairing failed: {err}"));
                    return Err(format!("pairing failed: {err}"));
                }
            };
            if reply.msg_type == "error" {
                let retry = retry_after_from_secs(reply.retry_after);
                self.pair_note(&key, false, retry);
                let err = format!("pairing rejected: {}", reply.error);
                self.set_state(State::Error, Some(err.clone()));
                self.log("warn", format!("pairing failed: {err}"));
                return Err(err);
            }
            if reply.msg_type != "paired" {
                continue;
            }
            if let Err(err) = tls::check_advertised_fp(&reply.cert_sha256, &observed_fp) {
                self.set_state(State::Error, Some(err.clone()));
                self.log("warn", format!("pairing failed: {err}"));
                return Err(err);
            }
            let mut updated = entry.clone();
            updated.token = reply.token.clone();
            updated.name = first_non_empty(&[&reply.name, &entry.name, &addr]).to_string();
            updated.id = first_non_empty(&[&reply.id, &entry.id]).to_string();
            updated.address = addr.clone();
            updated.cert_sha256 = observed_fp.clone();
            let save_err = {
                let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
                cfg.upsert_device(updated.clone());
                cfg.save()
            };
            self.pair_note(&key, true, Duration::ZERO);
            if let Err(e) = save_err {
                return Err(format!("save config: {e}"));
            }
            self.set_state(State::Idle, None);
            self.log("info", format!("paired with {}", updated.name));
            return Ok(updated);
        }
    }

    pub fn unpair(&self, target: &str) -> Result<(), String> {
        let (entry, transport) = self.resolve_device(target)?;
        if transport == "adb" {
            return Err("ADB devices are not paired; use disconnect instead".to_string());
        }
        let connected = {
            let st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.address == entry.address || (!entry.id.is_empty() && st.device_id == entry.id)
        };
        if connected {
            self.disconnect();
        }
        let save_err = {
            let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
            let mut removed = cfg.remove_device(&entry.address);
            if !entry.id.is_empty() {
                removed = cfg.remove_device(&entry.id) || removed;
            }
            if !entry.name.is_empty() {
                removed = cfg.remove_device(&entry.name) || removed;
            }
            if !removed {
                return Err(format!("no saved pairing for {}", entry.address));
            }
            cfg.save()
        };
        if let Err(e) = save_err {
            return Err(format!("save config: {e}"));
        }
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            if st.address == entry.address || (!entry.id.is_empty() && st.device_id == entry.id) {
                st.device.clear();
                st.device_id.clear();
                st.address.clear();
            }
        }
        self.log("info", format!("unpaired {}", entry.address));
        Ok(())
    }

    pub fn verify_rediscover_candidate(
        &self,
        entry: &DeviceEntry,
        addr: &str,
        cancel: &Cancel,
    ) -> bool {
        let deadline = Instant::now()
            .checked_add(Duration::from_secs(4))
            .unwrap_or_else(Instant::now);
        self.verify_rediscover_candidate_until(entry, addr, cancel, deadline)
    }

    pub fn verify_rediscover_candidate_until(
        &self,
        entry: &DeviceEntry,
        addr: &str,
        cancel: &Cancel,
        deadline: Instant,
    ) -> bool {
        if entry.cert_sha256.is_empty() {
            let who = first_non_empty(&[&entry.name, &entry.id]);
            self.log(
                "warn",
                format!(
                    "rediscover: no pinned certificate for {who}; refusing to follow mDNS to {addr} (re-pair to establish identity)"
                ),
            );
            return false;
        }
        match ws::dial_wss_until(addr, &entry.cert_sha256, cancel, deadline) {
            Ok((mut conn, _observed)) => {
                conn.close();
                true
            }
            Err(err) => {
                self.log(
                    "warn",
                    format!("rediscover: {addr} failed identity check: {err}"),
                );
                false
            }
        }
    }

    pub fn adopt_rediscovered_address<F>(
        &self,
        entry: &mut DeviceEntry,
        devices: &[DiscoveryDevice],
        mut verify: F,
    ) -> bool
    where
        F: FnMut(&DeviceEntry, &str) -> bool,
    {
        for dev in devices {
            if dev.transport == "adb" || dev.address.is_empty() {
                continue;
            }
            let matched = (!entry.id.is_empty() && dev.id == entry.id)
                || (!entry.name.is_empty() && dev.name == entry.name);
            if !matched {
                continue;
            }
            // A conflicting device id means this is not the saved phone, even
            // if the advertised name happens to match.
            if !entry.id.is_empty() && !dev.id.is_empty() && dev.id != entry.id {
                continue;
            }
            let addr = config::normalize_address(&dev.address);
            if addr.is_empty() || addr == entry.address {
                continue;
            }
            if !verify(entry, &addr) {
                continue;
            }
            let old_addr = entry.address.clone();
            entry.address = addr.clone();
            // Preserve the saved identity and pairing; discovery may only fill
            // fields that were missing.
            if entry.id.is_empty() {
                entry.id = dev.id.clone();
            }
            if entry.name.is_empty() {
                entry.name = dev.name.clone();
            }
            let save_err = {
                let mut cfg = self.inner.cfg.write().unwrap_or_else(|e| e.into_inner());
                cfg.remove_device(&old_addr);
                cfg.upsert_device(entry.clone());
                cfg.save()
            };
            if let Err(e) = save_err {
                self.log("warn", format!("save rediscovered address: {e}"));
            }
            {
                let mut last_wifi = self
                    .inner
                    .last_wifi_target
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if last_wifi.is_empty() || *last_wifi == old_addr {
                    *last_wifi = addr.clone();
                }
            }
            {
                let mut last = self
                    .inner
                    .last_target
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if *last == old_addr {
                    *last = addr.clone();
                }
            }
            {
                let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
                if st.address == old_addr || st.address.is_empty() {
                    st.address = addr.clone();
                }
            }
            let who = first_non_empty(&[&entry.name, &entry.id]);
            self.log("info", format!("rediscovered {who} at {addr}"));
            return true;
        }
        false
    }

    #[cfg(test)]
    fn set_rediscover_hook(&self, hook: Option<RediscoverHook>) {
        *self
            .inner
            .rediscover_hook
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = hook;
    }

    fn browse_for_rediscovery(
        &self,
        deadline: Instant,
        cancel: &Cancel,
    ) -> (Vec<DiscoveryDevice>, Option<String>) {
        #[cfg(test)]
        {
            let mut hook = self
                .inner
                .rediscover_hook
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some(hook) = hook.as_mut() {
                return hook(deadline, cancel);
            }
        }
        discovery::browse_until(deadline, cancel)
    }

    fn rediscover(&self, cancel: &Cancel, entry: &mut DeviceEntry, log_result: bool) -> bool {
        if entry.id.is_empty() && entry.name.is_empty() {
            return false;
        }
        // Go: outer 5s context covers discovery (3s browse) plus all candidate
        // pin verifications (each capped at 4s within the outer deadline).
        let overall_deadline = Instant::now()
            .checked_add(Duration::from_secs(5))
            .unwrap_or_else(Instant::now);
        let browse_deadline = Instant::now()
            .checked_add(Duration::from_secs(3))
            .unwrap_or_else(Instant::now)
            .min(overall_deadline);
        let (devices, err) = self.browse_for_rediscovery(browse_deadline, cancel);
        if let Some(err) = err {
            if devices.is_empty() {
                if log_result {
                    let who = first_non_empty(&[&entry.name, &entry.id]);
                    self.log("info", format!("automatic lookup for {who} failed: {err}"));
                }
                return false;
            }
        }
        let adopted = {
            let verify = |e: &DeviceEntry, addr: &str| {
                let now = Instant::now();
                if now >= overall_deadline {
                    self.log(
                        "warn",
                        format!(
                            "rediscover: {addr} failed identity check: context deadline exceeded"
                        ),
                    );
                    return false;
                }
                let candidate_deadline = now
                    .checked_add(Duration::from_secs(4))
                    .unwrap_or(overall_deadline)
                    .min(overall_deadline);
                self.verify_rediscover_candidate_until(e, addr, cancel, candidate_deadline)
            };
            self.adopt_rediscovered_address(entry, &devices, verify)
        };
        if !adopted {
            if log_result {
                let who = first_non_empty(&[&entry.name, &entry.id]);
                self.log(
                    "info",
                    format!(
                        "automatic lookup: {} device(s) found, no match for {} (saved {})",
                        devices.len(),
                        who,
                        entry.address
                    ),
                );
            }
            return false;
        }
        true
    }

    // -----------------------------------------------------------------------
    // ADB transport
    // -----------------------------------------------------------------------

    pub fn adb_token(&self) -> String {
        let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
        let mut token = String::new();
        let mut count = 0usize;
        for dev in &cfg.devices {
            if dev.token.is_empty() {
                continue;
            }
            count += 1;
            token = dev.token.clone();
        }
        if count == 1 {
            token
        } else {
            String::new()
        }
    }

    fn adb_devices(&self, cancel: &Cancel) -> Vec<DiscoveryDevice> {
        if !adb::available() {
            return Vec::new();
        }
        let (list, restarted, err) = adb::devices_fresh(Duration::from_secs(3), Some(cancel));
        if restarted {
            self.log(
                "warn",
                "adb server was stale (USB ADB interface present but no devices); restarted it",
            );
        }
        if err.is_some() {
            return Vec::new();
        }
        let mut devices = Vec::new();
        for dev in list {
            if dev.state != "device" {
                continue;
            }
            let name = first_non_empty(&[&dev.model, &dev.serial]).to_string();
            devices.push(DiscoveryDevice {
                id: format!("adb:{}", dev.serial),
                name,
                host: dev.serial.clone(),
                address: format!("adb:{}", dev.serial),
                port: 0,
                version: "adb".to_string(),
                pairing: false,
                transport: "adb".to_string(),
                cert_sha256: String::new(),
            });
        }
        devices
    }

    fn adb_hotplug_serials(&self, cancel: &Cancel) -> Vec<String> {
        let mut out: Vec<String> = self
            .adb_devices(cancel)
            .into_iter()
            .filter(|d| !d.host.is_empty())
            .map(|d| d.host)
            .collect();
        out.sort();
        out
    }

    pub fn paired_adb_target(&self, serial: &str) -> Option<String> {
        if serial.is_empty() {
            return None;
        }
        let want = format!("adb:{serial}");
        let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
        let mut paired = 0usize;
        for dev in &cfg.devices {
            if dev.token.is_empty() {
                continue;
            }
            paired += 1;
            if dev.address == want {
                return Some(want);
            }
        }
        if paired == 1 {
            return Some(want);
        }
        None
    }

    fn hotplug_target(&self, serial: &str) -> Option<String> {
        // Unified policy: any authorized USB/ADB device in `adb devices`
        // state "device" has priority, matching the previous USB-first mode
        // and keeping the existing ADB authorization/UID trust semantics.
        if serial.is_empty() {
            None
        } else {
            Some(format!("adb:{serial}"))
        }
    }

    fn should_take_over_usb(user_off: bool, last: &str, state: State, serial: &str) -> bool {
        if user_off || serial.is_empty() || last == format!("adb:{serial}") {
            return false;
        }
        !matches!(state, State::Pairing | State::Discovering)
    }

    fn saved_wifi_target(&self) -> Option<String> {
        let last = self
            .inner
            .last_wifi_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let cfg = self.inner.cfg.read().unwrap_or_else(|e| e.into_inner());
        let usable = |d: &&DeviceEntry| {
            !d.token.is_empty() && !d.address.is_empty() && !d.address.starts_with("adb:")
        };
        if !last.is_empty() && cfg.devices.iter().any(|d| d.address == last && usable(&d)) {
            return Some(last);
        }
        cfg.devices.iter().find(usable).map(|d| d.address.clone())
    }

    fn transport_switch_allowed(&self, now: Instant) -> bool {
        let last = *self
            .inner
            .last_transport_switch
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        last.is_none_or(|t| now.duration_since(t) >= TRANSPORT_SWITCH_MIN_DWELL)
    }

    fn mark_transport_switch(&self, now: Instant) {
        *self
            .inner
            .last_transport_switch
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(now);
    }

    fn reconcile_transport(
        &self,
        cfg: &Config,
        present: &[String],
        monitor: &mut TransportMonitor,
        now: Instant,
    ) {
        if !cfg.daemon.auto_connect {
            monitor.reset();
            return;
        }
        if self.inner.user_disconnected.load(Ordering::SeqCst) {
            monitor.reset();
            return;
        }
        let active_target = self
            .inner
            .last_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let active_is_adb = active_target.starts_with("adb:");
        if active_is_adb {
            let serial = active_target.strip_prefix("adb:").unwrap_or("").to_string();
            let connected = if serial.is_empty() {
                !present.is_empty()
            } else {
                present.iter().any(|s| s == &serial)
            };
            if connected {
                monitor.absent_adb_since = None;
            } else {
                let since = *monitor.absent_adb_since.get_or_insert(now);
                if now.duration_since(since) >= TRANSPORT_FALLBACK_DEBOUNCE
                    && self.transport_switch_allowed(now)
                {
                    if let Some(wifi) = self.saved_wifi_target() {
                        self.mark_transport_switch(now);
                        self.log(
                            "info",
                            format!("USB disconnected; switching to saved Wi-Fi {wifi}"),
                        );
                        if let Err(e) = self.start_stream_inner(&wifi) {
                            self.log("warn", format!("Wi-Fi fallback: {e}"));
                        }
                        monitor.reset();
                        return;
                    }
                }
            }
        }
        if present.is_empty() {
            monitor.present_usb = None;
            return;
        }
        let serial = present[0].clone();
        let active_adb_connected = active_target
            .strip_prefix("adb:")
            .is_some_and(|s| present.iter().any(|p| p == s));
        let failed = self
            .inner
            .failed_adb_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let eligible = active_target != format!("adb:{serial}")
            && !active_adb_connected
            && failed.as_deref() != Some(serial.as_str())
            && self.hotplug_target(&serial).is_some();
        if !eligible {
            monitor.present_usb = None;
            return;
        }
        let since = match monitor.present_usb.as_ref() {
            Some((s, t)) if s == &serial => *t,
            _ => {
                monitor.present_usb = Some((serial.clone(), now));
                now
            }
        };
        if now.duration_since(since) >= TRANSPORT_TAKEOVER_DEBOUNCE
            && self.transport_switch_allowed(now)
        {
            self.mark_transport_switch(now);
            self.take_over_usb(&serial);
            monitor.present_usb = None;
            monitor.absent_adb_since = None;
        }
    }

    fn take_over_usb(&self, serial: &str) {
        let user_off = self.inner.user_disconnected.load(Ordering::SeqCst);
        let last = self
            .inner
            .last_target
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let state = self
            .inner
            .status
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .state;
        if !Self::should_take_over_usb(user_off, &last, state, serial) {
            return;
        }
        self.log("info", format!("USB preferred: switching to {serial}"));
        if let Err(e) = self.start_stream(&format!("adb:{serial}")) {
            self.log("warn", format!("USB switch: {e}"));
        }
    }

    fn fresh_hotplug_serials(seen: &mut HashMap<String, bool>, present: &[String]) -> Vec<String> {
        let mut fresh = Vec::new();
        for serial in present {
            if !seen.contains_key(serial) {
                fresh.push(serial.clone());
            }
        }
        seen.clear();
        for serial in present {
            seen.insert(serial.clone(), true);
        }
        fresh
    }

    fn adb_hotplug_scan(&self, cancel: &Cancel, seen: &mut HashMap<String, bool>) -> Vec<String> {
        self.reap_finished_threads();
        let present = self.adb_hotplug_serials(cancel);
        let fresh = Self::fresh_hotplug_serials(seen, &present);
        let cfg = self.config();
        if !cfg.daemon.auto_connect {
            return present;
        }
        if !fresh.is_empty() {
            self.inner.user_disconnected.store(false, Ordering::SeqCst);
            *self
                .inner
                .failed_adb_serial
                .lock()
                .unwrap_or_else(|e| e.into_inner()) = None;
        }
        {
            let mut failed = self
                .inner
                .failed_adb_serial
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if failed
                .as_ref()
                .is_some_and(|serial| !present.iter().any(|p| p == serial))
            {
                *failed = None;
            }
        }
        if self.status().state == State::Idle {
            let user_off = self.inner.user_disconnected.load(Ordering::SeqCst);
            if !user_off {
                for serial in &fresh {
                    if let Some(target) = self.hotplug_target(serial) {
                        self.log(
                            "info",
                            format!("USB device {serial} attached; auto-connecting"),
                        );
                        self.mark_transport_switch(Instant::now());
                        if let Err(e) = self.start_stream(&target) {
                            self.log("warn", format!("adb hotplug auto-connect: {e}"));
                        }
                        break;
                    }
                }
            }
        }
        present
    }

    fn adb_hotplug_loop(&self, cancel: Cancel) {
        let mut seen: HashMap<String, bool> = HashMap::new();
        // Let explicit startup auto-connect/stream selection settle first
        // (the old watcher waited a full 3 s poll before its first scan).
        if cancel.wait_timeout(ADB_HOTPLUG_INITIAL_DELAY) {
            return;
        }
        // Run the initial serialized short `adb devices` scan before spawning
        // the persistent tracker, so the local adb server is bootstrapped by
        // one serialized client instead of racing track-devices at startup.
        let mut present = self.adb_hotplug_scan(&cancel, &mut seen);
        if cancel.is_cancelled() {
            return;
        }
        let mut tracker = adb::TrackDevices::spawn().ok();
        let mut next_fallback = Instant::now() + ADB_HOTPLUG_INTERVAL;
        let mut monitor = TransportMonitor::default();
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let mut trigger_scan = false;
            let mut tracker_dead = false;
            if let Some(t) = tracker.as_ref() {
                match t.try_recv() {
                    Ok(_) => trigger_scan = true,
                    Err(TryRecvError::Disconnected) => tracker_dead = true,
                    Err(TryRecvError::Empty) => {}
                }
                if !tracker_dead && !trigger_scan {
                    match t.recv_timeout(ADB_HOTPLUG_POLL_SLICE) {
                        Ok(_) => trigger_scan = true,
                        Err(RecvTimeoutError::Timeout) => {}
                        Err(RecvTimeoutError::Disconnected) => tracker_dead = true,
                    }
                }
                if !tracker_dead {
                    // Coalesce a burst of device-list updates into one scan.
                    while t.try_recv().is_ok() {
                        trigger_scan = true;
                    }
                }
            } else {
                let remaining = next_fallback
                    .saturating_duration_since(Instant::now())
                    .min(ADB_HOTPLUG_POLL_SLICE);
                if cancel.wait_timeout(remaining) {
                    return;
                }
                if Instant::now() >= next_fallback {
                    trigger_scan = true;
                    next_fallback = Instant::now() + ADB_HOTPLUG_INTERVAL;
                }
            }
            if tracker_dead {
                tracker = None;
                next_fallback = Instant::now() + ADB_HOTPLUG_INTERVAL;
            }
            if cancel.is_cancelled() {
                return;
            }
            if trigger_scan {
                present = self.adb_hotplug_scan(&cancel, &mut seen);
            }
            if cancel.is_cancelled() {
                return;
            }
            // Reconcile both transports from the cached device list. Timers
            // debounce fallback/takeover and avoid flapping between transports.
            let cfg = self.config();
            self.reconcile_transport(&cfg, &present, &mut monitor, Instant::now());
        }
    }

    /// Returns `(delay_to_sleep, next_backoff)` for an ADB retry attempt. A
    /// session that actually streamed resets the delay; rapid EOFs (app
    /// service not listening) stay capped at 2 s so starting the phone service
    /// is picked up promptly without busy-looping.
    fn adb_retry_delays(current: Duration, attempt_elapsed: Duration) -> (Duration, Duration) {
        let delay = if attempt_elapsed >= ADB_RECONNECT_RESET_AFTER {
            ADB_RECONNECT_BASE_BACKOFF
        } else {
            current
        };
        let next = delay.saturating_mul(2).min(ADB_RECONNECT_MAX_BACKOFF);
        (delay, next)
    }

    fn adb_loop(&self, cancel: Cancel, target: &str) {
        let serial = target.strip_prefix("adb:").unwrap_or(target).to_string();
        let mut backoff = ADB_RECONNECT_BASE_BACKOFF;
        loop {
            if cancel.is_cancelled() {
                return;
            }
            let started = Instant::now();
            let res = self.stream_adb(&cancel, &serial);
            if cancel.is_cancelled() {
                return;
            }
            let reconnect = self
                .inner
                .cfg
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .daemon
                .reconnect;
            if let Err(err) = res {
                if reconnect && !error_needs_action(&err) {
                    self.log("info", format!("adb: {err}"));
                    self.set_reconnecting();
                } else {
                    if error_needs_action(&err) {
                        let mut failed = self
                            .inner
                            .failed_adb_serial
                            .lock()
                            .unwrap_or_else(|e| e.into_inner());
                        *failed = Some(serial.clone());
                    }
                    self.log("error", format!("adb: {err}"));
                    self.set_state(State::Error, Some(err));
                }
            }
            if !reconnect {
                return;
            }
            let elapsed = started.elapsed();
            let (delay, next) = Self::adb_retry_delays(backoff, elapsed);
            if cancel.sleep(delay) {
                return;
            }
            backoff = next;
        }
    }

    fn adb_device_present(&self, cancel: &Cancel, serial: &str) -> Result<bool, String> {
        let m = adb::Manager::new("");
        let devices = m.devices(Duration::from_secs(5), Some(cancel))?;
        Ok(devices
            .iter()
            .any(|dev| dev.state == "device" && (serial.is_empty() || dev.serial == serial)))
    }

    fn announce_adb_stream(&self, serial: &str, device_name: &str) {
        self.set_state(State::Streaming, None);
        *self
            .inner
            .failed_adb_serial
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = None;
        {
            let mut st = self.inner.status.lock().unwrap_or_else(|e| e.into_inner());
            st.transport = "adb".to_string();
            st.address = format!("adb:{serial}");
            st.device = first_non_empty(&[device_name, serial, "Android device"]).to_string();
            st.clients = 1;
        }
        self.log(
            "info",
            format!(
                "streaming over ADB from {}",
                first_non_empty(&[serial, "device"])
            ),
        );
    }

    fn stream_adb(&self, cancel: &Cancel, serial_arg: &str) -> Result<(), String> {
        if !adb::available() {
            return Err("adb not found".to_string());
        }
        let token = self.adb_token();
        let mut serial = serial_arg.to_string();
        let m = adb::Manager::new(&serial);
        self.set_connecting_if_needed();
        self.log(
            "info",
            format!(
                "waiting for ADB device {}",
                first_non_empty(&[&serial, "(default)"])
            ),
        );
        m.wait(Some(cancel))?;
        let mut device_name = serial.clone();
        if let Ok(devices) = m.devices(Duration::from_secs(5), Some(cancel)) {
            for dev in devices {
                if dev.state != "device" {
                    continue;
                }
                if serial.is_empty() || dev.serial == serial {
                    serial = dev.serial.clone();
                    device_name = first_non_empty(&[&dev.model, &dev.serial]).to_string();
                    break;
                }
            }
        }
        if let Err(e) = m.grant("com.sawtplus.app") {
            self.log("warn", format!("permissions: {e}"));
        }
        let running = m.app_running("com.sawtplus.app");
        let launch = self
            .inner
            .cfg
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .daemon
            .launch_app;
        if !running && !launch {
            if !self.inner.adb_no_launch_hint.swap(true, Ordering::SeqCst) {
                self.log(
                    "info",
                    "Sawt+ app is not running; USB auto-launch is disabled in settings",
                );
            }
        } else if !running {
            m.start_app("com.sawtplus.app")?;
        } else if !self.inner.adb_running_hint.swap(true, Ordering::SeqCst) {
            self.log("info", "Sawt+ app is already running; not relaunching it");
        }
        let port = m.forward("localabstract:sawt-plus")?;
        let _forward = AdbForwardGuard { manager: &m, port };
        self.ensure_source()?;
        if token.is_empty() {
            self.log(
                "info",
                "ADB: no unambiguous pairing token; relying on the phone's UID trust (app 2.2.0+)",
            );
        }

        // Keep the forward alive and retry only the local TCP stream while the
        // phone is present but its app service is not listening yet. This
        // avoids running the full adb setup (dumpsys/pidof/forward) every 2 s;
        // one cheap `adb devices` presence check runs every 5 s instead.
        let mut retry_delay = ADB_SERVICE_RETRY_BASE;
        let mut next_presence = Instant::now() + ADB_PRESENCE_CHECK_INTERVAL;
        let mut not_ready_logged = false;
        loop {
            if cancel.is_cancelled() {
                return Err("context canceled".to_string());
            }
            match self.stream_adb_conn(cancel, &serial, port, &token, &device_name) {
                AdbStreamOutcome::Ended(res) => return res,
                AdbStreamOutcome::NotReady(err) => {
                    if cancel.is_cancelled() {
                        return Err("context canceled".to_string());
                    }
                    if !not_ready_logged {
                        let reconnect = self
                            .inner
                            .cfg
                            .read()
                            .unwrap_or_else(|e| e.into_inner())
                            .daemon
                            .reconnect;
                        if reconnect && !error_needs_action(&err) {
                            self.log("info", format!("adb: {err}"));
                            self.set_reconnecting();
                        } else {
                            self.log("error", format!("adb: {err}"));
                            self.set_state(State::Error, Some(err));
                        }
                        not_ready_logged = true;
                    }
                    if Instant::now() >= next_presence {
                        next_presence = Instant::now() + ADB_PRESENCE_CHECK_INTERVAL;
                        match self.adb_device_present(cancel, &serial) {
                            Ok(true) => {}
                            Ok(false) => {
                                let who = first_non_empty(&[&serial, "(default)"]);
                                return Err(format!("adb device {who} disappeared"));
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    if cancel.sleep(retry_delay) {
                        return Err("context canceled".to_string());
                    }
                    retry_delay = (retry_delay * 2).min(ADB_SERVICE_RETRY_MAX);
                }
            }
        }
    }

    fn stream_adb_conn(
        &self,
        cancel: &Cancel,
        serial: &str,
        port: i32,
        token: &str,
        device_name: &str,
    ) -> AdbStreamOutcome {
        if cancel.is_cancelled() {
            return AdbStreamOutcome::Ended(Err("context canceled".to_string()));
        }
        let addr = format!("127.0.0.1:{port}");
        let sock_addr = match addr.parse() {
            Ok(addr) => addr,
            Err(e) => return AdbStreamOutcome::Ended(Err(format!("resolve {addr}: {e}"))),
        };
        let mut conn = match TcpStream::connect_timeout(&sock_addr, Duration::from_secs(2)) {
            Ok(conn) => conn,
            Err(e) => return AdbStreamOutcome::Ended(Err(e.to_string())),
        };
        if !token.is_empty() {
            if let Err(e) = conn.set_write_timeout(Some(Duration::from_secs(10))) {
                return AdbStreamOutcome::Ended(Err(e.to_string()));
            }
            if let Err(e) = conn.write_all(protocol::adb_auth_line(Some(token)).as_bytes()) {
                if is_adb_conn_reset(&e) {
                    return AdbStreamOutcome::NotReady(format!("adb stream: {e}"));
                }
                return AdbStreamOutcome::Ended(Err(format!("adb auth: {e}")));
            }
        }

        let frame_size = {
            let n = self
                .inner
                .cfg
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .frame_bytes();
            if n <= 0 {
                3840
            } else {
                n as usize
            }
        };
        let mut buf = vec![0u8; frame_size];
        let mut filled = 0usize;
        let mut received = false;
        let mut deadline = Instant::now() + Duration::from_secs(30);
        let mut announced = false;
        loop {
            if cancel.is_cancelled() {
                return AdbStreamOutcome::Ended(Err("context canceled".to_string()));
            }
            if filled == frame_size {
                if !announced {
                    self.announce_adb_stream(serial, device_name);
                    announced = true;
                }
                self.process_pcm(&mut buf[..]);
                filled = 0;
                deadline = Instant::now() + Duration::from_secs(30);
                continue;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if filled > 0 {
                    self.process_pcm(&mut buf[..filled]);
                }
                let msg = "adb stream: i/o timeout".to_string();
                if received || filled > 0 {
                    return AdbStreamOutcome::Ended(Err(msg));
                }
                return AdbStreamOutcome::NotReady(msg);
            }
            let slice = remaining.min(Duration::from_millis(100));
            let _ = conn.set_read_timeout(Some(slice.max(Duration::from_millis(1))));
            match std::io::Read::read(&mut conn, &mut buf[filled..]) {
                Ok(0) => {
                    if received || filled > 0 {
                        if filled > 0 {
                            self.process_pcm(&mut buf[..filled]);
                        }
                        return AdbStreamOutcome::Ended(Err("adb stream: EOF".to_string()));
                    }
                    return AdbStreamOutcome::NotReady("adb stream: EOF".to_string());
                }
                Ok(n) => {
                    if !announced {
                        self.announce_adb_stream(serial, device_name);
                        announced = true;
                    }
                    received = true;
                    filled += n;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut
                        || e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    if received || filled > 0 {
                        if filled > 0 {
                            self.process_pcm(&mut buf[..filled]);
                        }
                        return AdbStreamOutcome::Ended(Err(format!("adb stream: {e}")));
                    }
                    if is_adb_conn_reset(&e) {
                        return AdbStreamOutcome::NotReady(format!("adb stream: {e}"));
                    }
                    return AdbStreamOutcome::Ended(Err(format!("adb stream: {e}")));
                }
            }
        }
    }

    pub fn discover(&self, timeout: Duration) -> Result<Vec<DiscoveryDevice>, String> {
        let cancel = self.inner.base_cancel.clone();
        self.discover_with_cancel(timeout, &cancel)
    }

    pub fn discover_with_cancel(
        &self,
        timeout: Duration,
        cancel: &Cancel,
    ) -> Result<Vec<DiscoveryDevice>, String> {
        let before = self.status();
        let streaming = before.state == State::Streaming;
        let preserve = matches!(
            before.state,
            State::Error | State::Pairing | State::Connecting | State::Reconnecting
        );
        if !streaming && !preserve {
            self.set_state(State::Discovering, None);
        }
        let adb_cancel = cancel.clone();
        let (net_devices, net_err, adb_devices) = thread::scope(|s| {
            let adb_handle = s.spawn(|| self.adb_devices(&adb_cancel));
            let (net_devices, net_err) = discovery::browse(timeout, cancel);
            let adb_devices = adb_handle.join().unwrap_or_default();
            (net_devices, net_err, adb_devices)
        });
        let mut devices = net_devices;
        devices.extend(adb_devices);
        if let Some(err) = net_err {
            if devices.is_empty() {
                if !streaming && !preserve {
                    self.set_state(State::Error, Some(err.clone()));
                }
                return Err(err);
            }
            self.log("warn", format!("network discovery: {err}"));
        }
        devices.sort_by(|a, b| a.label().cmp(b.label()));
        self.broadcast(Event {
            kind: "devices".to_string(),
            status: self.status(),
            log: None,
            devices: Some(devices.clone()),
        });
        if !streaming && !preserve {
            self.set_state(State::Idle, None);
        }
        Ok(devices)
    }

    pub fn start_auto_connect(&self) {
        let cfg = self.config();
        if !cfg.daemon.auto_connect {
            return;
        }
        if let Some(serial) = self.first_adb_serial() {
            if let Some(target) = self.hotplug_target(&serial) {
                self.log("info", format!("auto-connecting to USB device {serial}"));
                self.mark_transport_switch(Instant::now());
                match self.start_stream(&target) {
                    Ok(()) => return,
                    Err(e) => self.log("warn", format!("auto-connect USB: {e}")),
                }
            }
        }
        for dev in &cfg.devices {
            if !dev.token.is_empty() {
                self.log(
                    "info",
                    format!(
                        "auto-connecting to {}",
                        first_non_empty(&[&dev.name, &dev.address])
                    ),
                );
                if let Err(e) = self.start_stream(&dev.address) {
                    self.log("warn", format!("auto-connect: {e}"));
                }
                return;
            }
        }
    }

    fn first_adb_serial(&self) -> Option<String> {
        if !adb::available() {
            return None;
        }
        let cancel = Cancel::new();
        let serials = self.adb_hotplug_serials(&cancel);
        serials.into_iter().next()
    }

    pub fn shutdown(&self) {
        {
            let mut lc = self
                .inner
                .lifecycle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if lc.closed {
                return;
            }
            lc.closed = true;
        }
        self.disconnect();
        self.inner.base_cancel.cancel();
        let handles: Vec<JoinHandle<()>> = {
            let mut lc = self
                .inner
                .lifecycle
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            std::mem::take(&mut lc.threads)
        };
        for handle in handles {
            let _ = handle.join();
        }
        self.close_source();
        self.inner
            .subs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.inner
            .feeds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }
}

impl Inner {
    fn inner_cfg(&self) -> Config {
        self.cfg.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

fn first_non_empty<'a>(values: &[&'a str]) -> &'a str {
    for v in values {
        if !v.is_empty() {
            return v;
        }
    }
    ""
}

fn first_non_zero(values: &[i32]) -> i32 {
    for &v in values {
        if v != 0 {
            return v;
        }
    }
    0
}

/// Opens the daemon log for appending with one rotated generation when the
/// file exceeds 4 MiB, mode 0600.
pub fn open_daemon_log() -> Option<File> {
    use std::fs;
    let dir = config::dir();
    if config::ensure_private_dir(&dir).is_err() {
        return None;
    }
    let path = dir.join("daemon.log");
    let max_bytes = 4u64 << 20;
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > max_bytes {
            let _ = fs::remove_file(dir.join("daemon.log.1"));
            let _ = fs::rename(&path, dir.join("daemon.log.1"));
        }
    }
    let mut opts = fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path).ok()?;
    Some(file)
}

/// Playback/streaming helper used by the manual e2e harness; not part of the
/// daemon API surface (Go has a separate `sawt audio test` command).
pub fn generate_tone_frame_pcm(frame_bytes: usize) -> Vec<u8> {
    let mut pcm = vec![0u8; frame_bytes];
    let mut phase = 0.0;
    dsp::tone(&mut pcm, 48_000, 1, 440.0, &mut phase);
    pcm
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio;
    use crate::testutil::ENV_LOCK;
    #[cfg(unix)]
    use std::process::{Child, Command, Stdio};

    struct TestSink;
    impl AudioSink for TestSink {
        fn write(&self, _pcm: &[u8]) {}
        fn stats(&self) -> audio::SourceStats {
            audio::SourceStats {
                written: 0,
                dropped: 0,
                readers: 1,
            }
        }
        fn queue_stats(&self) -> crate::queue::QueueStats {
            crate::queue::QueueStats {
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
            "test-sink"
        }
        fn close(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[cfg(unix)]
    struct TestPhone {
        child: Child,
        port: u16,
        events: PathBuf,
    }

    #[cfg(unix)]
    impl TestPhone {
        fn addr(&self) -> String {
            format!("127.0.0.1:{}", self.port)
        }
    }

    #[cfg(unix)]
    impl Drop for TestPhone {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    #[cfg(unix)]
    fn generate_test_cert(dir: &std::path::Path) -> (PathBuf, PathBuf, String) {
        std::fs::create_dir_all(dir).unwrap();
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
        assert!(out.status.success(), "openssl x509 failed");
        let text = String::from_utf8_lossy(&out.stdout);
        let value = text.split_once('=').map(|(_, v)| v.trim()).unwrap_or("");
        let fp = value.replace(':', "").to_lowercase();
        assert_eq!(fp.len(), 64, "bad fingerprint from openssl: {text}");
        (cert, key, fp)
    }

    #[cfg(unix)]
    #[allow(clippy::zombie_processes)] // TestPhone owns the child and kills/waits in Drop
    fn start_test_phone(
        dir: &std::path::Path,
        cert: &std::path::Path,
        key: &std::path::Path,
        token: &str,
        name: &str,
        id: &str,
    ) -> TestPhone {
        std::fs::create_dir_all(dir).unwrap();
        let port_file = dir.join("port.txt");
        let events = dir.join("events.jsonl");
        let _ = std::fs::remove_file(&port_file);
        let _ = std::fs::remove_file(&events);
        let script = format!("{}/tests/mock_phone.py", env!("CARGO_MANIFEST_DIR"));
        let mut child = Command::new("python3")
            .arg(script)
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
                "stream",
                "--expected-token",
                token,
                "--name",
                name,
                "--id",
                id,
            ])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn mock phone");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(text) = std::fs::read_to_string(&port_file) {
                if let Ok(port) = text.trim().parse::<u16>() {
                    return TestPhone {
                        child,
                        port,
                        events,
                    };
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                panic!("mock phone did not write port file");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn wait_for<F: FnMut() -> bool>(timeout: Duration, mut f: F) -> bool {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if f() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        f()
    }

    fn temp_config_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sawt-daemon-test-{tag}-{}-{}",
            std::process::id(),
            crate::timefmt::now_unix_millis()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        dir
    }

    fn test_daemon(cfg: Config) -> Daemon {
        let d = Daemon::with_options(
            cfg,
            DaemonOptions {
                start_hotplug: false,
                source: None,
                mdns_hint: Some(String::new()),
            },
        );
        // Avoid running the external `iw` power-save probe in unit tests; it
        // can block for seconds on busy machines and adds timing noise.
        d.inner.power_save_warned.store(true, Ordering::SeqCst);
        d
    }

    #[test]
    fn status_json_field_order_and_omitempty() {
        let now = UNIX_EPOCH_FOR_TEST;
        let st = Status {
            state: State::Idle,
            device: String::new(),
            device_id: String::new(),
            address: String::new(),
            transport: String::new(),
            source: "sawt-plus".into(),
            rate: 48_000,
            channels: 1,
            frame_ms: 20,
            clients: 0,
            rtt_ms: 0,
            frames: 0,
            bytes: 0,
            dropped: 0,
            gain: 1.0,
            mute: false,
            since: now,
            last_frame_at: None,
            active: false,
            error: String::new(),
            queue_depth: 0,
            queue_max_depth: 0,
            queue_capacity: 8,
            queue_dropped: 0,
            queue_oldest_at: None,
            queue_newest_at: None,
            queue_oldest_age_ms: None,
            queue_newest_age_ms: None,
            audio_engine: None,
        };
        let json = st.to_json();
        assert!(json.starts_with("{\"state\":\"idle\",\"device\":\"\",\"device_id\":\"\",\"address\":\"\",\"transport\":\"\",\"source\":\"sawt-plus\",\"rate\":48000"));
        assert!(json.contains("\"last_frame_at\":\"0001-01-01T00:00:00Z\""));
        assert!(json.contains("\"active\":false"));
        assert!(!json.contains("\"error\""));
        assert!(!json.contains("queue_oldest_at"));
        assert!(json.contains(
            "\"queue_depth\":0,\"queue_max_depth\":0,\"queue_capacity\":8,\"queue_dropped\":0}"
        ));
    }

    const UNIX_EPOCH_FOR_TEST: SystemTime = SystemTime::UNIX_EPOCH;

    #[test]
    fn resolve_device_by_name_id_address_and_adb() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("resolve");
        let mut cfg = Config::new_default();
        cfg.devices = vec![DeviceEntry {
            id: "dev-1".into(),
            name: "Phone A".into(),
            address: "192.168.1.10:8765".into(),
            token: "tok".into(),
            cert_sha256: String::new(),
        }];
        let d = test_daemon(cfg);
        for target in ["Phone A", "dev-1"] {
            let (entry, transport) = d.resolve_device(target).unwrap();
            assert_eq!(transport, "wifi");
            assert_eq!(entry.address, "192.168.1.10:8765");
            assert_eq!(entry.id, "dev-1");
        }
        let (entry, _) = d.resolve_device("192.168.1.10").unwrap();
        assert_eq!(entry.address, "192.168.1.10:8765");
        let (entry, transport) = d.resolve_device("adb:ABC").unwrap();
        assert_eq!(transport, "adb");
        assert_eq!(entry.address, "adb:ABC");
        assert_eq!(entry.name, "ADB ABC");
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_device_single_saved_default_and_no_device() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("resolve2");
        let mut cfg = Config::new_default();
        cfg.devices = vec![DeviceEntry {
            id: "d".into(),
            address: "192.168.1.20:8765".into(),
            ..Default::default()
        }];
        let d = test_daemon(cfg);
        let (entry, _) = d.resolve_device("").unwrap();
        assert_eq!(entry.address, "192.168.1.20:8765");
        d.shutdown();
        let dir2 = temp_config_dir("resolve3");
        let d2 = test_daemon(Config::new_default());
        assert_eq!(d2.resolve_device("").unwrap_err(), ERR_NO_DEVICE);
        d2.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn pairing_throttle_transitions() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("throttle");
        let d = test_daemon(Config::new_default());
        let addr = "192.168.1.10:9000";
        assert_eq!(d.pair_wait(addr).unwrap(), Duration::ZERO);
        let mut prev = Duration::ZERO;
        for i in 0..3 {
            d.pair_note(addr, false, Duration::ZERO);
            let wait = d.pair_wait(addr).unwrap();
            assert!(wait > Duration::ZERO);
            if i > 0 {
                assert!(wait > prev, "backoff should grow");
            }
            prev = wait;
        }
        assert!(prev >= Duration::from_secs(2) && prev <= Duration::from_secs(8));
        for _ in 3..PAIR_MAX_FAILS {
            d.pair_note(addr, false, Duration::ZERO);
        }
        let err = d.pair_wait(addr).unwrap_err();
        assert!(err.contains("too many failed pairing attempts"));
        // Other address unaffected.
        assert_eq!(d.pair_wait("192.168.1.11:9000").unwrap(), Duration::ZERO);
        // Success clears.
        d.pair_note(addr, true, Duration::ZERO);
        assert_eq!(d.pair_wait(addr).unwrap(), Duration::ZERO);
        // retry_after extends.
        d.pair_note("192.168.1.12:9000", false, Duration::from_secs(600));
        let wait = d.pair_wait("192.168.1.12:9000").unwrap();
        assert!(
            wait >= Duration::from_secs(290) && wait <= Duration::from_secs(300),
            "retry_after should be capped at 300s, got {wait:?}"
        );
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paired_adb_target_rules() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("adbtarget");
        let wifi_paired = DeviceEntry {
            id: "p1".into(),
            name: "Phone".into(),
            address: "192.168.1.5:8765".into(),
            token: "tok1".into(),
            ..Default::default()
        };
        let wifi_paired2 = DeviceEntry {
            id: "p2".into(),
            name: "Phone2".into(),
            address: "192.168.1.6:8765".into(),
            token: "tok2".into(),
            ..Default::default()
        };
        let adb_paired = DeviceEntry {
            id: "a1".into(),
            name: "PhoneUSB".into(),
            address: "adb:SERIAL1".into(),
            token: "tokA".into(),
            ..Default::default()
        };
        let adb_unpaired = DeviceEntry {
            id: "a2".into(),
            name: "PhoneUSB2".into(),
            address: "adb:SERIAL2".into(),
            ..Default::default()
        };
        let cases: Vec<(Vec<DeviceEntry>, &str, Option<String>)> = vec![
            (vec![wifi_paired.clone()], "", None),
            (vec![], "SERIAL9", None),
            (
                vec![adb_paired.clone()],
                "SERIAL1",
                Some("adb:SERIAL1".into()),
            ),
            (vec![adb_unpaired.clone()], "SERIAL2", None),
            (vec![adb_unpaired.clone()], "SERIAL9", None),
            (
                vec![wifi_paired.clone()],
                "SERIAL9",
                Some("adb:SERIAL9".into()),
            ),
            (
                vec![wifi_paired.clone(), wifi_paired2.clone()],
                "SERIAL9",
                None,
            ),
            (
                vec![
                    adb_paired.clone(),
                    wifi_paired.clone(),
                    wifi_paired2.clone(),
                ],
                "SERIAL1",
                Some("adb:SERIAL1".into()),
            ),
            (
                vec![adb_unpaired.clone(), wifi_paired.clone()],
                "SERIAL2",
                Some("adb:SERIAL2".into()),
            ),
        ];
        for (devs, serial, want) in cases {
            let mut cfg = Config::new_default();
            cfg.devices = devs;
            let d = test_daemon(cfg);
            assert_eq!(d.paired_adb_target(serial), want, "serial {serial}");
            d.shutdown();
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn update_config_keeps_audio_when_omitted() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("updatecfg");
        let mut cfg = Config::new_default();
        cfg.audio.gain = 1.7;
        cfg.audio.mute = true;
        let d = test_daemon(cfg.clone());
        let mut incoming = Config {
            audio: config::AudioConfig::default(),
            daemon: config::DaemonConfig::default(),
            ui: cfg.ui.clone(),
            devices: Vec::new(),
        };
        d.update_config(incoming.clone()).unwrap();
        let got = d.config();
        assert_eq!(got.audio.gain, 1.7);
        assert!(got.audio.mute);
        assert_eq!(got.audio.rate, cfg.audio.rate);
        // Changing web_addr is refused.
        incoming.daemon.web_addr = "127.0.0.1:9999".into();
        incoming.audio = cfg.audio.clone();
        assert!(d.update_config(incoming).is_err());
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn start_stream_after_shutdown_returns_closed() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("closed");
        let mut cfg = Config::new_default();
        cfg.devices = vec![DeviceEntry {
            id: "dev".into(),
            name: "Phone".into(),
            address: "192.168.1.10:8765".into(),
            ..Default::default()
        }];
        let d = test_daemon(cfg);
        d.shutdown();
        assert_eq!(d.start_stream("Phone").unwrap_err(), ERR_CLOSED);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsubscribe_during_broadcast_does_not_deadlock() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("subs");
        let d = test_daemon(Config::new_default());
        for _ in 0..100 {
            let sub = d.subscribe();
            d.log("info", "broadcast");
            sub.cancel();
        }
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_mirrors_to_writer_and_memory_ring_caps_at_300() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("log");
        let d = test_daemon(Config::new_default());
        let buf = Arc::new(Mutex::new(Vec::<u8>::new()));
        struct SharedWriter(Arc<Mutex<Vec<u8>>>);
        impl Write for SharedWriter {
            fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(buf);
                Ok(buf.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        d.set_log_output(Some(Box::new(SharedWriter(Arc::clone(&buf)))));
        d.log("warn", "cannot reach Sawt+ at 192.168.1.5:8765");
        let out = String::from_utf8(buf.lock().unwrap().clone()).unwrap();
        assert!(out.contains("WARN "));
        assert!(out.contains("cannot reach Sawt+ at 192.168.1.5:8765"));
        assert!(out.contains("-") && out.contains(":"));
        for i in 0..350 {
            d.log("info", format!("line {i}"));
        }
        assert_eq!(d.logs().len(), 300);
        assert_eq!(d.logs()[0].message, "line 50");
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn log_disables_failing_writer_but_keeps_memory() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("logfail");
        let d = test_daemon(Config::new_default());
        let counter = Arc::new(AtomicU64::new(0));
        struct CountFail(Arc<AtomicU64>);
        impl Write for CountFail {
            fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Err(std::io::Error::other("disk full"))
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        d.set_log_output(Some(Box::new(CountFail(Arc::clone(&counter)))));
        d.log("error", "first");
        d.log("error", "second");
        assert_eq!(counter.load(Ordering::Relaxed), 1);
        assert_eq!(d.logs().len(), 2);
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fingerprints_hint_selection() {
        let valid = "a".repeat(64);
        let devices = vec![
            DiscoveryDevice {
                address: "192.168.1.5:8765".into(),
                cert_sha256: "not-a-fingerprint".into(),
                ..Default::default()
            },
            DiscoveryDevice {
                address: "192.168.1.6:8765".into(),
                cert_sha256: valid.clone(),
                ..Default::default()
            },
        ];
        assert_eq!(
            Daemon::fingerprint_hint_from_devices(&devices, "192.168.1.5:8765"),
            ""
        );
        assert_eq!(
            Daemon::fingerprint_hint_from_devices(&devices, "192.168.1.6:8765"),
            valid
        );
        assert_eq!(
            Daemon::fingerprint_hint_from_devices(&devices, "192.168.1.7:8765"),
            ""
        );
    }

    #[test]
    fn adopt_rediscovered_address_pin_rules() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("adopt");
        let d = test_daemon(Config::new_default());
        let mut entry = DeviceEntry {
            id: "phone-1".into(),
            name: "My Phone".into(),
            address: "192.168.1.10:8765".into(),
            token: "secret-token".into(),
            cert_sha256: "a".repeat(64),
        };
        let spoofed = DiscoveryDevice {
            id: "attacker".into(),
            name: "My Phone".into(),
            address: "192.168.1.99:8765".into(),
            transport: "wifi".into(),
            ..Default::default()
        };
        let real = DiscoveryDevice {
            id: "phone-1".into(),
            name: "My Phone".into(),
            address: "192.168.1.11:8765".into(),
            transport: "wifi".into(),
            ..Default::default()
        };
        // Spoofed name rejected when identity check fails.
        assert!(!d.adopt_rediscovered_address(
            &mut entry,
            std::slice::from_ref(&spoofed),
            |_, _| false
        ));
        assert_eq!(entry.address, "192.168.1.10:8765");
        assert_eq!(entry.token, "secret-token");
        assert_eq!(entry.cert_sha256, "a".repeat(64));
        // Same name but a conflicting device id is rejected even if the
        // verifier would accept the address.
        assert!(!d.adopt_rediscovered_address(
            &mut entry,
            std::slice::from_ref(&spoofed),
            |_, _| true
        ));
        assert_eq!(entry.address, "192.168.1.10:8765");
        assert_eq!(entry.id, "phone-1");
        // First candidate fails, second passes.
        d.inner.cfg.write().unwrap().upsert_device(entry.clone());
        let verify = |_: &DeviceEntry, addr: &str| addr == "192.168.1.11:8765";
        assert!(d.adopt_rediscovered_address(&mut entry, &[spoofed.clone(), real.clone()], verify));
        assert_eq!(entry.address, "192.168.1.11:8765");
        assert!(!d.config().find_device("192.168.1.10:8765").is_some());
        assert!(d.config().find_device("192.168.1.11:8765").is_some());
        // Unchanged address ignored.
        let same = DiscoveryDevice {
            id: "phone-1".into(),
            name: "My Phone".into(),
            address: "192.168.1.11:8765".into(),
            transport: "wifi".into(),
            ..Default::default()
        };
        assert!(!d.adopt_rediscovered_address(&mut entry, &[same], |_, _| true));
        // adb and empty candidates skipped.
        let adb_dev = DiscoveryDevice {
            id: "phone-1".into(),
            name: "My Phone".into(),
            address: "adb:ABC".into(),
            transport: "adb".into(),
            ..Default::default()
        };
        let empty = DiscoveryDevice {
            id: "phone-1".into(),
            name: "My Phone".into(),
            address: String::new(),
            transport: "wifi".into(),
            ..Default::default()
        };
        assert!(!d.adopt_rediscovered_address(&mut entry, &[adb_dev, empty], |_, _| true));
        // Without ID/name rediscover refuses before I/O.
        let mut anonymous = DeviceEntry {
            address: "192.168.1.10:8765".into(),
            ..Default::default()
        };
        let cancel = Cancel::new();
        assert!(!d.rediscover(&cancel, &mut anonymous, true));
        // No pinned certificate refuses fail-closed without dialing.
        let no_pin = DeviceEntry {
            id: "x".into(),
            name: "Phone".into(),
            address: "192.0.2.1:8765".into(),
            ..Default::default()
        };
        assert!(!d.verify_rediscover_candidate(&no_pin, "192.0.2.1:8765", &cancel));
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn process_pcm_applies_gain_mute_and_counts() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("pcm");
        struct FakeSink {
            written: Mutex<Vec<Vec<u8>>>,
            queue: Mutex<crate::queue::QueueStats>,
            name: String,
        }
        impl AudioSink for FakeSink {
            fn write(&self, pcm: &[u8]) {
                self.written.lock().unwrap().push(pcm.to_vec());
            }
            fn stats(&self) -> audio::SourceStats {
                audio::SourceStats {
                    written: 0,
                    dropped: 0,
                    readers: 1,
                }
            }
            fn queue_stats(&self) -> crate::queue::QueueStats {
                self.queue.lock().unwrap().clone()
            }
            fn name(&self) -> &str {
                &self.name
            }
            fn close(&self) -> Result<(), String> {
                Ok(())
            }
        }
        let mut cfg = Config::new_default();
        cfg.audio.gain = 2.0;
        let d = test_daemon(cfg);
        let sink = Arc::new(FakeSink {
            written: Mutex::new(Vec::new()),
            queue: Mutex::new(crate::queue::QueueStats {
                depth: 1,
                max_depth: 2,
                capacity: 8,
                dropped: 0,
                oldest: Some(Instant::now()),
                newest: Some(Instant::now()),
                oldest_wall: Some(SystemTime::now()),
                newest_wall: Some(SystemTime::now()),
            }),
            name: "fake".into(),
        });
        d.set_source(sink.clone());
        let feed = d.feed();
        let mut frame = vec![0u8; 4];
        frame[0..2].copy_from_slice(&1000i16.to_le_bytes());
        frame[2..4].copy_from_slice(&(-1000i16).to_le_bytes());
        d.process_pcm(&mut frame);
        assert_eq!(sink.written.lock().unwrap()[0], frame);
        let got = feed.try_recv().unwrap();
        assert_eq!(got, frame);
        let st = d.status();
        assert_eq!(st.frames, 1);
        assert_eq!(st.bytes, 4);
        assert_eq!(st.queue_depth, 1);
        assert!(st.queue_oldest_at.is_some());
        assert!(st.queue_oldest_age_ms.is_some());
        // Mute zeroes.
        d.set_mute(true);
        let mut frame2 = vec![1u8; 4];
        d.process_pcm(&mut frame2);
        assert_eq!(frame2, vec![0u8; 4]);
        assert_eq!(sink.written.lock().unwrap()[1], vec![0u8; 4]);
        assert_eq!(d.status().frames, 2);
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn resolve_legacy_adb_target_any_and_named() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("resolveadb");
        let d = test_daemon(Config::new_default());
        let (entry, transport) = d.resolve_device("adb").unwrap();
        assert_eq!(transport, "adb");
        assert_eq!(entry.address, "adb");
        assert_eq!(entry.id, "adb");
        assert_eq!(entry.name, "ADB adb");
        let (entry, transport) = d.resolve_device("adb:XYZ").unwrap();
        assert_eq!(transport, "adb");
        assert_eq!(entry.name, "ADB XYZ");
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stats_control_ignores_negative_clients() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("statsneg");
        let d = test_daemon(Config::new_default());
        let mut msg = Message {
            msg_type: "stats".into(),
            clients: 3,
            rtt_ms: 5,
            ..Default::default()
        };
        d.handle_control(&msg);
        assert_eq!(d.status().clients, 3);
        assert_eq!(d.status().rtt_ms, 5);
        msg.clients = -1;
        msg.rtt_ms = 0;
        d.handle_control(&msg);
        assert_eq!(d.status().clients, 3, "negative clients must be ignored");
        assert_eq!(d.status().rtt_ms, 5);
        msg.clients = 0;
        d.handle_control(&msg);
        assert_eq!(d.status().clients, 0);
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn retry_after_clamping_and_checked_instant_math() {
        assert_eq!(retry_after_from_secs(-1), Duration::ZERO);
        assert_eq!(retry_after_from_secs(0), Duration::ZERO);
        assert_eq!(retry_after_from_secs(1), Duration::from_secs(1));
        assert_eq!(retry_after_from_secs(10_000), Duration::from_secs(300));
        assert_eq!(retry_after_from_secs(i64::MAX), Duration::from_secs(300));
        assert_eq!(clamp_retry_after(Duration::MAX), Duration::from_secs(300));
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("retryclamp");
        let d = test_daemon(Config::new_default());
        d.pair_note("a:1", false, Duration::MAX);
        let wait = d.pair_wait("a:1").unwrap();
        assert!(wait > Duration::from_secs(290) && wait <= Duration::from_secs(300));
        d.pair_note("b:1", false, Duration::from_secs(i64::MAX as u64));
        let wait = d.pair_wait("b:1").unwrap();
        assert!(wait > Duration::from_secs(290) && wait <= Duration::from_secs(300));
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn take_over_usb_rules_and_user_disconnect_reset() {
        assert!(Daemon::should_take_over_usb(
            false,
            "192.168.1.5:8765",
            State::Idle,
            "SER"
        ));
        assert!(Daemon::should_take_over_usb(
            false,
            "192.168.1.5:8765",
            State::Error,
            "SER"
        ));
        assert!(!Daemon::should_take_over_usb(
            true,
            "192.168.1.5:8765",
            State::Idle,
            "SER"
        ));
        assert!(!Daemon::should_take_over_usb(
            false,
            "adb:SER",
            State::Idle,
            "SER"
        ));
        assert!(Daemon::should_take_over_usb(
            false,
            "192.168.1.5:8765",
            State::Streaming,
            "SER"
        ));
        assert!(!Daemon::should_take_over_usb(
            false,
            "192.168.1.5:8765",
            State::Pairing,
            "SER"
        ));
        assert!(!Daemon::should_take_over_usb(
            false,
            "192.168.1.5:8765",
            State::Idle,
            ""
        ));

        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("userdisc");
        let d = test_daemon(Config::new_default());
        d.disconnect_user();
        assert!(d.inner.user_disconnected.load(Ordering::SeqCst));
        assert_eq!(d.status().state, State::Idle);
        d.inner.user_disconnected.store(true, Ordering::SeqCst);
        // Starting any stream clears the explicit-disconnect flag.
        d.start_stream("127.0.0.1:1").unwrap();
        assert!(!d.inner.user_disconnected.load(Ordering::SeqCst));
        d.disconnect();
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repeated_start_disconnect_reaps_finished_threads() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("reap");
        let mut cfg = Config::new_default();
        cfg.daemon.reconnect = false;
        let d = test_daemon(cfg);
        let mut max_handles = 0usize;
        for _ in 0..25 {
            let _ = d.start_stream("127.0.0.1:1");
            std::thread::sleep(Duration::from_millis(8));
            max_handles = max_handles.max(d.tracked_thread_count());
        }
        std::thread::sleep(Duration::from_millis(150));
        d.disconnect();
        assert!(
            max_handles <= 8,
            "finished thread handles grew unbounded: max {max_handles}"
        );
        assert_eq!(
            d.tracked_thread_count(),
            0,
            "all finished handles should be reaped"
        );
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rediscover_overall_deadline_bounds_candidates() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("reddeadline");
        let d = test_daemon(Config::new_default());
        let entry = DeviceEntry {
            id: "p".into(),
            name: "P".into(),
            address: "192.0.2.1:8765".into(),
            cert_sha256: "a".repeat(64),
            ..Default::default()
        };
        let cancel = Cancel::new();
        let deadline = Instant::now() + Duration::from_millis(10);
        let start = Instant::now();
        assert!(!d.verify_rediscover_candidate_until(&entry, "127.0.0.1:1", &cancel, deadline));
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "verification ignored deadline: {:?}",
            start.elapsed()
        );
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn adb_retry_backoff_is_capped_at_two_seconds_and_resets() {
        let base = Duration::from_secs(1);
        let max = Duration::from_secs(2);
        // Rapid failures: 1 -> 2 -> 2 -> 2 (never 4/8/16 like the old bug).
        let (d1, n1) = Daemon::adb_retry_delays(base, Duration::from_millis(100));
        assert_eq!((d1, n1), (base, max));
        let (d2, n2) = Daemon::adb_retry_delays(max, Duration::from_millis(100));
        assert_eq!((d2, n2), (max, max));
        let (d3, n3) = Daemon::adb_retry_delays(max, Duration::from_secs(1));
        assert_eq!((d3, n3), (max, max));
        // A session that actually streamed resets the delay to 1 s.
        let (d4, n4) = Daemon::adb_retry_delays(max, ADB_RECONNECT_RESET_AFTER);
        assert_eq!((d4, n4), (base, max));
    }

    #[test]
    fn error_classification_and_reconnecting_state_json() {
        for transient in [
            "adb: adb stream: EOF",
            "adb stream: i/o timeout",
            "adb: adb device SER disappeared",
            "connect to 127.0.0.1:8765: Connection refused (os error 111)",
            "stream closed: i/o timeout",
        ] {
            assert!(
                !error_needs_action(transient),
                "should be transient: {transient}"
            );
        }
        for real in [
            "adb not found",
            "adb: adb not found",
            "adb auth: permission denied",
            "adb forward tcp:0 localabstract:sawt-plus: error: device unauthorized",
            "adb: no permissions (udev missing)",
            "connect to 127.0.0.1:8765: tls: certificate fingerprint mismatch",
            "websocket: read limit exceeded",
            "connect to 127.0.0.1:18988: tls handshake: i/o timeout",
            "device error: invalid token",
        ] {
            assert!(error_needs_action(real), "should need action: {real}");
        }
        let mut st = Status {
            state: State::Reconnecting,
            device: String::new(),
            device_id: String::new(),
            address: String::new(),
            transport: String::new(),
            source: "sawt-plus".into(),
            rate: 48_000,
            channels: 1,
            frame_ms: 20,
            clients: 0,
            rtt_ms: 0,
            frames: 0,
            bytes: 0,
            dropped: 0,
            gain: 1.0,
            mute: false,
            since: UNIX_EPOCH_FOR_TEST,
            last_frame_at: None,
            active: false,
            error: String::new(),
            queue_depth: 0,
            queue_max_depth: 0,
            queue_capacity: 8,
            queue_dropped: 0,
            queue_oldest_at: None,
            queue_newest_at: None,
            queue_oldest_age_ms: None,
            queue_newest_age_ms: None,
            audio_engine: None,
        };
        assert!(st.to_json().starts_with("{\"state\":\"reconnecting\""));
        assert!(!st.to_json().contains("\"error\""));
        let parsed = Status::from_json_str(&st.to_json()).unwrap();
        assert_eq!(parsed.state, State::Reconnecting);
        assert!(parsed.error.is_empty());
        st.state = State::Idle;
    }

    #[test]
    fn discover_preserves_error_and_reconnecting_states() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("discover-preserve");
        let mut cfg = Config::new_default();
        cfg.daemon.reconnect = false;
        let d = test_daemon(cfg);
        d.set_state(State::Error, Some("certificate fault".to_string()));
        let cancel = Cancel::new();
        let _ = d.discover_with_cancel(Duration::from_millis(10), &cancel);
        assert_eq!(d.status().state, State::Error);
        assert_eq!(d.status().error, "certificate fault");
        d.set_state(State::Reconnecting, None);
        let _ = d.discover_with_cancel(Duration::from_millis(10), &cancel);
        assert_eq!(d.status().state, State::Reconnecting);
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wifi_rediscover_schedule_first_failure_then_every_ten() {
        let due: Vec<usize> = (1..=25).filter(|&n| wifi_rediscover_due(n)).collect();
        assert_eq!(due, vec![1, 10, 20]);
    }

    #[cfg(unix)]
    #[test]
    fn usb_fallback_rediscovers_new_wifi_address_and_streams() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("usb-rediscover");
        let (cert, key, fp) = generate_test_cert(&dir.join("cert"));
        let phone = start_test_phone(
            &dir.join("phone"),
            &cert,
            &key,
            "secret-token",
            "Fake Phone",
            "fake-id",
        );
        let new_addr = phone.addr();
        let new_port = phone.port;
        let events_path = phone.events.clone();
        let mut cfg = Config::new_default();
        cfg.devices = vec![DeviceEntry {
            id: "fake-id".into(),
            name: "Fake Phone".into(),
            address: "127.0.0.1:1".into(),
            token: "secret-token".into(),
            cert_sha256: fp.clone(),
        }];
        let d = test_daemon(cfg);
        d.set_source(Arc::new(TestSink));
        let candidate_addr = new_addr.clone();
        d.set_rediscover_hook(Some(Box::new(move |_, _| {
            (
                vec![DiscoveryDevice {
                    id: "fake-id".into(),
                    name: "Fake Phone".into(),
                    host: "127.0.0.1".into(),
                    address: candidate_addr.clone(),
                    port: new_port,
                    version: "1".into(),
                    transport: "wifi".into(),
                    ..Default::default()
                }],
                None,
            )
        })));
        *d.inner
            .last_target
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = "adb:SER".into();
        *d.inner
            .last_wifi_target
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = "127.0.0.1:1".into();

        let cfg_snap = d.config();
        let mut monitor = TransportMonitor::default();
        let t0 = Instant::now();
        d.reconcile_transport(&cfg_snap, &[], &mut monitor, t0);
        d.reconcile_transport(
            &cfg_snap,
            &[],
            &mut monitor,
            t0 + TRANSPORT_FALLBACK_DEBOUNCE + Duration::from_millis(1),
        );
        let recovered = wait_for(Duration::from_secs(6), || {
            let st = d.status();
            st.state == State::Streaming && st.address == new_addr && st.frames > 0
        });
        if !recovered {
            let st = d.status();
            let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
            panic!(
                "USB fallback did not recover/stream: state={:?} addr={} err={} logs={logs:?}",
                st.state, st.address, st.error
            );
        }
        let st = d.status();
        assert_eq!(st.transport, "wifi");
        assert_eq!(st.device, "Fake Phone");
        assert_eq!(st.device_id, "fake-id");
        let cfg = d.config();
        assert_eq!(cfg.devices.len(), 1);
        let saved = &cfg.devices[0];
        assert_eq!(saved.address, new_addr);
        assert_eq!(saved.token, "secret-token");
        assert_eq!(saved.cert_sha256, fp);
        assert_eq!(saved.id, "fake-id");
        assert_eq!(saved.name, "Fake Phone");
        assert_eq!(
            *d.inner
                .last_wifi_target
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
            new_addr
        );
        assert_eq!(
            *d.inner
                .last_target
                .lock()
                .unwrap_or_else(|e| e.into_inner()),
            new_addr
        );
        let disk = crate::config::load().unwrap();
        assert_eq!(disk.devices.len(), 1);
        assert_eq!(disk.devices[0].address, new_addr);
        assert_eq!(disk.devices[0].token, "secret-token");
        assert_eq!(disk.devices[0].cert_sha256, fp);
        assert_eq!(disk.devices[0].id, "fake-id");
        assert_eq!(disk.devices[0].name, "Fake Phone");
        let events = std::fs::read_to_string(&events_path).unwrap_or_default();
        assert!(events.contains("\"token_ok\":true"), "events={events}");
        assert!(!events.contains("\"event\":\"pair\""), "events={events}");
        let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
        assert!(logs
            .iter()
            .any(|m| m.contains("USB disconnected; switching to saved Wi-Fi 127.0.0.1:1")));
        assert!(logs
            .iter()
            .any(|m| m.contains(&format!("rediscovered Fake Phone at {new_addr}"))));
        d.disconnect();
        d.shutdown();
        drop(phone);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn rediscover_rejects_spoofed_candidate_with_different_certificate() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("spoof-rediscover");
        let (_real_cert, _real_key, real_fp) = generate_test_cert(&dir.join("real-cert"));
        let (spoof_cert, spoof_key, spoof_fp) = generate_test_cert(&dir.join("spoof-cert"));
        assert_ne!(real_fp, spoof_fp);
        let phone = start_test_phone(
            &dir.join("spoof-phone"),
            &spoof_cert,
            &spoof_key,
            "secret-token",
            "Fake Phone",
            "fake-id",
        );
        let spoof_addr = phone.addr();
        let mut cfg = Config::new_default();
        cfg.devices = vec![DeviceEntry {
            id: "fake-id".into(),
            name: "Fake Phone".into(),
            address: "127.0.0.1:1".into(),
            token: "secret-token".into(),
            cert_sha256: real_fp.clone(),
        }];
        let d = test_daemon(cfg);
        d.save_config().unwrap();
        let candidate_addr = spoof_addr.clone();
        d.set_rediscover_hook(Some(Box::new(move |_, _| {
            (
                vec![DiscoveryDevice {
                    id: "fake-id".into(),
                    name: "Fake Phone".into(),
                    address: candidate_addr.clone(),
                    transport: "wifi".into(),
                    ..Default::default()
                }],
                None,
            )
        })));
        let mut entry = d.config().devices[0].clone();
        let cancel = Cancel::new();
        assert!(!d.rediscover(&cancel, &mut entry, true));
        assert_eq!(entry.address, "127.0.0.1:1");
        assert_eq!(entry.id, "fake-id");
        assert_eq!(entry.name, "Fake Phone");
        assert_eq!(entry.token, "secret-token");
        assert_eq!(entry.cert_sha256, real_fp);
        let cfg = d.config();
        assert_eq!(cfg.devices.len(), 1);
        assert_eq!(cfg.devices[0].address, "127.0.0.1:1");
        assert_eq!(cfg.devices[0].token, "secret-token");
        assert_eq!(cfg.devices[0].cert_sha256, real_fp);
        let disk = crate::config::load().unwrap();
        assert_eq!(disk.devices[0].address, "127.0.0.1:1");
        assert_eq!(disk.devices[0].token, "secret-token");
        assert_eq!(disk.devices[0].cert_sha256, real_fp);
        let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
        assert!(
            logs.iter()
                .any(|m| m.contains("failed identity check") && m.contains("fingerprint mismatch")),
            "logs={logs:?}"
        );
        assert!(!logs.iter().any(|m| m.contains("rediscovered")));
        d.shutdown();
        drop(phone);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wifi_loop_no_candidate_stays_calm_reconnecting_without_log_spam() {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = temp_config_dir("no-candidate");
        let mut cfg = Config::new_default();
        cfg.daemon.reconnect = true;
        cfg.devices = vec![DeviceEntry {
            id: "fake-id".into(),
            name: "Fake Phone".into(),
            address: "127.0.0.1:1".into(),
            token: "secret-token".into(),
            cert_sha256: "a".repeat(64),
        }];
        let d = test_daemon(cfg);
        d.set_source(Arc::new(TestSink));
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let calls_for_hook = Arc::clone(&calls);
        d.set_rediscover_hook(Some(Box::new(move |_, _| {
            calls_for_hook.fetch_add(1, Ordering::SeqCst);
            (Vec::new(), None)
        })));
        d.start_stream("127.0.0.1:1").unwrap();
        assert!(wait_for(Duration::from_millis(800), || {
            calls.load(Ordering::SeqCst) >= 1
        }));
        std::thread::sleep(Duration::from_millis(700));
        let st = d.status();
        assert_eq!(st.state, State::Reconnecting);
        assert!(st.error.is_empty());
        assert_eq!(st.address, "127.0.0.1:1");
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "rediscovery must not run on every failure"
        );
        let logs: Vec<String> = d.logs().into_iter().map(|l| l.message).collect();
        assert_eq!(
            logs.iter()
                .filter(|m| m.contains("automatic lookup"))
                .count(),
            0,
            "first silent rediscovery must not spam logs: {logs:?}"
        );
        let reconnect_logs = logs
            .iter()
            .filter(|m| m.contains("reconnecting in"))
            .count();
        assert!(
            reconnect_logs <= 4,
            "excessive reconnect logs ({reconnect_logs}): {logs:?}"
        );
        d.disconnect();
        d.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fresh_hotplug_serials_tracks_appearance_and_removal() {
        let mut seen = HashMap::new();
        let present = vec!["A".to_string(), "B".to_string()];
        assert_eq!(Daemon::fresh_hotplug_serials(&mut seen, &present), present);
        assert!(Daemon::fresh_hotplug_serials(&mut seen, &present).is_empty());
        let next = vec!["B".to_string(), "C".to_string()];
        assert_eq!(
            Daemon::fresh_hotplug_serials(&mut seen, &next),
            vec!["C".to_string()]
        );
        assert!(seen.contains_key("B") && seen.contains_key("C") && !seen.contains_key("A"));
    }
}
