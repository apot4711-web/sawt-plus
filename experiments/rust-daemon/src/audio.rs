//! Audio output pipeline mirroring `internal/audio/pipe.go`: PipeWire
//! `module-pipe-source` over a FIFO, 8-frame drop-oldest queue, 150 ms write
//! grace with 2 ms retry, non-fatal F_SETPIPE_SZ.

use crate::cancel::Cancel;
use crate::config::{self, AudioConfig};
use crate::proc;
use crate::queue::{FrameQueue, QueueStats, QUEUE_CAPACITY};
use crate::sys;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const FIFO_WRITE_GRACE: Duration = Duration::from_millis(150);
pub const PIPE_SIZE: i32 = 8192;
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

fn run_pactl(args: &[String], cancel: Option<&Cancel>) -> Result<String, String> {
    let out = proc::run_command("pactl", args, PACTL_TIMEOUT, cancel)
        .map_err(|e| format!("pactl {}: {e}", args.join(" ")))?;
    if !out.success {
        let msg = proc::failure_message(&out);
        return Err(format!("pactl {}: {msg}", args.join(" ")));
    }
    Ok(out.stdout_trimmed())
}

fn unload_module(module_id: &str) -> Result<String, String> {
    run_pactl(&["unload-module".to_string(), module_id.to_string()], None)
}

fn file_identity(path: &Path) -> Option<(u64, u64)> {
    fs::symlink_metadata(path)
        .ok()
        .map(|meta| (meta.dev(), meta.ino()))
}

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

fn create_fifo(path: &Path) -> Result<(), String> {
    match sys::mkfifo_path(path, 0o600) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("mkfifo {}: {e}", path.display())),
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("chmod FIFO {}: {e}", path.display()))
}

fn remove_own_fifo(path: &Path, identity: Option<(u64, u64)>) {
    if identity.is_some() && file_identity(path) == identity {
        let _ = fs::remove_file(path);
    }
}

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

fn writer_loop(queue: Arc<FrameQueue>, mut file: File, stats: Arc<WriterStats>) {
    while let Some(frame) = queue.pop_wait() {
        if frame.data.is_empty() {
            continue;
        }
        write_frame_to(&mut file, &frame.data, &stats, FIFO_WRITE_GRACE);
    }
    // `file` is dropped here, closing the FIFO read/write descriptor.
}

struct SourceState {
    module_id: Option<String>,
    writer: Option<JoinHandle<()>>,
    fifo_identity: Option<(u64, u64)>,
}

pub struct PipeWireSource {
    cfg: AudioConfig,
    fifo: PathBuf,
    queue: Arc<FrameQueue>,
    stats: Arc<WriterStats>,
    state: Mutex<SourceState>,
    closed: AtomicBool,
}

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

impl Drop for PipeWireSource {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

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
}
