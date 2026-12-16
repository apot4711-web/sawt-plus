# Sawt+ Rust daemon spike (Linux only)

Experimental, Linux-only, zero-dependency Rust daemon that receives raw fixed
PCM frames on stdin and writes them to a dedicated PipeWire source through a
FIFO, mirroring the output path of the Go daemon (`internal/audio/pipe.go`).
It deliberately does **not** implement the web UI, doctor, autostart,
installer, TLS, Wi-Fi pairing, Android/ADB transport, or Windows audio.

## Design

- **Protocol (`src/protocol.rs`)**: 48 kHz mono s16le, 20 ms = 960 samples =
  1920 bytes, 50 fps. `FrameReader` reads exact 1920-byte frames from a raw
  byte stream (like Go's `io.ReadFull` over ADB): clean EOF between frames is
  `Ok(None)`, a partial frame is `UnexpectedEof`. `adb_auth_line` only formats
  the ADB `TOKEN <token>\n` / empty line; no token is logged.
- **Queue (`src/queue.rs`)**: bounded `Mutex + Condvar` FIFO of 8 frames
  (160 ms). When full, pushes drop the **oldest** frame and increment
  `queue_dropped`; `max_depth` persists. Stats snapshot exposes depth,
  max depth, capacity, drops, and oldest/newest enqueue `Instant`s; ages are
  computed from a caller-supplied `now` and clamped to zero.
- **PipeWire output (`src/pipewire.rs`)**:
  - FIFO: `$XDG_RUNTIME_DIR/sawt-plus-rust-spike.fifo` when set, otherwise
    `/tmp/sawt-plus-rust-spike-<uid>.fifo`; override with `--fifo`.
  - Creates FIFO mode `0600` with `mkfifo -m 0600`, after removing only a
    stale FIFO at that exact path (never replacing a non-FIFO path).
  - Loads `module-pipe-source` with `source_name`, `channels=1`,
    `format=s16le`, `rate=48000`, `file=<fifo>`, and
    `source_properties=device.description="<description>"`. It does **not**
    pass `pipe_size` (PipeWire's module rejects it; matches Go).
  - Opens the FIFO `O_RDWR | O_NONBLOCK` and sets `F_SETPIPE_SZ` to 8192
    bytes (non-fatal if refused).
  - Writer thread pops with the condvar, loops partial writes, retries
    `Interrupted`, and retries `WouldBlock` every 2 ms up to a 150 ms per-frame
    deadline, then increments `write_dropped` + `write_timeouts` and abandons
    the remainder. Other write errors increment `write_dropped`. Counts
    `frames_written`, `bytes_written`, and both drop counters.
  - Shutdown unloads **only its own** module ID and removes **only its own**
    FIFO (verified by device/inode identity). It never scans for or unloads
    other PipeWire sources.
- **Daemon/status (`src/main.rs`)**: manual argument parsing. Loads PipeWire,
  binds HTTP status on `127.0.0.1:<port>`, starts the accept thread and the
  stdin `FrameReader` thread, prints one stderr line
  `ready port=<port> source=<name> startup_ms=<ms>`, then waits for
  `--duration` or `--exit-on-eof`. Status endpoint `GET /status` returns one
  line of JSON (`404` for other paths; no token/config access). `state` and
  `active` reflect whether a frame arrived in the last 3 seconds.
- **Synthetic sender (`synthetic_sender.py`)**: Python 3 stdlib-only; writes
  fixed 1920-byte frames containing a 440 Hz sine (default amplitude 8192),
  continuous phase, 960 int16 little-endian samples, paced at 50 fps, flushed
  every frame, clean on `BrokenPipe`. Options: `--seconds N` (0 = forever),
  `--start-delay-ms N`, `--amplitude A`.

## Zero-crate rationale and memory impact

There are no external crates: `Cargo.toml` has an empty `[dependencies]` and
`Cargo.lock` contains only this package. The spike uses only Rust `std`, a
tiny `unsafe extern "C"` declaration for `fcntl`/`getuid`, and the host
`pactl`/`mkfifo` commands. This avoids pulling in async runtimes, HTTP
frameworks, or TLS/crypto crates and makes offline release builds trivial.

Measured release binary: **444,144 bytes** (stripped, LTO, `panic = "abort"`).
The bounded queue holds at most 8 × 1920 = 15,360 bytes of PCM payload plus
`Vec` overhead; runtime state is a few atomics/mutexes and OS-managed thread
stacks (stdin reader, status accept, PipeWire writer).

## Phone-testing limitation (not tested with a phone)

**No phone testing was performed in this run, and none is claimed.** The
current phone's ADB server is single-client and is occupied by the running Go
daemon; the Wi-Fi listener is not active under the current ADB transport, and
TLS certificate pinning would require heavyweight crypto crates that this
zero-crate spike intentionally omits. No app changes were made and no user
phone test was allowed. `synthetic_sender.py` emits the **exact frame shape
only**; it is not a phone transport or a real microphone test.

## Run and measure

All examples are isolated from the Go daemon: default status port `18788`
(Go uses `8787`), PipeWire source `sawt-plus-rust-spike` (Go uses
`sawt-plus`), and a separate FIFO path. Override all three with `--port`,
`--source-name`, and `--fifo` if needed.

```bash
cd experiments/rust-daemon
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo build --release --offline
```

Idle measurement (stdin is `/dev/null`; EOF without `--exit-on-eof` stays idle
until duration):

```bash
./target/release/sawt-rust-spike --port 18788 --duration 3 </dev/null &
curl -s http://127.0.0.1:18788/status
wait
```

Streaming measurement with synthetic frames (use an active PipeWire consumer
such as `parecord --device=sawt-plus-rust-spike` if measuring throughput;
without a consumer the FIFO backpressures and the writer times out/drops after
150 ms per frame, matching Go):

```bash
python3 synthetic_sender.py --seconds 10 \
  | ./target/release/sawt-rust-spike --port 18788 --duration 12 &
curl -s http://127.0.0.1:18788/status
wait
```

Check that the spike cleaned up and the Go service is untouched:

```bash
pactl list short sources | grep -E 'sawt-plus(-rust-spike)?\b'
pactl list short modules | grep module-pipe-source
ls -l "${XDG_RUNTIME_DIR:-/tmp}/sawt-plus-rust-spike.fifo" 2>/dev/null || true
ss -ltnp | grep -E ':(8787|18788)\b' || true
```

Normal shutdown is via `--duration` or `--exit-on-eof`; it unloads only this
spike's module and removes only its FIFO. If the process is killed externally
and cleanup is needed, target only the spike module/source and FIFO:

```bash
pactl list short modules \
  | awk '$2=="module-pipe-source" && $3=="source_name=sawt-plus-rust-spike" {print $1}' \
  | xargs -r -n1 pactl unload-module
if [ -n "${XDG_RUNTIME_DIR:-}" ]; then
  rm -f "$XDG_RUNTIME_DIR/sawt-plus-rust-spike.fifo"
else
  rm -f "/tmp/sawt-plus-rust-spike-$(id -u).fifo"
fi
```

Never unload the Go daemon's `module-pipe-source` (`source_name=sawt-plus`) or
remove its FIFO/module; the Rust spike never does so itself.

## Status JSON fields

`state`, `active`, `source`, `port`, `queue_depth`, `queue_max_depth`,
`queue_capacity`, `queue_dropped`, `oldest_age_ms` (`null` when empty),
`newest_age_ms` (`null` when empty), `frames_received`, `frames_written`,
`write_dropped`, `write_timeouts`, `bytes_written`, `uptime_ms`,
`startup_ms`.
