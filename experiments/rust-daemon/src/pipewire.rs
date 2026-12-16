use crate::protocol::{CHANNELS, SAMPLE_RATE};
use crate::queue::FrameQueue;
use std::env;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::raw::c_int;
use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const O_NONBLOCK: i32 = 0o4000;
const F_SETPIPE_SZ: c_int = 1031;
const PIPE_SIZE: c_int = 8192;
const FIFO_WRITE_GRACE: Duration = Duration::from_millis(150);

unsafe extern "C" {
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn getuid() -> u32;
}

#[derive(Debug, Clone)]
pub struct PipeWireOptions {
    pub source_name: String,
    pub description: String,
    pub fifo: PathBuf,
}

#[derive(Default)]
pub struct WriterStats {
    pub frames_written: AtomicU64,
    pub write_dropped: AtomicU64,
    pub write_timeouts: AtomicU64,
    pub bytes_written: AtomicU64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriterSnapshot {
    pub frames_written: u64,
    pub write_dropped: u64,
    pub write_timeouts: u64,
    pub bytes_written: u64,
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

/// Default FIFO path: under `$XDG_RUNTIME_DIR` when set, otherwise a distinct
/// per-uid path in `/tmp`.
pub fn default_fifo_path() -> PathBuf {
    let xdg = env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty());
    let uid = unsafe { getuid() };
    default_fifo_path_from(xdg.as_deref(), uid)
}

fn default_fifo_path_from(xdg: Option<&OsStr>, uid: u32) -> PathBuf {
    match xdg {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("sawt-plus-rust-spike.fifo"),
        _ => PathBuf::from(format!("/tmp/sawt-plus-rust-spike-{uid}.fifo")),
    }
}

fn sanitize_property(value: &str) -> String {
    value.replace('"', "").replace('\n', " ")
}

fn load_module_args(source_name: &str, description: &str, fifo: &Path) -> Vec<String> {
    vec![
        "load-module".to_string(),
        "module-pipe-source".to_string(),
        format!("source_name={source_name}"),
        format!("channels={CHANNELS}"),
        "format=s16le".to_string(),
        format!("rate={SAMPLE_RATE}"),
        format!("file={}", fifo.display()),
        format!(
            "source_properties=device.description=\"{}\"",
            sanitize_property(description)
        ),
    ]
}

fn parse_module_id(stdout: &str) -> Result<String, String> {
    let id = stdout.trim();
    if id.is_empty() {
        Err("pactl load-module returned an empty module id".to_string())
    } else {
        Ok(id.to_string())
    }
}

fn run_pactl(args: &[&str]) -> Result<String, String> {
    let output = Command::new("pactl")
        .args(args)
        .output()
        .map_err(|err| format!("pactl {}: {err}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let message = if !stderr.trim().is_empty() {
            stderr.trim().to_string()
        } else if !stdout.trim().is_empty() {
            stdout.trim().to_string()
        } else {
            output.status.to_string()
        };
        return Err(format!("pactl {}: {message}", args.join(" ")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn unload_module(module_id: &str) -> Result<String, String> {
    run_pactl(&["unload-module", module_id])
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
            fs::remove_file(path)
                .map_err(|err| format!("remove stale FIFO {}: {err}", path.display()))
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(format!("inspect FIFO path {}: {err}", path.display())),
    }
}

fn create_fifo(path: &Path) -> Result<(), String> {
    let output = Command::new("mkfifo")
        .arg("-m")
        .arg("0600")
        .arg(path)
        .output()
        .map_err(|err| format!("run mkfifo: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = if stderr.trim().is_empty() {
            output.status.to_string()
        } else {
            stderr.trim().to_string()
        };
        return Err(format!("mkfifo {}: {message}", path.display()));
    }
    if let Err(err) = fs::set_permissions(path, fs::Permissions::from_mode(0o600)) {
        let _ = fs::remove_file(path);
        return Err(format!("chmod FIFO {}: {err}", path.display()));
    }
    Ok(())
}

fn remove_own_fifo(path: &Path, identity: Option<(u64, u64)>) {
    if identity.is_some() && file_identity(path) == identity {
        let _ = fs::remove_file(path);
    }
}

fn set_pipe_size(file: &File) {
    let fd = file.as_raw_fd();
    // Non-fatal: PipeWire still works with the default pipe size, just with
    // more latency.
    unsafe {
        let _ = fcntl(fd, F_SETPIPE_SZ, PIPE_SIZE);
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
}

pub struct PipeWireSource {
    fifo: PathBuf,
    fifo_identity: Option<(u64, u64)>,
    module_id: Option<String>,
    created_fifo: bool,
    queue: Arc<FrameQueue>,
    stats: Arc<WriterStats>,
    writer: Option<JoinHandle<()>>,
}

impl PipeWireSource {
    pub fn start(options: &PipeWireOptions, queue: Arc<FrameQueue>) -> Result<Self, String> {
        let fifo = &options.fifo;
        remove_stale_fifo(fifo)?;
        create_fifo(fifo)?;
        let identity = file_identity(fifo);

        let args_owned = load_module_args(&options.source_name, &options.description, fifo);
        let args: Vec<&str> = args_owned.iter().map(String::as_str).collect();
        let stdout = match run_pactl(&args) {
            Ok(stdout) => stdout,
            Err(err) => {
                remove_own_fifo(fifo, identity);
                return Err(err);
            }
        };
        let module_id = match parse_module_id(&stdout) {
            Ok(id) => id,
            Err(err) => {
                remove_own_fifo(fifo, identity);
                return Err(err);
            }
        };

        let file = match OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(O_NONBLOCK)
            .open(fifo)
        {
            Ok(file) => file,
            Err(err) => {
                let _ = unload_module(&module_id);
                remove_own_fifo(fifo, identity);
                return Err(format!("open FIFO {}: {err}", fifo.display()));
            }
        };
        set_pipe_size(&file);

        let stats = Arc::new(WriterStats::default());
        let writer_stats = Arc::clone(&stats);
        let writer_queue = Arc::clone(&queue);
        let writer = thread::spawn(move || writer_loop(writer_queue, file, writer_stats));

        Ok(Self {
            fifo: fifo.clone(),
            fifo_identity: identity,
            module_id: Some(module_id),
            created_fifo: true,
            queue,
            stats,
            writer: Some(writer),
        })
    }

    #[allow(dead_code)]
    pub fn fifo(&self) -> &Path {
        &self.fifo
    }

    pub fn stats(&self) -> Arc<WriterStats> {
        Arc::clone(&self.stats)
    }

    pub fn stop_writer(&mut self) {
        self.queue.shutdown();
        if let Some(handle) = self.writer.take() {
            let _ = handle.join();
        }
    }

    pub fn close(&mut self) {
        self.stop_writer();
        if let Some(module_id) = self.module_id.take() {
            let _ = unload_module(&module_id);
        }
        if self.created_fifo {
            remove_own_fifo(&self.fifo, self.fifo_identity);
            self.created_fifo = false;
        }
    }
}

impl Drop for PipeWireSource {
    fn drop(&mut self) {
        self.close();
    }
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
    fn default_fifo_path_uses_xdg_or_uid() {
        assert_eq!(
            default_fifo_path_from(Some(OsStr::new("/run/user/1000")), 1000),
            PathBuf::from("/run/user/1000/sawt-plus-rust-spike.fifo")
        );
        assert_eq!(
            default_fifo_path_from(Some(OsStr::new("")), 1000),
            PathBuf::from("/tmp/sawt-plus-rust-spike-1000.fifo")
        );
        assert_eq!(
            default_fifo_path_from(None, 1000),
            PathBuf::from("/tmp/sawt-plus-rust-spike-1000.fifo")
        );
    }

    #[test]
    fn load_module_args_match_go_shape_without_pipe_size() {
        let args = load_module_args(
            "sawt-plus-rust-spike",
            "Sawt+ \"Rust\"\nSpike",
            Path::new("/tmp/sawt-plus-rust-spike-1000.fifo"),
        );
        assert_eq!(
            args,
            vec![
                "load-module",
                "module-pipe-source",
                "source_name=sawt-plus-rust-spike",
                "channels=1",
                "format=s16le",
                "rate=48000",
                "file=/tmp/sawt-plus-rust-spike-1000.fifo",
                "source_properties=device.description=\"Sawt+ Rust Spike\"",
            ]
        );
        assert!(!args.iter().any(|a| a.contains("pipe_size")));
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
