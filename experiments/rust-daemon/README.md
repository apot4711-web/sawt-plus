# Sawt+ Rust daemon — R2 (Linux)

R1 replaced the stdin/status spike with the real Rust daemon foundation:
feature parity with the Go daemon's transport and audio core on Linux. R2 adds
full CLI parity (`daemon`, `shutdown`, `web`, `discover`, `pair`, `unpair`,
`connect`, `disconnect`, `status`, `logs`, `gain`, `mute`, `audio`, `doctor`,
`autotransport`, `autostart`, `autolaunch`, `adb`, `desktop`, `build`,
`install`, `version`, `help` and aliases), the local HTTP/WebSocket API used
by the CLI/browser (`src/api.rs`, `src/client.rs`), the browser opener chain
(`src/browser.rs`), per-user autostart (`src/autostart.rs`), desktop shortcuts
(`src/desktop.rs`, embedding the five Go icon PNGs at compile time), Android
device/tone audio tooling and doctor checks. The real browser UI is embedded
in R3; in R2 `/` serves a minimal placeholder page and unknown paths 404.
The CLI stays terminal-first with no TUI.

- Zero external crates; offline builds.
- TLS 1.2 + 1.3 through system **mbedTLS 3.6.8** via a small C shim
  (`src/mbedtls_shim.c`, compiled by `build.rs` with system `cc`/`ar` and
  statically linked; `build.rs` links `mbedtls`, `mbedx509`, `mbedcrypto`; no
  crate downloads). The shim owns all mbedTLS structs/allocations and exposes
  opaque pointers, leaf DER SHA-256 hashing via real headers, and a runtime
  version check.
- Legacy spike files `src/pipewire.rs` and `synthetic_sender.py` are
  preserved byte-identical (uncompiled/not used); the live modules are
  `src/audio.rs` and the tests under `tests/`.
- Package `sawt-rust` v2.3.2, binary `sawt` (`sawt 2.3.2`).
- Linux only in R1; Go/Android/Windows sources are untouched.

## R1 parity implemented

- **Config/paths** (`src/config.rs`): `$XDG_CONFIG_HOME/sawt-plus` (else
  `~/.config/sawt-plus`, else `.sawt`), `config.toml`, `api.token`,
  `daemon.lock`, `daemon.log`, runtime dir `$XDG_RUNTIME_DIR/sawt-plus` (else
  `/tmp/sawt-plus-<uid>`). Hand-written TOML reader/writer for the full
  schema (`[audio]`, `[daemon]`, `[ui]`, `[[devices]]`) with Go
  `Normalize` rules, atomic 0600 save and 0700 directory. API token: 32
  random bytes, 43-char URL-safe base64 without padding, 0600 file with
  newline, validation/chmod/retry/regenerate. Single-instance `flock`
  (`LOCK_EX|LOCK_NB`) with PID written to `daemon.lock` and exact
  `another sawt daemon is already running` error. Device
  find/upsert/remove, `normalize_address`, `parse_gain`.
- **Protocol** (`src/protocol.rs`, `src/json.rs`): exact Go `Message` fields
  and JSON tags/`omitempty`, robust JSON parser (escaped/unicode strings,
  surrogate pairs, numbers, bools, nested ignored) and serializer;
  `hello`/`pair`/`ping`/`pong`, fixed 1920-byte 48 kHz mono s16le 20 ms
  frames, ADB `TOKEN` line formatting and `FrameReader`.
- **Audio** (`src/audio.rs`, `src/queue.rs`, `src/dsp.rs`): abstract
  `AudioSink` with the real `PipeWireSource`: FIFO
  `<runtime_dir>/<source_name>.fifo`, stale-FIFO check, `mkfifo` 0600,
  unload matching `module-pipe-source`, exact `pactl load-module` arguments
  and sanitized description, `F_SETPIPE_SZ` 8192 non-fatal, 8-frame
  drop-oldest queue, 150 ms write grace / 2 ms retry, writer accounting,
  `ApplyGain`/mute/RMS/tone helpers and shutdown that unloads only its own
  module/FIFO.
- **TLS / WebSocket** (`src/tls.rs`, `src/ws.rs`, `src/crypto.rs`): mbedTLS
  FFI wrapper with TLS 1.2 minimum and TLS 1.3 enabled, no system CA
  validation, SHA-256 pinning of the leaf DER cert (TOFU when the expected
  pin is empty), constant-time compare, exact mismatch/advertised errors,
  `valid_fingerprint`; RFC 6455 client with HTTP Upgrade 101 +
  `Sec-WebSocket-Accept` check, 64 KiB handshake limit, 4× frame read limit
  capped at 256 KiB (7680 B after `ready`), masked client frames, unmasked
  server frames (masked accepted), fragmentation, ping/pong/close control
  frames, non-blocking polled I/O with WANT_READ/WANT_WRITE so the 2 s JSON
  ping timer and 30 s read deadline run in the single stream loop.
- **Pairing / daemon** (`src/daemon.rs`): states
  `idle/discovering/pairing/connecting/streaming/error`, full Go `Status`
  JSON names and RFC3339Nano local timestamps with numeric offset (UTC/zero
  offset as `Z`, Go zero-time preserved for unset frames), 3 s active window, queue
  diagnostics, `StartStream`/`ResolveDevice`/`Disconnect`/`DisconnectUser`/
  `Pair`/`Unpair`/`UpdateConfig`/`StartAutoConnect`, WSS hello/ready TOFU
  pinning, pairing mDNS hint + rejection throttle (2 s doubling to 60 s,
  5 min lockout after 8 failures, `retry_after`, per normalized address),
  Wi-Fi reconnect backoff 1/2/4/8/16 s, rediscovery at failures ≥3 and every
  10th with saved-ID/name match, ADB skip, non-empty-pin requirement and
  TLS identity check before adoption, hotplug polling, USB preference
  takeover, event bus/feed channels (non-blocking), 300-entry memory log,
  daemon log rotation (>4 MiB to `.1`, 0600) and line format
  `YYYY-MM-DD HH:MM:SS LEVEL message`.
- **Discovery** (`src/discovery.rs`): mDNS `_sawtplus._tcp.local.` UDP
  multicast query + DNS packet parser (PTR/SRV/TXT/A/AAAA with compression),
  `avahi-browse -rtp` fallback (2 s timeout, exact parse/merge rules),
  active local /24 scan (up to 4 private IPv4 interfaces, hosts 1..254,
  128 workers, 250 ms connect + 600 ms I/O deadline, HTTP/1.1 101 probe),
  merge/dedupe precedence, ADB device merge, Go no-device mDNS error text.
- **ADB** (`src/adb.rs`): exact `adb` argv shapes and timeouts
  (`devices -l 10s`, `wait-for-device 120s`, `dumpsys`/`pm grant`,
  `pidof`, `am start`, `forward tcp:0 localabstract:sawt-plus`,
  `forward --remove`, `connect` 30s, `disconnect` 15s, `pair` 60s,
  `mdns services` 10s, `install` 2m), stale-server recovery once per 2 min
  when a USB ADB interface is present, and the daemon ADB loop/hotplug rules
  including the single-ambiguous-token rule and `TOKEN <token>\n`.
- **CLI (`src/main.rs`)**: `sawt daemon` acquires the lock, loads config,
  opens/rotates `daemon.log`, initializes `api.token`, handles
  SIGINT/SIGTERM gracefully, logs `sawt 2.3.2 started`, calls
  `StartAutoConnect` and stays running until signalled.

## Manual startup lines (documentation only)

`sawt autostart` deliberately detects/enables only the systemd user manager,
OpenRC user services (with `pam_openrc`), a dinit user instance, or XDG
autostart (one layer at a time). It does **not** detect or write runit, s6 or
SysVinit files. If you use one of those, create the service yourself; these
are ready-to-adapt manual definitions (replace `/usr/local/bin/sawt` with the
installed binary path):

- **runit** (per-user service directory; adapt the service path to your runsv
  tree, e.g. `~/.config/service/sawt-plus/run`):

  ```sh
  mkdir -p ~/.config/service/sawt-plus
  cat > ~/.config/service/sawt-plus/run <<'EOF'
  #!/bin/sh
  exec /usr/local/bin/sawt daemon
  EOF
  chmod +x ~/.config/service/sawt-plus/run
  ```

  Then supervise it with `runsv ~/.config/service/sawt-plus` (or link it into
  your existing runsvdir service directory).

- **s6** (s6-supervise longrun; adapt the service directory to your s6 scan
  tree):

  ```sh
  mkdir -p ~/.config/s6/sawt-plus
  cat > ~/.config/s6/sawt-plus/run <<'EOF'
  #!/bin/sh
  exec /usr/local/bin/sawt daemon
  EOF
  chmod +x ~/.config/s6/sawt-plus/run
  ```

  Run `s6-svscan ~/.config/s6` (or place `sawt-plus` in your existing scan
  directory); the empty `down` file can be used to keep it stopped until
  `s6-svc -u`.

- **SysVinit** (system-wide, root-owned init script — this is manual and not
  installed by `sawt` or the Android/desktop tools):

  ```sh
  sudo tee /etc/init.d/sawt-plus >/dev/null <<'EOF'
  #!/bin/sh
  ### BEGIN INIT INFO
  # Provides:          sawt-plus
  # Required-Start:    $local_fs $network
  # Required-Stop:     $local_fs $network
  # Default-Start:     2 3 4 5
  # Default-Stop:      0 1 6
  # Short-Description: Sawt+ audio daemon
  ### END INIT INFO
  DAEMON=/usr/local/bin/sawt
  case "$1" in
    start) "$DAEMON" daemon >/dev/null 2>&1 & ;;
    stop) "$DAEMON" shutdown ;;
    status) "$DAEMON" status ;;
    *) echo "usage: $0 {start|stop|status}" >&2; exit 2 ;;
  esac
  EOF
  sudo chmod 755 /etc/init.d/sawt-plus
  ```

  Register it with your distribution's SysV update tool (e.g.
  `sudo update-rc.d sawt-plus defaults`) and start/stop it with
  `/etc/init.d/sawt-plus start|stop|status`. `sawt autostart` does not touch
  `/etc/init.d` or any system service.

## Build and test

```bash
cd experiments/rust-daemon
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --release --offline
```

Unit tests cover config/TOML/token/lock, JSON/protocol, queue/DSP, ADB
helpers, discovery parsers/probe, daemon state/status/log/throttle/rediscover.
Integration tests (`tests/tls_ws.rs`, `tests/adb_transport.rs`, `tests/cli.rs`)
use a stdlib-only Python TLS WebSocket mock phone (`tests/mock_phone.py`),
openssl for certificate generation/fingerprint comparison, a fake `adb`
script and a local TCP stream server, and isolated temp config/ports.

## Manual isolated real-PipeWire checks

Ignored tests in `tests/manual_r1.rs` (never touch the Go daemon's source
`sawt-plus`, config, port 8787, or the phone):

```bash
cargo test --release --offline --test manual_r1 \
  manual_pipewire_wss_verify_real_source_12s -- --ignored --nocapture
cargo test --release --offline --test manual_r1 \
  manual_pipewire_binary_60s_rss_cpu -- --ignored --nocapture
cargo test --release --offline --test manual_r1 \
  manual_idle_binary_30s_rss_cpu -- --ignored --nocapture
```

They use a temp `XDG_CONFIG_HOME`, a unique
`sawt-plus-rust-test-<pid>` PipeWire source/FIFO, a pinned mock-phone WSS
stream of 440 Hz frames, and `parecord` as an active consumer. The daemon
binary runs with a sanitized `PATH` containing only `pactl` so it cannot
invoke the real `adb`/phone. Shutdown unloads only the unique module and
removes only the unique FIFO. Frames/RSS/CPU are reported by the ignored
tests via `--nocapture`.
