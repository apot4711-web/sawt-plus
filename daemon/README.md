# Sawt+ Rust daemon — Linux and Windows implementation + static x86_64 builds

The Rust crate `sawt-rust` in this directory is the Sawt+ daemon for Linux
x86_64 and Windows x86_64 (CLI, daemon, HTTP/WebSocket API, web UI, discovery,
audio/PipeWire on Linux or WASAPI+VB-CABLE on Windows, ADB transport,
autostart and desktop/Start-menu integration): zero external crates, offline
builds, mbedTLS via a small C shim (dynamic system library for glibc dev
builds or a static mbedTLS 3.6.8 for the self-contained Linux musl x86_64
build and the Windows x86_64 mingw cross-build), package `sawt-rust` v3.0.0,
binary `sawt` (`sawt 3.0.0`) plus `sawt-launch.exe` on Windows. The golden
parity tests and measurements cover the transport/audio core, CLI/API/
autostart/desktop/browser/doctor, the embedded Arabic web UI, and the static
x86_64 musl binary/tarball with one `.desktop` entry with actions and
single-instance lock checks, `/api/host` + doctor requirements/phone states,
the ADB invocation audit/fix, and Windows requirement/setup helper parsing.
Linux x86_64 is tested/supported; **Windows x86_64 is included in this
release candidate and awaits owner validation on real Windows/a VM before
release** (Linux tests and a partial Wine smoke test only so far).

## Implemented features

- **Protocol** (`src/protocol.rs`, `src/json.rs`): exact Go `Message` field
  names/order/`omitempty`; `hello`/`pair`/`ping`/`pong`/`ready`/
  `pair_required`/`paired`/`stats`/`error`; 48 kHz mono s16le 20 ms frames =
  960 samples = 1920 bytes at 50 fps; `FrameReader` clean EOF vs
  `UnexpectedEof` partial frames; ADB `TOKEN <token>\n` line.
- **Transports** (`src/tls.rs`, `src/ws.rs`, `src/adb.rs`, `src/daemon.rs`):
  - **Wi-Fi WSS**: TLS 1.2 minimum + TLS 1.3, leaf DER SHA-256 pinning/TOFU
    and advertised-fingerprint checks, RFC 6455 client with single deadlines,
    upgrade validation, fragmentation/control frames, read limits; pairing,
    reconnect backoff (500 ms doubling, capped at 2 s), rediscovery (saved
    auto-fallback connects directly without discovery/pairing), 2 s ping / 30 s
    read deadline.
  - **USB/ADB**: exact `adb` argv/timeouts, token-line handshake, frame
    streaming, stale-server recovery, forward cleanup, app launch rules,
    hotplug polling. One unified automatic policy with no user-selectable
    transport mode: an authorized USB/ADB cable (keeping the existing ADB
    authorization/UID trust rules) has priority; unplugging falls back to a
    saved paired Wi-Fi device using saved credentials only (no
    discovery/pairing); replugging returns to USB/ADB with debounce/hysteresis
    and explicit-disconnect respect; unavailable Wi-Fi stays in calm
    `reconnecting`. Both paths create the isolated PipeWire source and clean up
    only their own FIFO/module. Legacy configs with an old transport-preference
    key load normally, drop the preference in memory, preserve all saved
    pairings/tokens/cert pins/device entries, and omit it when saving.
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
  full TOML schema/normalisation (legacy transport-preference key ignored on
  load and omitted on save), atomic saves, single-instance `flock`,
  states `idle/discovering/pairing/connecting/streaming/reconnecting/error`, status JSON
  (Go names/timestamps, 3 s active window, queue diagnostics), pairing
  throttle (2 s doubling to 60 s, 5 min lockout after 8 failures), 300-entry
  log ring, SIGINT/SIGTERM shutdown.
- **CLI** (`src/main.rs`): full command set and aliases — `daemon`/`serve`,
  `shutdown`/`quit`, `web`, `discover`/`scan`/`ls`, `pair`, `unpair`/`forget`,
  `connect`/`run`, `disconnect`/`stop`, `status`, `logs`/`log`, `gain`,
  `mute`, `audio`, `doctor`, `autostart`, `autolaunch`/`auto-launch`, `adb`,
  `desktop`, `build`, `install`, `version`/`--version`/`-v`,
  `help`/`--help`/`-h`. Exact help/version text, usage lines and exit codes
  (0/1/2), stopped status human/JSON. The removed per-transport preference
  command is rejected cleanly as removed and is absent from help/usage.
- **HTTP/WebSocket API** (`src/api.rs`, `src/client.rs`): token exchange
  (303 + `HttpOnly; SameSite=Strict` cookie), Bearer/cookie auth, same-origin
  check, JSON content-type rule for mutating requests, 1 MiB body cap,
  `/api/status`, `/api/config`, `/api/saved`, `/api/devices`, `/api/logs`,
  `/api/host` (authenticated read-only distro/adb/audio/browser/discovery
  payload), `/api/events` chunked SSE, `/api/stream` binary WebSocket, connect/
  disconnect/pair/unpair/gain/mute/autostart/shutdown, token stripping and no
  token in logs/errors.
- **Web UI** (`src/api.rs` embedding `web/`): current strict
  Material 3 `index.html` (179,062 B, sha256
  `b22ad1bb4ddbe98f02c380966c75c89e760099dd089204024b07caa5236aa9ea`) and
  `favicon.svg` (947 B, sha256 `333bac…9340`), RTL Arabic branding, USB/ADB
  alert with `/api/host` refresh and official Platform-Tools/terms/download
  links, hidden Requirements card driven by `/api/host` (Platform-Tools,
  VB-CABLE states with VB-Audio download/donation links, Windows Firewall
  manual allow steps and `sawt.exe pair IP:8765 CODE` fallback), calm
  disconnect/reconnecting status (`reconnecting` state, no red error for
  normal cable loss), collapsible «كيفية الاستخدام» / "How to use" help
  (Windows steps from the Start menu with manual official links and no
  terminal blocks, Linux CLI notes and optional copyable commands, README
  link), centered
  active-device pulse ring with `prefers-reduced-motion` static fallback,
  closing-page note, CSP/security headers, SPA fallback, `HEAD` and static
  routing parity.
- **Autostart** (`src/autostart.rs`): detects exactly one layer in order
  systemd user manager → OpenRC user services only with `pam_openrc` → dinit
  user instance → XDG autostart (unless Hyprland/sway/i3/river) → manual;
  renders exact XDG/systemd/OpenRC/dinit files, single-layer switch/removal,
  outdated/duplicate warnings; opt-in only.
- **Desktop/browser/audio/doctor** (`src/desktop.rs`, `src/browser.rs`,
  `src/main.rs`): one visible `.desktop` entry (`sawt-plus.desktop`, `Name=Sawt+`,
  `Name[ar]=صوت+`) with right-click actions open (`web`), stop service
  (`shutdown`) and doctor, plus safe content-matched migration of legacy
  `sawt-plus-start.desktop`/`sawt-plus-ui.desktop` entries; five embedded
  icon PNGs (48/64/128/256/512), ordered `$BROWSER` override with quotes/`%s`/
  colon lists and fallback chain with display errors, Linux audio
  list/device/test, doctor 9-check JSON/GOARCH mapping (config, audio, daemon,
  adb, session, browser, autostart, systemd, runtime) with distro/install
  hints, phone states and closing-page note.

## Windows implementation (release candidate)

Windows x86_64 builds from the same crate with zero external Cargo crates and
a cross-build from Linux (`x86_64-pc-windows-gnu`). Windows support is
included in this release candidate and has **not** been tested on real
Windows or a VM yet; the owner will validate it on real Windows/a VM before
release.

- **WASAPI audio** (`src/audio_win.rs`, `src/win_shim.c`): a small C shim
  calls WASAPI/COM directly (device enumeration, shared-mode event-driven
  render into VB-CABLE `CABLE Input`, reopen on device/service change,
  diagnostics and tone test); no external audio crate. Without VB-CABLE the
  daemon reports a clear message, does not crash, and pairing/Wi-Fi still
  work. `sawt audio list|device NAME|test` and `sawt doctor` cover Windows
  audio diagnostics.
- **Autostart and launcher** (`src/autostart_windows.rs`, `src/win_autostart.rs`,
  `src/bin/sawt_launch.rs`, `src/desktop_windows.rs`): opt-in and off by
  default; `sawt autostart on` writes one per-user `REG_SZ` value `Sawt+` under
  `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` whose command is
  `"sawt-launch.exe" autostart` (quoted absolute launcher path), with no admin
  service and no browser at login. The GUI-subsystem `sawt-launch.exe` opens
  the UI/daemon on Start-menu launch and starts the daemon without a browser
  with the `autostart` argument. Desktop shortcuts are Linux-only; the Windows
  installer creates the Start menu entry.
- **Paths and CLI** (`src/config.rs`, `src/main.rs`): settings/state live in
  `%LOCALAPPDATA%\sawt-plus` (`config.toml`, 0600 `api.token`, `daemon.log`,
  `daemon.lock`, runtime dir); only `%LOCALAPPDATA%\Programs\SawtPlus` is the
  installer's per-user app folder. The Windows binary exposes the same
  commands as Linux (`daemon`, `shutdown`, `web`, `status`, `logs`, `discover`,
  `pair`, `unpair`, `connect`, `disconnect`, `gain`, `mute`, `audio`, `doctor`,
  `autostart`, `autolaunch`, `adb`, `version`, `help`), with Windows doctor
  checks for VB-CABLE, Platform-Tools/adb, read-only firewall status, HKCU Run
  autostart, ShellExecuteW browser availability and runtime dir.
- **Requirements and hidden setup helper** (`src/requirements.rs`,
  `src/setup.rs`, `src/win_setup.c`, `src/lib.rs`): detection for
  Platform-Tools/adb (missing/unauthorized/USB-debugging-off messages in
  Arabic), VB-CABLE states (missing/inactive/reboot-needed/active with
  VB-Audio official download/donation links and non-affiliation note), and a
  read-only Windows Firewall check with manual allow guidance and the
  `sawt pair IP:8765 CODE` fallback. The hidden `sawt setup
  check|apply|manual-links` helper is internal to the NSIS installer: pure
  Rust ZIP/DEFLATE/CRC32 and XML/HTML/URL parsing is unit-tested on Linux;
  `win_setup.c` handles urlmon download, WinVerifyTrust/official signer
  checks (Google LLC for Platform-Tools, BUREL VINCENT for VB-CABLE) and the
  vendor's visible UAC launch. Downloads happen only after explicit
  consent/terms from official hosts; neither Platform-Tools nor VB-CABLE files
  are bundled or redistributed.
- **Packaging** (`build.rs`, `packaging/windows/`, `scripts/build-windows.sh`,
  `scripts/package-windows.sh`): `build.rs` compiles/links the C shims and
  static mbedTLS for `windows-gnu`, links Windows system libraries, and
  produces `sawt.exe` + `sawt-launch.exe`; the scripts build static mbedTLS
  for mingw, run `cargo --offline --release --target
  x86_64-pc-windows-gnu --bins`, and create the per-user NSIS setup
  `dist/windows/sawt-plus-windows-x86_64-setup.exe`, the portable
  `dist/windows/sawt-plus-windows-x86_64-portable.zip` (with internal
  `SHA256SUMS`) and `dist/windows/SHA256SUMS`. Neither script downloads
  anything. Binaries/installer are unsigned (SmartScreen "Unknown publisher").
- **Validation status:** Linux tests/checkers and a partial Wine smoke test
  only. Real Windows/VM validation is still pending for COM/WASAPI/VB-CABLE,
  UAC, installer custom pages/layout, firewall, device changes, service
  restart, smartcard and similar behavior; ARM64 Windows is not built or
  supported. `cargo test --no-run --target x86_64-pc-windows-gnu`/Wine smoke
  are partial validation only.

## TLS implementation and license facts

- TLS is **mbedTLS 3.6.8** through `src/mbedtls_shim.c`; the shim owns
  mbedTLS structs/allocations behind opaque pointers, checks the runtime
  version, and exposes leaf DER SHA-256 pinning. Host/dev builds link the
  system dynamic mbedTLS (compiled by `build.rs` with `cc`/`ar`); the static
  x86_64 musl build sets `SAWT_MBEDTLS_STATIC_DIR` to the verified
  `.toolchain/mbedtls-musl/install` prefix and compiles/links the shim and
  static `libmbedtls.a`/`libmbedx509.a`/`libmbedcrypto.a` (plus
  `libeverest.a`/`libp256m.a`) with `musl-gcc`/`ar`. The Windows x86_64
  cross-build builds the same static mbedTLS 3.6.8 for mingw with
  `x86_64-w64-mingw32-gcc`/`ar` and links it (plus the shims) into
  `sawt.exe`; no third-party DLLs are imported.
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
cd daemon
cargo fmt --check
cargo clippy --offline --all-targets -- -D warnings
cargo test --offline
cargo build --release --offline
```

Current verification: `cargo fmt --check`, clippy `-D warnings`, and release
build are green; `cargo test --offline` reports **221 passed, 8 ignored**
(151 lib unit tests including host/Windows requirements/setup-helper parsing,
3 binary unit tests, and integration suites `adb_startup` 7,
`adb_transport` 1, `api_r2` 10, `cli` 2, `cli_r2` 14, `host_r5` 2,
`parity_r4` 9, `tls_ws` 11, `transport_preference` 3, `web_r3` 8;
`manual_r1` 3 ignored + `manual_r4` 5 ignored). The Material 3 web checker
passes **58/58** checks.
`transport_preference` is the deterministic fake-adb/TLS-mock-phone transition
matrix for `auto`/`usb`/`wifi` (start with cable, unplug fallback, replug
takeover, Wi-Fi unavailable then enabled, no-cable Wi-Fi, cable flicker and
explicit user disconnect) plus saved-credentials-only and forward-cleanup
checks.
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

## Static x86_64 musl build (3.0.0 release tarball)

The self-contained Linux x86_64 build uses musl libc + static mbedTLS 3.6.8
and links no dynamic interpreter or `NEEDED` libraries (ELF `static-pie`
linked, stripped). `scripts/build-linux-static.sh` verifies the approved
local sources in ignored `.toolchain/` and never downloads anything:

- mbedTLS 3.6.8 official release tarball
  `.toolchain/src/mbedtls-3.6.8.tar.bz2` SHA-256
  `bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b`
  (official GitHub release asset digest + release checksum file), built with
  system `musl-gcc` into `.toolchain/mbedtls-musl/install/lib64`.
- Official Rust 1.100.0 target std component
  `.toolchain/src/rust-std-1.100.0-x86_64-unknown-linux-musl.tar.xz` SHA-256
  `9d5211bc7b40195f9700a6f9133831832a32f50d0e2a2c0ae8af801e7656de5c`
  (verified against the official `.sha256`).

Reproduce (system `musl-gcc`, cmake, local `.toolchain` sources present):

```bash
CARGO_BUILD_JOBS=2 ./scripts/build-linux-static.sh
./scripts/package-linux.sh
```

`build.rs` selects static mbedTLS when `SAWT_MBEDTLS_STATIC_DIR` is set and
uses `CC_<target>`/`AR_<target>` (falling back to `musl-gcc` for musl
targets); host glibc dev builds/tests keep the dynamic system mbedTLS.
The script builds a repo-local Rust sysroot from the host target symlink plus
the official musl target std. This host's rustc reports
`1.100.0 (0ef1bc386 2026-11-09) (Fedora 1.100.0-1.fc45)` while the official
rust-std metadata carries the unpatched upstream version string; rustc's
exact-string metadata check otherwise rejects it with E0514. The script
handles this by copying the local system `librustc_driver` into ignored
`.toolchain/rustc-compat/` and patching only that copy's version string/length
sites, then using it solely for `--target x86_64-unknown-linux-musl` through
a wrapper; the system rustc/std are untouched and host builds use the
original rustc. Do not bypass with a host glibc binary.

Static link verification of `dist/linux/sawt-plus-linux-x86_64`:
`file` -> `ELF 64-bit LSB pie executable, x86-64 ... static-pie linked,
stripped`; `ldd` -> `statically linked`; `readelf -d` has no `NEEDED`
entries; `readelf -l` has no `PT_INTERP`. The isolated verification run
covered `version`, `doctor`, `status`, web UI root/API token exchange with a
temporary cookie, and the simulated audio harness (unique PipeWire source,
isolated config/ports, cleaned up). No dynamic libc/mbedTLS dependency is
present; mbedTLS 3.6.8 is statically linked; license text is preserved in
`docs/licenses/mbedTLS-LICENSE` and `THIRD_PARTY_NOTICES.md` and included in
the tarball. mbedTLS 3.6 is LTS until **2027-03**; upgrade path: verify and
pin the next supported mbedTLS release SHA-256, rebuild further with the
same script, and rerun TLS/ws/parity tests and measurements.

Not included in the 3.0.0 release: ARM64/aarch64 cross-build/qemu,
distribution-container runtime tests (Alpine, Debian, Arch, openSUSE, etc.;
the static binary was run on the current Fedora glibc host only), and actual
OpenRC/dinit environment proofs. The release tarball contains x86_64 only (no
ARM64 placeholder).

## Windows x86_64 cross-build (3.0.0 release candidate)

Requirements on the Fedora Linux build host: system `mingw64-gcc`,
`mingw32-nsis`, `rust-std-static-x86_64-pc-windows-gnu`, `cmake`, `make`; the
local source tree `.toolchain/src/mbedtls-3.6.8/` extracted from the verified
`.toolchain/src/mbedtls-3.6.8.tar.bz2` (SHA-256
`bc54b818e87f49c0b3281dd85d24adaede0e63b4e822e3fbd49c005a38b9595b`); and
`cargo`/`rustc` with the `x86_64-pc-windows-gnu` target. Neither script
downloads anything:

```bash
./scripts/build-windows.sh
./scripts/package-windows.sh
```

`scripts/build-windows.sh` builds static mbedTLS for mingw into ignored
`.toolchain/mbedtls-mingw/install`, compiles/links the shims, and runs
`cargo build --offline --release --target x86_64-pc-windows-gnu --bins`
producing `sawt.exe` and `sawt-launch.exe` under `dist/windows/`.
`scripts/package-windows.sh` builds `dist/windows/sawt-plus-windows-x86_64-setup.exe`
(NSIS per-user installer with Requirements page/consent downloads, Start menu
entry and uninstall keep/delete prompt), `dist/windows/sawt-plus-windows-x86_64-portable.zip`
(internal `SHA256SUMS`; unzip and run `sawt-launch.exe`/`sawt.exe`) and
`dist/windows/SHA256SUMS`. Binaries/installer are unsigned; SmartScreen may
warn "Unknown publisher". See `THIRD_PARTY_NOTICES.md` for mbedTLS, Rust
std windows-gnu, NSIS and mingw-w64 notices.

### Windows validation status (honest)

Only Linux tests/checkers and a partial Wine smoke test have been run
(`sawt.exe version`, `help` hiding `setup`, `setup check`/`apply` parsing and
downloads, silent install/uninstall). Real Windows/VM validation is still
pending and must cover COM/WASAPI/VB-CABLE audio, device changes, installer
custom pages/visual layout, UAC/VB-CABLE live install, firewall, service
restart, smartcard and other platform behavior. Windows ARM64 is not built or
supported for now. Windows is included in this release candidate and awaits
owner validation before release.

### Static x86_64 measurements (isolated, same harness as R4)

Using the `manual_r4` release harness with the musl static target binary
(same isolated config, unique `sawt-plus-r4-*` PipeWire source, isolated
ports, simulated WSS and fake ADB transports):

- Binary: 2,356,320 bytes, sha256
  `dcf5381acb377ed37baf75480ed8c485f70f85b3f3ffdab44af134c9c06212b0`.
- Idle 30 s: RSS mean **1512 kB** (~1.5 MB), CPU mean **0.00 %**, idle,
  frames 0.
- Streaming 60 s simulated WSS/TLS: RSS mean **2188 kB** (~2.2 MB), CPU mean
  **0.72 %**; frames 2854; queue drops 0, dropped 0, writer drops/timeouts 0;
  capture 2935 frames, 2789 active, 66 interior silent (mock sender pacing).
- Streaming 60 s simulated ADB: RSS mean **1512 kB** (~1.5 MB), CPU mean
  **0.33 %**; frames 2932; queue drops 0, dropped 0, writer drops/timeouts 0;
  capture 2935 frames, 2853 active, 0 interior silent.
- Startup: 5 spawns `[2.01, 1.94, 1.91, 1.93, 1.92] ms`, mean **1.94 ms** (min/max 1.91/2.01 ms).
- Reconnect: resumed with 100 frames after 1 s backoff, 2 tokens.
- Budgets: RSS ≤ 8 MB mean and CPU ≤ 0.83 % mean met.

Comparison (static musl vs Rust 7fb7b82 glibc R4 documented above vs Go
documented baseline):

| Metric | Rust 7fb7b82 (glibc, R4 docs) | Static x86_64 musl | Go baseline (historical Go docs) |
| --- | --- | --- | --- |
| Idle 30 s CPU / RSS | 0.00 % / 4.4 MB | **0.00 % / 1.5 MB (1512 kB)** | USB: 0.00 % / ~15.4 MB |
| Streaming 60 s CPU / RSS (WSS sim) | 0.52 % / 4.9 MB | **0.72 % / 2.1 MB** | Wi-Fi: 1.30 % / ~18.6 MB |
| Streaming 60 s CPU / RSS (ADB sim) | 0.35 % / 4.5 MB | **0.33 % / 1.5 MB** | USB/ADB: 0.83 % / ~15.6 MB |
| Binary size | 1,349,336 B | **2,356,320 B** (stripped static musl+mbedTLS) | Go release binary: 9,781,408 B |
| Startup (spawn→ready) | 2.84 / 2.93 / 3.07 ms | **1.91 / 1.94 / 2.01 ms** | ~4.1 / 7.1 / 11.8 ms |

`cargo test --offline --target x86_64-unknown-linux-musl --lib --bins --tests`
passes natively on x86_64 (same 125 lib + 3 bin + integration suites; doctest
collection is skipped because rustdoc does not receive the local musl sysroot
wrapper, and the crate has no doctests). Host glibc tests/fmt/clippy remain
green.

### ADB duplicate-authorization audit and fix

No real phone, adb server, or `~/.android` key/authorization was touched.
Code audit and isolated fake-adb scripts found:

- The real Go systemd user service runs with system PATH `/usr/bin/adb`
  (37.0.0p1), while a shell sourced with `.toolchain/env.sh` puts
  `.toolchain/android-sdk/platform-tools/adb` (37.0.1) first. adb clients of
  different versions kill/restart the shared adb server on version mismatch;
  if Go and Rust daemons run at the same time, each poll can flip the server
  version and reconnect the USB device repeatedly, which is a plausible cause
  of repeated host authorization prompts.
- Rust previously allowed concurrent `adb` subprocesses from daemon startup
  (hotplug watcher, auto-connect, discovery) without serialization; Rust now
  serializes every `adb` invocation in `src/adb.rs` (`ADB_RUN_LOCK`), preserves
  the inherited environment (`HOME`, `ADB_VENDOR_KEYS`, `PATH`), and parses
  non-`device` states (`unauthorized`, `offline`, no permissions) into clear
  phone states. Regression tests with fake adb scripts verify no overlapping
  invocations, no extra `kill-server`/`start-server` outside stale recovery,
  environment preservation, and unauthorized state mapping. Hardware root
  cause confirmation (including whether the user's phone had "Always allow"
  unchecked) remains unverified without touching the real phone/keys; keeping
  the same adb binary/version for all daemons is recommended.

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
| Binary size | Go CLI 14,875,994 B; Go release binary 9,781,408 B | 444,144 B | **1,349,336 B** |
| Startup (isolated, spawn→ready) | ~4.1 / 7.1 / 11.8 ms (min/mean/max) | ~22.9 ms mean (included PipeWire load) | **2.84 / 2.93 / 3.07 ms** (no source load; same condition as Go isolated idle) |
| Drops/timeouts (60 s) | 0 | 0 (synthetic sender) | **0 queue/write drops, 0 timeouts, 0 disconnects** |

## Caveats

- Linux x86_64 is tested/supported. Windows x86_64 is included in this release
  candidate and awaits owner validation on real Windows/a VM; it has not been
  tested on real Windows yet (Linux tests + partial Wine smoke only). Windows
  ARM64 is not built/unsupported for now; macOS is unsupported.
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
- Autostart is opt-in and off by default; only one layer is enabled at a time;
  rendered systemd/XDG/OpenRC/dinit entries run `daemon` only (never `web`).
- New desktop installs create one entry (`sawt-plus.desktop`) with actions;
  legacy `sawt-plus-start.desktop`/`sawt-plus-ui.desktop` are removed only when
  their content is a recognized Sawt+ entry. Opening starts the daemon only if
  needed; the daemon lock prevents a second instance. Closing the page does not
  stop the audio capture. `GET /api/host` (authenticated, read-only) and
  `sawt doctor` report distro/install hints, adb/phone state, audio/browser/
  optional avahi-browse status without exposing tokens. The web UI fetches
  `/api/host` on page init, when opening help/settings, in USB/ADB context and
  when a status error mentions missing VB-CABLE (forced on explicit open/USB
  actions, throttled ~4.5 s otherwise), treats `state="ok"` as no alert even
  when `usb_interface=true`, renders Windows requirements only when something
  is missing/needs attention, and shows localized host detail/links for
  missing, unauthorized, usb-off, not-connected, no-permissions (udev) and
  offline/error. On Windows the copyable package-manager command is never
  shown; official Platform-Tools/terms links replace it. On Linux the
  copyable distro install command is shown only for `state="missing"`; all
  other states keep the explanation and docs link with the command hidden.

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
