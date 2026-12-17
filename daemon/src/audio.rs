//! Audio output pipeline (legacy Go parity): PipeWire
//! `module-pipe-source` over a FIFO, 8-frame drop-oldest queue, 150 ms write
//! grace with 2 ms retry, non-fatal F_SETPIPE_SZ.

#[cfg(unix)]
use crate::cancel::Cancel;
#[cfg(unix)]
use crate::config;
use crate::config::AudioConfig;
use crate::json::{Value, J};
#[cfg(unix)]
use crate::proc;
#[cfg(any(unix, test))]
use crate::queue::QUEUE_CAPACITY;
use crate::queue::{FrameQueue, QueueStats};
#[cfg(unix)]
use crate::sys;
#[cfg(unix)]
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
#[cfg(unix)]
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
#[cfg(unix)]
use std::os::unix::io::AsRawFd;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(unix)]
use std::sync::Mutex;
use std::thread;
#[cfg(unix)]
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const FIFO_WRITE_GRACE: Duration = Duration::from_millis(150);
pub const PIPE_SIZE: i32 = 8192;
/// WASAPI shared-mode buffer duration requested on Windows (ms).
pub const WASAPI_BUFFER_MS: u32 = 60;
#[cfg(unix)]
const PACTL_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriterSnapshot {
    pub frames_written: u64,
    pub write_dropped: u64,
    pub write_timeouts: u64,
    pub bytes_written: u64,
}

#[derive(Default)]
pub struct WriterStats {
    pub frames_written: AtomicU64,
    pub write_dropped: AtomicU64,
    pub write_timeouts: AtomicU64,
    pub bytes_written: AtomicU64,
}

impl WriterStats {
    pub fn snapshot(&self) -> WriterSnapshot {
        WriterSnapshot {
            frames_written: self.frames_written.load(Ordering::Relaxed),
            write_dropped: self.write_dropped.load(Ordering::Relaxed),
            write_timeouts: self.write_timeouts.load(Ordering::Relaxed),
            bytes_written: self.bytes_written.load(Ordering::Relaxed),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SourceStats {
    pub written: u64,
    pub dropped: u64,
    pub readers: i32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDiagnostics {
    pub engine: String,
    pub buffer_ms: u32,
    pub stream_latency_ms: f64,
    pub underrun_frames: u64,
    pub reopen_count: u64,
    pub last_error: String,
    pub device: String,
}

impl AudioDiagnostics {
    pub fn to_j(&self) -> J {
        let mut fields = vec![
            ("engine".to_string(), J::str(&self.engine)),
            ("buffer_ms".to_string(), J::UInt(self.buffer_ms as u64)),
            (
                "stream_latency_ms".to_string(),
                J::Float(self.stream_latency_ms),
            ),
            ("underrun_frames".to_string(), J::UInt(self.underrun_frames)),
            ("reopen_count".to_string(), J::UInt(self.reopen_count)),
        ];
        if !self.last_error.is_empty() {
            fields.push(("last_error".to_string(), J::str(&self.last_error)));
        }
        fields.push(("device".to_string(), J::str(&self.device)));
        J::Obj(fields)
    }

    pub fn from_json_value(v: &Value) -> Option<Self> {
        if !matches!(v, Value::Object(_)) {
            return None;
        }
        let s = |key: &str| {
            v.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let u = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
        let f = |key: &str| v.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        Some(Self {
            engine: s("engine"),
            buffer_ms: u("buffer_ms") as u32,
            stream_latency_ms: f("stream_latency_ms"),
            underrun_frames: u("underrun_frames"),
            reopen_count: u("reopen_count"),
            last_error: s("last_error"),
            device: s("device"),
        })
    }
}

/// Abstract audio sink so daemon tests can substitute a fake sink.
pub trait AudioSink: Send + Sync {
    fn write(&self, pcm: &[u8]);
    fn stats(&self) -> SourceStats;
    fn queue_stats(&self) -> QueueStats;
    fn name(&self) -> &str;
    fn close(&self) -> Result<(), String>;
    fn writer_snapshot(&self) -> Option<WriterSnapshot> {
        None
    }
    fn diagnostics(&self) -> Option<AudioDiagnostics> {
        None
    }
    fn start(&self) -> Result<(), String> {
        Ok(())
    }
}

/// Drains queued PCM frames into `pending` until at least `need_bytes` are
/// buffered or the queue is empty.
pub fn drain_pending(queue: &FrameQueue, pending: &mut Vec<u8>, need_bytes: usize) {
    while pending.len() < need_bytes {
        match queue.pop() {
            Some(frame) => {
                if !frame.data.is_empty() {
                    pending.extend_from_slice(&frame.data);
                }
            }
            None => break,
        }
    }
}

/// Fills `out` from the front of `pending`, zero-filling any shortage. Returns
/// the number of device frames (in `frame_bytes` units, rounded up for a
/// partially silent frame) that had to be zero-filled. The caller drains the
/// frame queue first via [`drain_pending`]; every silent device frame counted
/// here is reported as an underrun frame.
pub fn fill_render_buffer(pending: &mut Vec<u8>, out: &mut [u8], frame_bytes: usize) -> u64 {
    let take = pending.len().min(out.len());
    out[..take].copy_from_slice(&pending[..take]);
    if take < out.len() {
        out[take..].fill(0);
    }
    if take > 0 {
        pending.drain(..take);
    }
    let missing = out.len() - take;
    if frame_bytes == 0 || missing == 0 {
        return 0;
    }
    missing.div_ceil(frame_bytes) as u64
}

pub fn sanitize_property(value: &str) -> String {
    value.replace('"', "").replace('\n', " ")
}

pub fn load_module_args(
    source_name: &str,
    description: &str,
    fifo: &Path,
    channels: i32,
    rate: i32,
) -> Vec<String> {
    vec![
        "load-module".to_string(),
        "module-pipe-source".to_string(),
        format!("source_name={source_name}"),
        format!("channels={channels}"),
        "format=s16le".to_string(),
        format!("rate={rate}"),
        format!("file={}", fifo.display()),
        format!(
            "source_properties=device.description=\"{}\"",
            sanitize_property(description)
        ),
    ]
}

pub fn has_source_name(args: &str, name: &str) -> bool {
    let quoted = format!("source_name=\"{name}\"");
    let unquoted = format!("source_name={name}");
    args.split_whitespace()
        .any(|field| field == unquoted || field == quoted)
}

pub fn parse_module_id(stdout: &str) -> Result<String, String> {
    let id = stdout.trim();
    if id.is_empty() {
        Err("pactl load-module returned an empty module id".to_string())
    } else {
        Ok(id.to_string())
    }
}

#[cfg(unix)]
fn run_pactl(args: &[String], cancel: Option<&Cancel>) -> Result<String, String> {
    let out = proc::run_command("pactl", args, PACTL_TIMEOUT, cancel)
        .map_err(|e| format!("pactl {}: {e}", args.join(" ")))?;
    if !out.success {
        let msg = proc::failure_message(&out);
        return Err(format!("pactl {}: {msg}", args.join(" ")));
    }
    Ok(out.stdout_trimmed())
}

#[cfg(unix)]
fn unload_module(module_id: &str) -> Result<String, String> {
    run_pactl(&["unload-module".to_string(), module_id.to_string()], None)
}

#[cfg(unix)]
fn file_identity(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path)
        .ok()
        .map(|meta| (meta.dev(), meta.ino()))
}

#[cfg(unix)]
fn remove_stale_fifo(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_fifo() {
                return Err(format!(
                    "refusing to replace non-FIFO path {}",
                    path.display()
                ));
            }
            fs::remove_file(path).map_err(|e| format!("remove stale FIFO {}: {e}", path.display()))
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("inspect FIFO path {}: {e}", path.display())),
    }
}

#[cfg(unix)]
fn create_fifo(path: &Path) -> Result<(), String> {
    match sys::mkfifo_path(path, 0o600) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("mkfifo {}: {e}", path.display())),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod FIFO {}: {e}", path.display()))
}

#[cfg(unix)]
fn remove_own_fifo(path: &Path, identity: Option<(u64, u64)>) {
    if identity.is_some() && file_identity(path) == identity {
        let _ = fs::remove_file(path);
    }
}

#[allow(dead_code)]
fn write_frame_to<W: Write>(writer: &mut W, frame: &[u8], stats: &WriterStats, grace: Duration) {
    if frame.is_empty() {
        return;
    }
    let deadline = Instant::now() + grace;
    let mut remaining = frame;
    while !remaining.is_empty() {
        match writer.write(remaining) {
            Ok(0) => {
                stats.write_dropped.fetch_add(1, Ordering::Relaxed);
                return;
            }
            Ok(n) => {
                let n = n.min(remaining.len());
                stats.bytes_written.fetch_add(n as u64, Ordering::Relaxed);
                remaining = &remaining[n..];
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    stats.write_timeouts.fetch_add(1, Ordering::Relaxed);
                    stats.write_dropped.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                thread::sleep(Duration::from_millis(2));
            }
            Err(_) => {
                stats.write_dropped.fetch_add(1, Ordering::Relaxed);
                return;
            }
        }
    }
    stats.frames_written.fetch_add(1, Ordering::Relaxed);
}

#[cfg(unix)]
fn writer_loop(queue: Arc<FrameQueue>, mut file: File, stats: Arc<WriterStats>) {
    while let Some(frame) = queue.pop_wait() {
        if frame.data.is_empty() {
            continue;
        }
        write_frame_to(&mut file, &frame.data, &stats, FIFO_WRITE_GRACE);
    }
    // `file` is dropped here, closing the FIFO read/write descriptor.
}

#[cfg(unix)]
struct SourceState {
    module_id: Option<String>,
    writer: Option<JoinHandle<()>>,
    fifo_identity: Option<(u64, u64)>,
}

#[cfg(unix)]
pub struct PipeWireSource {
    cfg: AudioConfig,
    fifo: PathBuf,
    queue: Arc<FrameQueue>,
    stats: Arc<WriterStats>,
    state: Mutex<SourceState>,
    closed: AtomicBool,
}

#[cfg(unix)]
impl PipeWireSource {
    pub fn new(cfg: &AudioConfig) -> Result<Self, String> {
        if proc::look_path("pactl").is_none() {
            return Err(
                "pactl not found: install PulseAudio utilities or PipeWire's pulse compatibility package"
                    .to_string(),
            );
        }
        let dir = config::runtime_dir();
        config::ensure_private_dir(&dir).map_err(|e| format!("create runtime directory: {e}"))?;
        Ok(Self {
            cfg: cfg.clone(),
            fifo: dir.join(format!("{}.fifo", cfg.source_name)),
            queue: Arc::new(FrameQueue::new(QUEUE_CAPACITY)),
            stats: Arc::new(WriterStats::default()),
            state: Mutex::new(SourceState {
                module_id: None,
                writer: None,
                fifo_identity: None,
            }),
            closed: AtomicBool::new(false),
        })
    }

    pub fn fifo(&self) -> &Path {
        &self.fifo
    }

    pub fn writer_snapshot(&self) -> WriterSnapshot {
        self.stats.snapshot()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, SourceState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn start(&self) -> Result<(), String> {
        let mut state = self.lock();
        if state.writer.is_some() {
            return Ok(());
        }
        self.unload_existing()?;
        remove_stale_fifo(&self.fifo)?;
        create_fifo(&self.fifo)?;
        let identity = file_identity(&self.fifo);

        let args = load_module_args(
            &self.cfg.source_name,
            &self.cfg.description,
            &self.fifo,
            self.cfg.channels,
            self.cfg.rate,
        );
        let stdout = match run_pactl(&args, None) {
            Ok(s) => s,
            Err(e) => {
                remove_own_fifo(&self.fifo, identity);
                return Err(e);
            }
        };
        let module_id = match parse_module_id(&stdout) {
            Ok(id) => id,
            Err(e) => {
                remove_own_fifo(&self.fifo, identity);
                return Err(e);
            }
        };

        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(sys::O_NONBLOCK)
            .open(&self.fifo)
        {
            Ok(f) => f,
            Err(e) => {
                let _ = unload_module(&module_id);
                remove_own_fifo(&self.fifo, identity);
                return Err(format!("open FIFO {}: {e}", self.fifo.display()));
            }
        };
        if self.cfg.pipe_size > 0 {
            // Non-fatal: the default pipe size still works, just with more
            // latency.
            let _ = sys::set_pipe_size(file.as_raw_fd(), self.cfg.pipe_size);
        }
        self.queue.reopen();
        let writer_queue = Arc::clone(&self.queue);
        let writer_stats = Arc::clone(&self.stats);
        let writer = thread::spawn(move || writer_loop(writer_queue, file, writer_stats));
        state.module_id = Some(module_id);
        state.writer = Some(writer);
        state.fifo_identity = identity;
        self.closed.store(false, Ordering::SeqCst);
        Ok(())
    }

    fn unload_existing(&self) -> Result<(), String> {
        let out = run_pactl(
            &[
                "list".to_string(),
                "modules".to_string(),
                "short".to_string(),
            ],
            None,
        )?;
        for line in out.split('\n') {
            let fields: Vec<&str> = line.split('\t').collect();
            if fields.len() < 3 || fields[1] != "module-pipe-source" {
                continue;
            }
            if has_source_name(fields[2], &self.cfg.source_name) {
                unload_module(fields[0].trim())?;
            }
        }
        Ok(())
    }
}

#[cfg(unix)]
impl AudioSink for PipeWireSource {
    fn write(&self, pcm: &[u8]) {
        if self.closed.load(Ordering::SeqCst) || pcm.is_empty() {
            return;
        }
        self.queue.push(pcm.to_vec());
    }

    fn stats(&self) -> SourceStats {
        let qs = self.queue.stats();
        SourceStats {
            written: self.stats.bytes_written.load(Ordering::Relaxed),
            dropped: self.stats.write_dropped.load(Ordering::Relaxed) + qs.dropped,
            readers: 0,
        }
    }

    fn queue_stats(&self) -> QueueStats {
        self.queue.stats()
    }

    fn name(&self) -> &str {
        &self.cfg.source_name
    }

    fn writer_snapshot(&self) -> Option<WriterSnapshot> {
        Some(self.stats.snapshot())
    }

    fn start(&self) -> Result<(), String> {
        PipeWireSource::start(self)
    }

    fn close(&self) -> Result<(), String> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let (module_id, writer, identity) = {
            let mut state = self.lock();
            (
                state.module_id.take(),
                state.writer.take(),
                state.fifo_identity.take(),
            )
        };
        self.queue.shutdown();
        if let Some(handle) = writer {
            let _ = handle.join();
        }
        if let Some(id) = module_id {
            let _ = unload_module(&id);
        }
        remove_own_fifo(&self.fifo, identity);
        Ok(())
    }
}

#[cfg(unix)]
impl Drop for PipeWireSource {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

#[cfg(unix)]
pub fn create_source(cfg: &AudioConfig) -> Result<Arc<dyn AudioSink>, String> {
    Ok(Arc::new(PipeWireSource::new(cfg)?))
}

#[cfg(windows)]
pub fn create_source(cfg: &AudioConfig) -> Result<Arc<dyn AudioSink>, String> {
    Ok(Arc::new(crate::audio_win::WindowsSource::new(cfg)?))
}

#[cfg(unix)]
pub fn available() -> Result<(), String> {
    let out = proc::run_command("pactl", &["info".to_string()], Duration::from_secs(5), None)
        .map_err(|e| format!("pactl info: {e}"))?;
    if !out.success {
        return Err(format!("pactl info: {}", proc::failure_message(&out)));
    }
    if !out.stdout_string().contains("Server Name:") {
        return Err("unexpected pactl info output".to_string());
    }
    Ok(())
}

#[cfg(windows)]
pub fn available() -> Result<(), String> {
    crate::audio_win::available()
}

// ---------------------------------------------------------------------------
// Host audio endpoints. On Unix the daemon
// creates its own PipeWire/PulseAudio source; the list is informational.
// ---------------------------------------------------------------------------

pub const DEFAULT_DEVICE_MATCH: &str = "CABLE Input";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub adapter: String,
    pub state: String,
    pub active: bool,
}

impl Device {
    pub fn display_name(&self) -> String {
        let name = self.name.trim();
        let adapter = self.adapter.trim();
        if adapter.is_empty() || name.to_lowercase().contains(&adapter.to_lowercase()) {
            return name.to_string();
        }
        if name.is_empty() {
            return adapter.to_string();
        }
        format!("{name} ({adapter})")
    }

    pub fn to_j(&self) -> crate::json::J {
        use crate::json::J;
        let mut fields = vec![
            ("id".to_string(), J::str(&self.id)),
            ("name".to_string(), J::str(&self.name)),
        ];
        if !self.adapter.is_empty() {
            fields.push(("adapter".to_string(), J::str(&self.adapter)));
        }
        fields.push(("state".to_string(), J::str(&self.state)));
        fields.push(("active".to_string(), J::Bool(self.active)));
        J::Obj(fields)
    }
}

pub fn parse_pactl_sources(text: &str) -> Vec<Device> {
    let mut devices = Vec::new();
    for line in text.split('\n') {
        let fields: Vec<&str> = line.split('\t').collect();
        if fields.len() < 5 {
            continue;
        }
        let state = fields[4].trim().to_lowercase();
        devices.push(Device {
            id: fields[0].trim().to_string(),
            name: fields[1].trim().to_string(),
            adapter: String::new(),
            active: state == "running",
            state,
        });
    }
    devices
}

#[cfg(unix)]
pub fn list_devices() -> Result<Vec<Device>, String> {
    let args = vec![
        "list".to_string(),
        "short".to_string(),
        "sources".to_string(),
    ];
    let out = proc::run_command("pactl", &args, PACTL_TIMEOUT, None)
        .map_err(|e| format!("pactl {}: {e}", args.join(" ")))?;
    if !out.success {
        return Err(format!(
            "pactl {}: {}",
            args.join(" "),
            proc::failure_message(&out)
        ));
    }
    Ok(parse_pactl_sources(&out.stdout_string()))
}

#[cfg(windows)]
pub fn list_devices() -> Result<Vec<Device>, String> {
    crate::audio_win::list_devices()
}

/// Finds the endpoint whose name contains pattern, ignoring case. Active
/// devices win; an inactive match is returned as a fallback.
pub fn match_device(devices: &[Device], pattern: &str) -> (Device, bool) {
    let mut pattern = pattern.trim().to_string();
    if pattern.is_empty() {
        pattern = DEFAULT_DEVICE_MATCH.to_string();
    }
    let needle = pattern.to_lowercase();
    let mut fallback: Option<Device> = None;
    for d in devices {
        let display = d.display_name().to_lowercase();
        if !display.contains(&needle) && !d.name.to_lowercase().contains(&needle) {
            continue;
        }
        if d.active {
            return (d.clone(), true);
        }
        if fallback.is_none() {
            fallback = Some(d.clone());
        }
    }
    match fallback {
        Some(d) => (d, true),
        None => (Device::default(), false),
    }
}

pub fn device_names(devices: &[Device]) -> String {
    if devices.is_empty() {
        return "none".to_string();
    }
    devices
        .iter()
        .map(Device::display_name)
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn missing_device_error(pattern: &str, devices: &[Device]) -> String {
    let mut pattern = pattern.trim().to_string();
    if pattern.is_empty() {
        pattern = DEFAULT_DEVICE_MATCH.to_string();
    }
    if devices.is_empty() {
        return "no audio playback devices found; install VB-CABLE from https://www.vb-cable.com and reboot the computer".to_string();
    }
    format!(
        "VB-CABLE not found: no playback device matches {pattern:?}; install VB-CABLE from https://www.vb-cable.com and reboot the computer (found: {})",
        device_names(devices)
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    enum Step {
        Write(usize),
        Interrupted,
        WouldBlock,
        Other,
    }

    struct ScriptedWriter {
        steps: VecDeque<Step>,
        written: Vec<u8>,
    }

    impl Write for ScriptedWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            match self.steps.pop_front() {
                Some(Step::Write(n)) => {
                    let n = n.min(buf.len());
                    self.written.extend_from_slice(&buf[..n]);
                    Ok(n)
                }
                Some(Step::Interrupted) => {
                    Err(io::Error::new(io::ErrorKind::Interrupted, "interrupted"))
                }
                Some(Step::WouldBlock) => Err(io::Error::new(io::ErrorKind::WouldBlock, "full")),
                Some(Step::Other) => Err(io::Error::other("broken")),
                None => {
                    self.written.extend_from_slice(buf);
                    Ok(buf.len())
                }
            }
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct AlwaysWouldBlock;

    impl Write for AlwaysWouldBlock {
        fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
            Err(io::Error::new(io::ErrorKind::WouldBlock, "full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn pactl_sources_parse_and_match_rules() {
        let parsed = parse_pactl_sources(
            "0\tsawt-plus\tsawtplus.ts\ts16le 1ch 48000Hz\tsuspended\n1\talsa_output.pci.analog-stereo\tPipeWire\ts32le 2ch 48000Hz\trunning\n2\tMic\tPipeWire\ts16le 1ch 48000Hz\trunning\nshort\n",
        );
        assert_eq!(parsed.len(), 3);
        assert_eq!(parsed[0].id, "0");
        assert_eq!(parsed[0].name, "sawt-plus");
        assert_eq!(parsed[0].state, "suspended");
        assert!(!parsed[0].active);
        assert!(parsed[1].active);
        assert_eq!(parsed[2].name, "Mic");
        let (m, ok) = match_device(&parsed, "sawt-plus");
        assert!(ok && m.id == "0");
        let (m, ok) = match_device(&parsed, "mic");
        assert!(ok && m.id == "2");
        assert!(!match_device(&parsed, "missing").1);
        let empty_pattern = vec![Device {
            id: "1".into(),
            name: "CABLE Input".into(),
            adapter: "VB-Audio".into(),
            state: "active".into(),
            active: true,
        }];
        let (m, ok) = match_device(&empty_pattern, "  ");
        assert!(ok && m.id == "1");
        // Inactive match is returned as fallback, active wins.
        let devices = vec![
            Device {
                id: "a".into(),
                name: "CABLE Input".into(),
                adapter: "VB-Audio Virtual Cable".into(),
                state: "disabled".into(),
                active: false,
            },
            Device {
                id: "b".into(),
                name: "CABLE Input".into(),
                adapter: "VB-Audio Virtual Cable".into(),
                state: "active".into(),
                active: true,
            },
        ];
        let (m, ok) = match_device(&devices, "cable input");
        assert!(ok && m.id == "b");
        let (m, ok) = match_device(&devices[..1], "CABLE Input");
        assert!(ok && !m.active);
        assert_eq!(
            devices[0].display_name(),
            "CABLE Input (VB-Audio Virtual Cable)"
        );
        assert_eq!(
            device_names(&devices[..1]),
            "CABLE Input (VB-Audio Virtual Cable)"
        );
        assert_eq!(device_names(&[]), "none");
        assert!(missing_device_error("", &[]).contains("no audio playback devices"));
        let missing = missing_device_error("", &devices);
        assert!(missing.contains("VB-CABLE not found"));
        assert!(missing.contains("CABLE Input"));
        assert!(missing.contains("https://www.vb-cable.com"));
    }

    #[test]
    fn load_module_args_match_go_shape_without_pipe_size() {
        let args = load_module_args(
            "sawt-plus-rust-test",
            "Sawt+ \"Rust\"\nTest",
            Path::new("/tmp/rt/sawt-plus-rust-test.fifo"),
            1,
            48_000,
        );
        assert_eq!(
            args,
            vec![
                "load-module",
                "module-pipe-source",
                "source_name=sawt-plus-rust-test",
                "channels=1",
                "format=s16le",
                "rate=48000",
                "file=/tmp/rt/sawt-plus-rust-test.fifo",
                "source_properties=device.description=\"Sawt+ Rust Test\"",
            ]
        );
        assert!(!args.iter().any(|a| a.contains("pipe_size")));
    }

    #[test]
    fn source_name_matching_rules() {
        assert!(has_source_name(
            "source_name=sawt-plus other=1",
            "sawt-plus"
        ));
        assert!(has_source_name(
            "source_properties=x source_name=\"sawt-plus\"",
            "sawt-plus"
        ));
        assert!(!has_source_name("source_name=sawt-plus-2", "sawt-plus"));
        assert!(!has_source_name("source_name=sawt-plus", "sawt-plus-2"));
    }

    #[test]
    fn parse_module_id_trims_and_rejects_empty() {
        assert_eq!(parse_module_id(" 536870916\n").unwrap(), "536870916");
        assert!(parse_module_id(" \n\t").is_err());
    }

    #[test]
    fn write_frame_handles_partial_interrupted_and_wouldblock() {
        let frame = vec![7u8; 400];
        let mut writer = ScriptedWriter {
            steps: VecDeque::from([
                Step::Interrupted,
                Step::Write(100),
                Step::WouldBlock,
                Step::Write(50),
                Step::Write(250),
            ]),
            written: Vec::new(),
        };
        let stats = WriterStats::default();
        write_frame_to(&mut writer, &frame, &stats, Duration::from_millis(100));
        let snap = stats.snapshot();
        assert_eq!(snap.frames_written, 1);
        assert_eq!(snap.bytes_written, 400);
        assert_eq!(snap.write_dropped, 0);
        assert_eq!(snap.write_timeouts, 0);
        assert_eq!(writer.written, frame);
    }

    #[test]
    fn write_frame_times_out_and_abandons_remaining_bytes() {
        let frame = vec![0u8; 1920];
        let mut writer = AlwaysWouldBlock;
        let stats = WriterStats::default();
        write_frame_to(&mut writer, &frame, &stats, Duration::from_millis(5));
        let snap = stats.snapshot();
        assert_eq!(snap.frames_written, 0);
        assert_eq!(snap.write_dropped, 1);
        assert_eq!(snap.write_timeouts, 1);
        assert_eq!(snap.bytes_written, 0);
    }

    #[test]
    fn write_frame_counts_other_errors_as_dropped() {
        let mut writer = ScriptedWriter {
            steps: VecDeque::from([Step::Write(10), Step::Other]),
            written: Vec::new(),
        };
        let stats = WriterStats::default();
        write_frame_to(&mut writer, &[1u8; 100], &stats, Duration::from_millis(100));
        let snap = stats.snapshot();
        assert_eq!(snap.frames_written, 0);
        assert_eq!(snap.write_dropped, 1);
        assert_eq!(snap.write_timeouts, 0);
        assert_eq!(snap.bytes_written, 10);
    }

    #[test]
    fn render_buffer_copies_pending_and_counts_zero_filled_frames() {
        // Enough pending data: no silent frames, leftovers stay pending.
        let mut pending = vec![1u8; 12];
        let mut out = vec![9u8; 8];
        assert_eq!(fill_render_buffer(&mut pending, &mut out, 2), 0);
        assert_eq!(out, vec![1u8; 8]);
        assert_eq!(pending, vec![1u8; 4]);

        // Short pending data: tail is zero-filled and silent device frames
        // (2 bytes per mono s16le frame) are counted.
        let mut pending = vec![5u8; 4];
        let mut out = vec![9u8; 12];
        assert_eq!(fill_render_buffer(&mut pending, &mut out, 2), 4);
        assert_eq!(out[..4], [5, 5, 5, 5]);
        assert_eq!(out[4..], [0, 0, 0, 0, 0, 0, 0, 0]);
        assert!(pending.is_empty());

        // Empty pending: every device frame is silent.
        let mut pending = Vec::new();
        let mut out = vec![7u8; 10];
        assert_eq!(fill_render_buffer(&mut pending, &mut out, 2), 5);
        assert!(out.iter().all(|&b| b == 0));

        // Stereo frame size is honoured.
        let mut pending = vec![3u8; 8];
        let mut out = vec![0u8; 16];
        assert_eq!(fill_render_buffer(&mut pending, &mut out, 4), 2);
    }

    #[test]
    fn drain_pending_consumes_queued_frames_and_reports_shortage() {
        let q = FrameQueue::new(QUEUE_CAPACITY);
        q.push(vec![1u8; 6]);
        q.push(vec![2u8; 6]);
        let mut pending = vec![0u8; 2];
        drain_pending(&q, &mut pending, 12);
        assert_eq!(pending.len(), 14);
        assert_eq!(&pending[..2], &[0, 0]);
        assert_eq!(q.stats().depth, 0);
        // Queue is now empty: pending only grows to what was queued.
        let mut pending2 = Vec::new();
        drain_pending(&q, &mut pending2, 8);
        assert!(pending2.is_empty());

        // Combined pump step: two queued 6-byte frames for a 16-byte render
        // buffer leave 4 zero bytes = 2 silent mono device frames.
        let q2 = FrameQueue::new(QUEUE_CAPACITY);
        q2.push(vec![4u8; 6]);
        q2.push(vec![4u8; 6]);
        let mut pending = Vec::new();
        drain_pending(&q2, &mut pending, 16);
        let mut out = vec![0u8; 16];
        let silent = fill_render_buffer(&mut pending, &mut out, 2);
        assert_eq!(silent, 2);
        assert_eq!(out[..12], [4u8; 12]);
        assert_eq!(out[12..], [0u8; 4]);
        assert!(pending.is_empty());
    }

    #[test]
    fn audio_diagnostics_json_omits_empty_error_and_roundtrips() {
        let diag = AudioDiagnostics {
            engine: "wasapi".into(),
            buffer_ms: 60,
            stream_latency_ms: 12.5,
            underrun_frames: 7,
            reopen_count: 2,
            last_error: String::new(),
            device: "CABLE Input (VB-Audio Virtual Cable)".into(),
        };
        let json = diag.to_j().compact();
        assert!(json.starts_with("{\"engine\":\"wasapi\",\"buffer_ms\":60"));
        assert!(!json.contains("last_error"));
        assert!(json.ends_with("\"device\":\"CABLE Input (VB-Audio Virtual Cable)\"}"));
        let parsed = crate::json::parse(&json).unwrap();
        let back = AudioDiagnostics::from_json_value(&parsed).unwrap();
        assert_eq!(back, diag);
        let with_err = AudioDiagnostics {
            last_error: "WASAPI error 0x80070005; reopening".into(),
            ..diag
        };
        let json = with_err.to_j().compact();
        assert!(json.contains("\"last_error\":\"WASAPI error 0x80070005; reopening\""));
        let back = AudioDiagnostics::from_json_value(&crate::json::parse(&json).unwrap()).unwrap();
        assert_eq!(back, with_err);
    }
}
