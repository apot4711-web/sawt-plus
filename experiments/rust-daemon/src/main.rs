mod pipewire;
mod protocol;
mod queue;

use pipewire::{default_fifo_path, PipeWireOptions, PipeWireSource, WriterSnapshot, WriterStats};
use protocol::FrameReader;
use queue::{FrameQueue, QueueStats, QUEUE_CAPACITY};
use std::env;
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const ACTIVE_WINDOW_MS: u64 = 3_000;
const STATUS_READ_TIMEOUT_MS: u64 = 500;
const STATUS_MAX_REQUEST_BYTES: usize = 8 * 1024;

struct Args {
    port: u16,
    source_name: String,
    description: String,
    fifo: PathBuf,
    duration_secs: u64,
    exit_on_eof: bool,
}

fn usage() -> &'static str {
    "usage: sawt-rust-spike [--port 18788] [--source-name sawt-plus-rust-spike] \
     [--description \"Sawt+ Rust Spike\"] [--fifo PATH] [--duration SECS] \
     [--exit-on-eof] [--input stdin]"
}

fn next_value<I: Iterator<Item = String>>(
    iter: &mut I,
    inline: Option<String>,
    flag: &str,
) -> Result<String, String> {
    match inline {
        Some(value) if !value.is_empty() => Ok(value),
        Some(_) => Err(format!("{flag} requires a non-empty value")),
        None => iter
            .next()
            .ok_or_else(|| format!("{flag} requires a value")),
    }
}

fn parse_args<I: IntoIterator<Item = String>>(args: I) -> Result<Args, String> {
    let mut parsed = Args {
        port: 18_788,
        source_name: "sawt-plus-rust-spike".to_string(),
        description: "Sawt+ Rust Spike".to_string(),
        fifo: default_fifo_path(),
        duration_secs: 0,
        exit_on_eof: false,
    };
    let mut iter = args.into_iter();
    while let Some(arg) = iter.next() {
        let (flag, inline) = match arg.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => {
                (flag.to_string(), Some(value.to_string()))
            }
            _ => (arg.clone(), None),
        };
        match flag.as_str() {
            "--port" => {
                let value = next_value(&mut iter, inline, "--port")?;
                let port = value
                    .parse::<u16>()
                    .map_err(|_| format!("invalid --port: {value}"))?;
                if port == 0 {
                    return Err("invalid --port: must be 1..=65535".to_string());
                }
                parsed.port = port;
            }
            "--source-name" => {
                parsed.source_name = next_value(&mut iter, inline, "--source-name")?;
            }
            "--description" => {
                parsed.description = next_value(&mut iter, inline, "--description")?;
            }
            "--fifo" => {
                parsed.fifo = PathBuf::from(next_value(&mut iter, inline, "--fifo")?);
            }
            "--duration" => {
                let value = next_value(&mut iter, inline, "--duration")?;
                parsed.duration_secs = value
                    .parse::<u64>()
                    .map_err(|_| format!("invalid --duration: {value}"))?;
            }
            "--exit-on-eof" => {
                if inline.is_some() {
                    return Err("--exit-on-eof takes no value".to_string());
                }
                parsed.exit_on_eof = true;
            }
            "--input" => {
                let value = next_value(&mut iter, inline, "--input")?;
                if value != "stdin" {
                    return Err(format!("--input supports only 'stdin', got '{value}'"));
                }
            }
            _ => return Err(format!("unknown argument: {arg}\n{}", usage())),
        }
    }
    Ok(parsed)
}

pub struct StatusInput<'a> {
    pub now: Instant,
    pub last_frame_at: Option<Instant>,
    pub source: &'a str,
    pub port: u16,
    pub queue: &'a QueueStats,
    pub frames_received: u64,
    pub writer: WriterSnapshot,
    pub uptime_ms: u64,
    pub startup_ms: u64,
}

fn json_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn age_json(age: Option<u64>) -> String {
    match age {
        Some(age) => age.to_string(),
        None => "null".to_string(),
    }
}

/// Pure one-line JSON status formatter. Ages are computed relative to `now`
/// and clamped to zero; an empty queue renders both ages as `null`.
pub fn format_status_json(input: &StatusInput<'_>) -> String {
    let active = input.last_frame_at.is_some_and(|at| {
        input.now.saturating_duration_since(at) <= Duration::from_millis(ACTIVE_WINDOW_MS)
    });
    let state = if active { "streaming" } else { "idle" };
    let oldest_age = input.queue.oldest_age_ms(input.now);
    let newest_age = input.queue.newest_age_ms(input.now);
    format!(
        concat!(
            "{{\"state\":\"{}\",\"active\":{},\"source\":\"{}\",\"port\":{},",
            "\"queue_depth\":{},\"queue_max_depth\":{},\"queue_capacity\":{},",
            "\"queue_dropped\":{},\"oldest_age_ms\":{},\"newest_age_ms\":{},",
            "\"frames_received\":{},\"frames_written\":{},\"write_dropped\":{},",
            "\"write_timeouts\":{},\"bytes_written\":{},\"uptime_ms\":{},",
            "\"startup_ms\":{}}}"
        ),
        state,
        active,
        json_escape(input.source),
        input.port,
        input.queue.depth,
        input.queue.max_depth,
        input.queue.capacity,
        input.queue.dropped,
        age_json(oldest_age),
        age_json(newest_age),
        input.frames_received,
        input.writer.frames_written,
        input.writer.write_dropped,
        input.writer.write_timeouts,
        input.writer.bytes_written,
        input.uptime_ms,
        input.startup_ms
    )
}

struct RuntimeState {
    start: Instant,
    startup_ms: AtomicU64,
    source: String,
    port: u16,
    queue: Arc<FrameQueue>,
    writer: Arc<WriterStats>,
    frames_received: AtomicU64,
    last_frame_at: Mutex<Option<Instant>>,
}

impl RuntimeState {
    fn record_frame(&self, frame: Vec<u8>) {
        let now = Instant::now();
        self.frames_received.fetch_add(1, Ordering::Relaxed);
        *self.last_frame_at.lock().unwrap_or_else(|e| e.into_inner()) = Some(now);
        self.queue.push_at(frame, now);
    }

    fn status_json(&self, now: Instant) -> String {
        let queue = self.queue.stats();
        let last_frame_at = *self.last_frame_at.lock().unwrap_or_else(|e| e.into_inner());
        let writer = self.writer.snapshot();
        let input = StatusInput {
            now,
            last_frame_at,
            source: &self.source,
            port: self.port,
            queue: &queue,
            frames_received: self.frames_received.load(Ordering::Relaxed),
            writer,
            uptime_ms: now.saturating_duration_since(self.start).as_millis() as u64,
            startup_ms: self.startup_ms.load(Ordering::Relaxed),
        };
        format_status_json(&input)
    }
}

fn handle_client(mut stream: TcpStream, state: &RuntimeState) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(STATUS_READ_TIMEOUT_MS)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(STATUS_READ_TIMEOUT_MS)));
    let mut request = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                request.extend_from_slice(&buf[..n]);
                if request.len() >= STATUS_MAX_REQUEST_BYTES
                    || request.windows(4).any(|w| w == b"\r\n\r\n")
                {
                    break;
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let first_line = request.split(|&b| b == b'\n').next().unwrap_or_default();
    let first_line = String::from_utf8_lossy(first_line);
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");
    let path = target.split('?').next().unwrap_or(target);
    let response = if method == "GET" && path == "/status" {
        let body = state.status_json(Instant::now());
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    } else {
        let body = "not found\n";
        format!(
            "HTTP/1.1 404 Not Found\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        )
    };
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

fn serve_status(listener: TcpListener, state: Arc<RuntimeState>) {
    for stream in listener.incoming() {
        match stream {
            Ok(stream) => handle_client(stream, &state),
            Err(err) => {
                eprintln!("status accept error: {err}");
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn run(start: Instant, args: Args) -> Result<(), String> {
    let queue = Arc::new(FrameQueue::new(QUEUE_CAPACITY));
    let options = PipeWireOptions {
        source_name: args.source_name.clone(),
        description: args.description.clone(),
        fifo: args.fifo.clone(),
    };
    let mut source = PipeWireSource::start(&options, Arc::clone(&queue))?;
    let writer_stats = source.stats();

    let listener = TcpListener::bind(("127.0.0.1", args.port))
        .map_err(|err| format!("bind 127.0.0.1:{}: {err}", args.port))?;
    let state = Arc::new(RuntimeState {
        start,
        startup_ms: AtomicU64::new(0),
        source: args.source_name.clone(),
        port: args.port,
        queue: Arc::clone(&queue),
        writer: writer_stats,
        frames_received: AtomicU64::new(0),
        last_frame_at: Mutex::new(None),
    });

    let accept_state = Arc::clone(&state);
    thread::spawn(move || serve_status(listener, accept_state));

    let (shutdown_tx, shutdown_rx) = mpsc::channel::<()>();
    let _keep_tx = shutdown_tx.clone();
    let reader_state = Arc::clone(&state);
    let exit_on_eof = args.exit_on_eof;
    thread::spawn(move || {
        let stdin = io::stdin();
        let mut reader = FrameReader::new(stdin.lock());
        loop {
            match reader.read_frame() {
                Ok(Some(frame)) => reader_state.record_frame(frame.to_vec()),
                Ok(None) => {
                    if exit_on_eof {
                        let _ = shutdown_tx.send(());
                    }
                    break;
                }
                Err(err) => {
                    eprintln!("stdin frame read error: {err}");
                    if exit_on_eof {
                        let _ = shutdown_tx.send(());
                    }
                    break;
                }
            }
        }
    });

    let startup_ms = start.elapsed().as_millis() as u64;
    state.startup_ms.store(startup_ms, Ordering::Relaxed);
    eprintln!(
        "ready port={} source={} startup_ms={}",
        args.port, state.source, startup_ms
    );

    if args.duration_secs > 0 {
        let deadline = start + Duration::from_secs(args.duration_secs);
        let remaining = deadline.saturating_duration_since(Instant::now());
        if !remaining.is_zero() {
            let _ = shutdown_rx.recv_timeout(remaining);
        }
    } else if args.exit_on_eof {
        let _ = shutdown_rx.recv();
    } else {
        loop {
            thread::park();
        }
    }

    source.stop_writer();
    drop(source);
    Ok(())
}

fn main() {
    let start = Instant::now();
    let args = match parse_args(env::args().skip(1)) {
        Ok(args) => args,
        Err(err) => {
            eprintln!("{err}");
            std::process::exit(2);
        }
    };
    if let Err(err) = run(start, args) {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn writer_snapshot(
        frames_written: u64,
        write_dropped: u64,
        write_timeouts: u64,
        bytes_written: u64,
    ) -> WriterSnapshot {
        WriterSnapshot {
            frames_written,
            write_dropped,
            write_timeouts,
            bytes_written,
        }
    }

    #[test]
    fn status_empty_is_idle_with_null_ages() {
        let base = Instant::now();
        let queue = QueueStats {
            depth: 0,
            max_depth: 0,
            capacity: QUEUE_CAPACITY,
            dropped: 0,
            oldest: None,
            newest: None,
        };
        let input = StatusInput {
            now: base,
            last_frame_at: None,
            source: "sawt-plus-rust-spike",
            port: 18_788,
            queue: &queue,
            frames_received: 0,
            writer: WriterSnapshot::default(),
            uptime_ms: 1_234,
            startup_ms: 15,
        };
        assert_eq!(
            format_status_json(&input),
            concat!(
                "{\"state\":\"idle\",\"active\":false,",
                "\"source\":\"sawt-plus-rust-spike\",\"port\":18788,",
                "\"queue_depth\":0,\"queue_max_depth\":0,\"queue_capacity\":8,",
                "\"queue_dropped\":0,\"oldest_age_ms\":null,\"newest_age_ms\":null,",
                "\"frames_received\":0,\"frames_written\":0,\"write_dropped\":0,",
                "\"write_timeouts\":0,\"bytes_written\":0,",
                "\"uptime_ms\":1234,\"startup_ms\":15}"
            )
        );
    }

    #[test]
    fn status_populated_is_streaming_with_ages() {
        let base = Instant::now();
        let now = base + Duration::from_secs(1);
        let queue = QueueStats {
            depth: 2,
            max_depth: 4,
            capacity: QUEUE_CAPACITY,
            dropped: 3,
            oldest: Some(base + Duration::from_millis(400)),
            newest: Some(base + Duration::from_millis(850)),
        };
        let input = StatusInput {
            now,
            last_frame_at: Some(base + Duration::from_millis(900)),
            source: "sawt-plus-rust-spike",
            port: 18_788,
            queue: &queue,
            frames_received: 10,
            writer: writer_snapshot(5, 2, 1, 9_600),
            uptime_ms: 2_000,
            startup_ms: 25,
        };
        assert_eq!(
            format_status_json(&input),
            concat!(
                "{\"state\":\"streaming\",\"active\":true,",
                "\"source\":\"sawt-plus-rust-spike\",\"port\":18788,",
                "\"queue_depth\":2,\"queue_max_depth\":4,\"queue_capacity\":8,",
                "\"queue_dropped\":3,\"oldest_age_ms\":600,\"newest_age_ms\":150,",
                "\"frames_received\":10,\"frames_written\":5,\"write_dropped\":2,",
                "\"write_timeouts\":1,\"bytes_written\":9600,",
                "\"uptime_ms\":2000,\"startup_ms\":25}"
            )
        );
    }

    #[test]
    fn status_clamps_future_timestamps_and_goes_idle_after_3s() {
        let base = Instant::now();
        let queue = QueueStats {
            depth: 1,
            max_depth: 1,
            capacity: QUEUE_CAPACITY,
            dropped: 0,
            oldest: Some(base + Duration::from_secs(5)),
            newest: Some(base + Duration::from_secs(6)),
        };
        let input = StatusInput {
            now: base,
            last_frame_at: Some(base + Duration::from_secs(1)),
            source: "sawt-plus-rust-spike",
            port: 18_788,
            queue: &queue,
            frames_received: 1,
            writer: WriterSnapshot::default(),
            uptime_ms: 0,
            startup_ms: 0,
        };
        let json = format_status_json(&input);
        assert!(json.contains("\"state\":\"streaming\",\"active\":true"));
        assert!(json.contains("\"oldest_age_ms\":0,\"newest_age_ms\":0"));

        let stale_input = StatusInput {
            now: base + Duration::from_millis(3_001),
            last_frame_at: Some(base),
            source: "sawt-plus-rust-spike",
            port: 18_788,
            queue: &queue,
            frames_received: 1,
            writer: WriterSnapshot::default(),
            uptime_ms: 3_001,
            startup_ms: 0,
        };
        let stale_json = format_status_json(&stale_input);
        assert!(stale_json.contains("\"state\":\"idle\",\"active\":false"));
        assert!(stale_json.contains("\"oldest_age_ms\":0,\"newest_age_ms\":0"));
    }
}
