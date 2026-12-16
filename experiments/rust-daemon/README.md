# Sawt+ Rust daemon — R4 (Linux parity, final)

The Rust crate `sawt-rust` in this directory is a Linux feature-parity
implementation of the Go Sawt+ daemon: zero external crates, offline builds,
system mbedTLS via a small C shim, package `sawt-rust` v2.3.2, binary `sawt`
(`sawt 2.3.2`). R1–R3 implemented transport/audio, CLI/API/autostart/desktop/
browser/doctor/audio, and the embedded Arabic web UI; R4 finalizes golden
parity tests, reproducible release measurements, and this documentation.
Go/Android/Windows sources and the real user daemon/source/phone were not
touched.

## Implemented Linux parity

- **Protocol** (`src/protocol.rs`, `src/json.rs`): exact Go `Message` field
  names/order/`omitempty`; `hello`/`pair`/`ping`/`pong`/`ready`/
  `pair_required`/`paired`/`stats`/`error`; 48 kHz mono s16le 20 ms frames =
  960 samples = 1920 bytes at 50 fps; `FrameReader` clean EOF vs
  `UnexpectedEof` partial frames; ADB `TOKEN <token>\n` line.
- **Transports** (`src/tls.rs`, `src/ws.rs`, `src/adb.rs`, `src/daemon.rs`):
  - **Wi-Fi WSS**: TLS 1.2 minimum + TLS 1.3, leaf DER SHA-256 pinning/TOFU
    and advertised-fingerprint checks, RFC 6455 client with single deadlines,
    upgrade validation, fragmentation/control frames, read limits; pairing,
    reconnect backoff (1/2/4/8/16 s), rediscovery, 2 s ping / 30 s read
    deadline.
  - **USB/ADB**: exact `adb` argv/timeouts, token-line handshake, frame
    streaming, stale-server recovery, forward cleanup, app launch rules,
    hotplug polling and USB preference takeover. Both paths create the
    isolated PipeWire source and clean up only their own FIFO/module.
  - **Discovery** (`src/discovery.rs`): mDNS `_sawtplus._tcp.local.` query and
    DNS parser, `avahi-browse` fallback, active local `/24` probe, ADB merge.
- **Audio** (`src/audio.rs`, `src/queue.rs`, `src/dsp.rs`): real
  `PipeWireSource` (`pactl load-module module-pipe-source`, unique FIFO in
  runtime dir, 8192-byte pipe size non-fatal, 150 ms write grace / 2 ms
  retry, writer accounting), 8-frame (160 ms) drop-oldest queue, oldest/newest
  ages, gain/mute DSP, tone/silence helpers, clean shutdown.
- **Config/lifecycle** (`src/config.rs`, `src/main.rs`, `src/daemon.rs`):
  isolated `XDG_CONFIG_HOME/sawt-plus` (`config.toml`, 0600 `api.token`,
  `daemon.lock`, 0600 rotating `daemon.log` up to 4 MiB + `.1`), runtime dir,
  full TOML schema/normalisation, atomic saves, single-instance `flock`,
  states `idle/discovering/pairing/connecting/streaming/error`, status JSON
  (Go names/timestamps, 3 s active window, queue diagnostics), pairing
  throttle (2 s doubling to 60 s, 5 min lockout after 8 failures), 300-entry
  log ring, SIGINT/SIGTERM shutdown.
- **CLI** (`src/main.rs`): full command set and aliases — `daemon`/`serve`,
  `shutdown`/`quit`, `web`, `discover`/`scan`/`ls`, `pair`, `unpair`/`forget`,
  `connect`/`run`, `disconnect`/`stop`, `status`, `logs`/`log`, `gain`,
  `mute`, `audio`, `doctor`, `autotransport`/`auto-transport`, `autostart`,
  `autolaunch`/`auto-launch`, `adb`, `desktop`, `build`, `install`,
  `version`/`--version`/`-v`, `help`/`--help`/`-h`. Exact help/version text,
  usage lines and exit codes (0/1/2), stopped status human/JSON.
- **HTTP/WebSocket API** (`src/api.rs`, `src/client.rs`): token exchange
  (303 + `HttpOnly; SameSite=Strict` cookie), Bearer/cookie auth, same-origin
  check, JSON content-type rule for mutating requests, 1 MiB body cap,
  `/api/status`, `/api/config`, `/api/saved`, `/api/devices`, `/api/logs`,
  `/api/events` chunked SSE, `/api/stream` binary WebSocket, connect/
  disconnect/pair/unpair/gain/mute/autostart/shutdown, token stripping and no
  token in logs/errors.
- **Web UI** (`src/api.rs` embedding `internal/web/dist`): exact Go
  `index.html` (105,922 B, sha256 `b8a835…9df8`) and `favicon.svg` (947 B,
  sha256 `333bac…9340`), RTL Arabic branding, CSP/security headers, SPA
  fallback, `HEAD` and static routing parity.
- **Autostart** (`src/autostart.rs`): detects exactly one layer in order
  systemd user manager → OpenRC user services only with `pam_openrc` → dinit
  user instance → XDG autostart (unless Hyprland/sway/i3/river) → manual;
  renders exact XDG/systemd/OpenRC/dinit files, single-layer switch/removal,
  outdated/duplicate warnings; opt-in only.
- **Desktop/browser/audio/doctor** (`src/desktop.rs`, `src/browser.rs`,
  `src/main.rs`): two `.desktop` entries with Arabic names/keywords, five
  embedded Go icon PNGs (48/64/128/256/512), ordered `$BROWSER` override with
  quotes/`%s`/colon lists and fallback chain with display errors, Linux audio
  list/device/test, doctor 9-check JSON/GOARCH mapping (config, audio, daemon,
  adb, session, browser, autostart, systemd, runtime).
- Legacy spike files `src/pipewire.rs` and `synthetic_sender.py` are
  preserved byte-identical (uncompiled/not used); live modules are `src/`.

## TLS decision and license facts

- TLS is system **mbedTLS 3.6.8** statically linked through
  `src/mbedtls_shim.c` (compiled by `build.rs` with system `cc`/`ar`); the
  shim owns mbedTLS structs/allocations behind opaque pointers, checks the
  runtime version, and exposes leaf DER SHA-256 pinning.
- Rationale: **zero crates** and fully offline builds; TLS 1.2 + TLS 1.3;
  small footprint; primary-source facts: mbedTLS is dual-licensed
  **Apache-2.0 OR GPL-2.0-or-later**, the **3.6 LTS** branch is maintained
  until **2027-03**
  (<https://github.com/Mbed-TLS/mbedtls/blob/development/BRANCHES.md>), and
  host mbedTLS 3.6.8 libraries total **~1.06 MB** vs OpenSSL **~6.87 MB**
  (license comparison context:
  <https://openssl-library.org/source/license/>; footprint:
  <https://mbed-tls.readthedocs.io/en/latest/kb/how-to/reduce-polarssl-memory-and-storage-footprint/>).
- No system CA validation is used; the daemon pins the phone's leaf
  certificate SHA-256 (TOFU on first connection, then mandatory match) and
  fails closed on advertised-fingerprint mismatch.

## Build and test (offline)

```bash
cd experiments/rust-daemon
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --release --offline
```

Current verification: `cargo fmt --check`, clippy `-D warnings`, and release
build are green; `cargo test --offline` reports **174 passed, 8 ignored**
(120 lib unit tests, 3 binary unit tests, and integration suites
`adb_transport` 1, `api_r2` 10, `cli` 2, `cli_r2` 11, `parity_r4` 9,
`tls_ws` 11, `web_r3` 7; `manual_r1` 3 ignored + `manual_r4` 5 ignored).
`tests/parity_r4.rs` adds explicit golden coverage for protocol JSON/framing,
queue/DSP/status keys/3 s window, CLI help/version/usage/exit codes and full
command/alias set, doctor schema/GOARCH, autostart renders/detection tiers/
PAM/manual lines, desktop/Arabic/icon bytes, browser `$BROWSER`/quotes/
fallback/display errors, and API auth/origin/content-type/cap/static UI/no
token logs.

Manual isolated measurements (release binary, temp XDG config, unique
`sawt-plus-r4-*` PipeWire source/FIFO, isolated ports, active `parecord`
consumer; never touch real `sawt-plus`, port 8787, or the phone):

```bash
cargo test --release --offline --test manual_r1 \
  manual_pipewire_wss_verify_real_source_12s -- --ignored --nocapture
cargo test --release --offline --test manual_r4 \
  -- --ignored --nocapture --test-threads=1
```

## R4 final measurements (release binary)

Same host/protocol as `scripts/perf/README.md`: `/proc/<pid>/status` VmRSS
and `/proc/<pid>/stat` utime+stime / `CLK_TCK` / elapsed × 100, sampled every
1 s; idle 30 s with no stream/consumer; streaming 60 s with real isolated
PipeWire source + active `parecord` consumer. WSS uses the mock TLS phone
sending 440 Hz 1920-byte frames; ADB uses a fake `adb` script + local TCP
stream (both simulated transports, not real device USB/Wi-Fi).

- Release binary: `target/release/sawt` **1,349,336 bytes**, sha256
  `dd09a4ff206a6bb5f1f77eedda8a1ee292af41727a7c35a45e4390082579b928`.
- Idle 30 s (31 RSS samples, 30 CPU samples): RSS mean/min/max
  **4504/4504/4504 kB** (~4.4 MB), CPU mean/min/max **0.00/0.00/0.00 %**,
  state idle, frames 0.
- Streaming 60 s — simulated WSS/TLS phone (61 samples):
  RSS mean/min/max **4975/4968/4976 kB** (~4.9 MB); CPU mean/min/max
  **0.52/0.00/2.00 %**; frames received 2854 (5,479,680 B); queue depth 0,
  max 1, capacity 8, `queue_dropped` 0, `dropped` 0, derived writer drops 0,
  writer timeouts 0; state streaming, transport wifi, no disconnect/error.
  Capture: 5,636,096 B / 2935 frames, 2791 active, 144 silent (64 interior,
  2.2 %, from the Python mock phone running slightly below 50 fps; the same
  ~2 % PipeWire padding was recorded in R1), 438.7 Hz, RMS 0.1377,
  max sample delta 6338 at silence/tone boundaries.
- Streaming 60 s — simulated ADB TCP stream (61 samples):
  RSS mean/min/max **4577/4548/4612 kB** (~4.5 MB); CPU mean/min/max
  **0.35/0.00/2.00 %**; frames received 2932 (5,629,440 B); queue depth 0,
  max 1, capacity 8, `queue_dropped` 0, `dropped` 0, writer drops 0, writer
  timeouts 0; state streaming, transport adb (`adb:SERIAL1`), token line
  `TOKEN manual-token\n`, no disconnect/error. Capture: 5,636,096 B / 2935
  frames, 2853 active, 82 leading silent, **0 interior silent**, 440.0 Hz,
  RMS 0.1394, max sample delta 377.
- Direct writer accounting (in-process release 12 s verify: 542 frames /
  1,040,640 B written, `write_dropped=0`, `write_timeouts=0`; capture 512
  frames, 438.3 Hz, 6 interior silent).
- Startup: 5 fresh spawns to authenticated `/api/status` HTTP 200:
  `[3.07, 2.92, 2.94, 2.84, 2.90] ms`, min/mean/max **2.84/2.93/3.07 ms**.
- Reconnect: simulated ADB disconnect after 50 frames (`adb stream: EOF`),
  daemon reconnected after the 1 s backoff and resumed; 2 identical `TOKEN`
  lines, 102 frames sent across both connections, status returned to
  `streaming` with **100 frames** received after resume; source/FIFO cleaned.
- Budgets: RSS ≤ 8 MB and CPU ≤ 0.83 % met (max mean 4.9 MB / 0.52 %).

### Comparison with Go checkpoints and first Rust spike

Go baseline values are from real-device checkpoints on the same host
(protocol identical: 48 kHz mono s16le 20 ms); Rust R4 values are simulated
phone/transport on the same host. First-spike values were the transport-only
prototype (no full CLI/API/UI/autostart/desktop).

| Metric | Go baseline | First Rust spike | Rust R4 |
|---|---|---|---|
| Idle 30 s CPU / RSS | USB: 0.00 % / ~15.4 MB | 0.00 % / ~2.9 MB | **0.00 % / 4.4 MB** |
| Streaming 60 s CPU / RSS | USB/ADB: 0.83 % / ~15.6 MB; Wi‑Fi: 1.30 % / ~18.6 MB | 0.21 % / 2.58 MB | **ADB (sim): 0.35 % / 4.5 MB; WSS (sim): 0.52 % / 4.9 MB** |
| Binary size | `bin/sawt` 14,875,994 B; release `bin/sawt-linux-amd64` 9,781,408 B | 444,144 B | **1,349,336 B** |
| Startup (isolated, spawn→ready) | ~4.1 / 7.1 / 11.8 ms (min/mean/max) | ~22.9 ms mean (included PipeWire load) | **2.84 / 2.93 / 3.07 ms** (no source load; same condition as Go isolated idle) |
| Drops/timeouts (60 s) | 0 | 0 (synthetic sender) | **0 queue/write drops, 0 timeouts, 0 disconnects** |

## Caveats

- Linux only; there is no Windows implementation or Windows parity claim.
- Real phone tests over Wi‑Fi and USB/ADB remain separate (manager/user
  session); all R4 measurements use simulated WSS and fake ADB transports.
  Real phone Wi‑Fi/USB tests are performed/recorded in the final session
  report, not claimed in README measurements.
- Simulated-phone numbers are not identical to Go real-device baselines;
  compare with the protocol/procedure caveat above.
- The mock Python WSS sender runs slightly below 50 fps, so PipeWire pads
  ~2 % interior silent frames; daemon drops remain zero. The Rust-paced ADB
  stream has zero interior silence.
- The external `/api/status` exposes `queue_dropped` and combined `dropped`
  (`writer_dropped + queue_dropped`), not a separate writer-timeout counter;
  writer timeout 0 is additionally verified by the in-process 12 s writer
  snapshot and uninterrupted capture.
- Autostart is opt-in and off by default; only one layer is enabled at a time.

## Manual startup lines for other init systems

`sawt autostart` deliberately detects/enables only systemd user, OpenRC user
(with `pam_openrc`), dinit user, or XDG autostart. It does **not** detect or
write runit, s6 or SysVinit files. If you use one of those, create the service
yourself (replace `/usr/local/bin/sawt` with the installed binary path):

- **runit** (`~/.config/service/sawt-plus/run`):

  ```sh
  mkdir -p ~/.config/service/sawt-plus
  cat > ~/.config/service/sawt-plus/run <<'EOF'
  #!/bin/sh
  exec /usr/local/bin/sawt daemon
  EOF
  chmod +x ~/.config/service/sawt-plus/run
  ```

  Supervise with `runsv ~/.config/service/sawt-plus` or link it into your
  runsvdir service directory.

- **s6** (`~/.config/s6/sawt-plus/run`):

  ```sh
  mkdir -p ~/.config/s6/sawt-plus
  cat > ~/.config/s6/sawt-plus/run <<'EOF'
  #!/bin/sh
  exec /usr/local/bin/sawt daemon
  EOF
  chmod +x ~/.config/s6/sawt-plus/run
  ```

  Run `s6-svscan ~/.config/s6` (or place `sawt-plus` in your existing scan
  directory); an empty `down` file keeps it stopped until `s6-svc -u`.

- **SysVinit** (system-wide, root-owned manual init script; `sawt` never
  installs or touches `/etc/init.d`):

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

  Register with your distribution's SysV update tool (e.g.
  `sudo update-rc.d sawt-plus defaults`) and control with
  `/etc/init.d/sawt-plus start|stop|status`.
